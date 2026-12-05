//! The Git identity page of Project settings, driven through the real dialog with a fake runner
//! (real `git` on an isolated HOME, fake `ssh`, `ssh-keygen` and `gh`), a temp store and temp
//! folders. Nothing here touches the real `~/.gitconfig`, `~/.ssh`, the network or `gh`.
use super::*;
use crate::git_identity_settings::{Env, EnvOverride, NO_PASSPHRASE_NOTE, REMOTE_NOTE};
use crate::shell::tests::window;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use monocode_core::git_identity::{
    self as core, Cmd, CmdOutput, IdentityFields, IdentityRunner, Paths, SystemRunner, Tool,
};
use monocode_core::store::Store;
use std::sync::{Arc, Mutex};

/// Real git, fake everything that would leave the machine.
struct Fake {
    missing_scope: bool,
    calls: Mutex<Vec<Cmd>>,
}

impl Fake {
    fn new(missing_scope: bool) -> Arc<Self> {
        Arc::new(Self {
            missing_scope,
            calls: Mutex::new(Vec::new()),
        })
    }

    fn calls(&self, tool: Tool) -> Vec<Vec<String>> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.tool == tool)
            .map(|c| c.args.clone())
            .collect()
    }
}

fn out(code: i32, stdout: &str, stderr: &str) -> Result<CmdOutput, String> {
    Ok(CmdOutput {
        code: Some(code),
        stdout: stdout.into(),
        stderr: stderr.into(),
    })
}

impl IdentityRunner for Fake {
    fn run(&self, cmd: &Cmd) -> Result<CmdOutput, String> {
        self.calls.lock().unwrap().push(cmd.clone());
        match cmd.tool {
            Tool::Git => SystemRunner.run(cmd),
            Tool::SshKeygen => {
                let at = cmd.args.iter().position(|a| a == "-f").unwrap();
                let private = std::path::PathBuf::from(&cmd.args[at + 1]);
                std::fs::write(&private, "not a real private key\n").unwrap();
                std::fs::write(
                    format!("{}.pub", private.display()),
                    "ssh-ed25519 AAAAFAKEKEY fake@example.invalid\n",
                )
                .unwrap();
                out(0, "", "")
            }
            Tool::Ssh => out(
                1,
                "",
                "Hi acme-user! You've successfully authenticated, but GitHub does not provide shell access.",
            ),
            Tool::Gh => match cmd.args.first().map(String::as_str) {
                Some("api") => out(0, r#"{"login":"acme-user"}"#, ""),
                _ if self.missing_scope => {
                    out(1, "", "error: missing required scope 'admin:public_key'")
                }
                _ => out(0, "", ""),
            },
        }
    }
}

struct Scratch(std::path::PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Fixture {
    _dir: Scratch,
    paths: Paths,
    store: crate::runtime::Database,
    fake: Arc<Fake>,
    project: String,
}

impl Fixture {
    fn new(missing_scope: bool) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "zptah-git-identity-{}",
            monocode_core::mono::new_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let root = dir.canonicalize().unwrap();
        let dir = Scratch(dir);
        let paths = Paths::isolated(&root);
        std::fs::create_dir_all(&paths.home).unwrap();
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        let store = Store::open(&root.join("store.db")).unwrap();
        Self {
            _dir: dir,
            paths,
            store: Arc::new(Mutex::new(store)),
            fake: Fake::new(missing_scope),
            project: project.to_string_lossy().into_owned(),
        }
    }

    fn env(&self) -> Env {
        Env {
            store: self.store.clone(),
            paths: Some(self.paths.clone()),
            runner: self.fake.clone(),
        }
    }

    /// An identity with a key pair on disk, linked to the project.
    fn linked_identity(&self) -> core::Identity {
        self.linked_with_key("id_acme", "")
    }

    /// An identity whose key file is `name` in the ssh dir, on `host` ("" = github.com).
    fn linked_with_key(&self, name: &str, host: &str) -> core::Identity {
        let key = self.paths.ssh_dir.join(name);
        std::fs::create_dir_all(&self.paths.ssh_dir).unwrap();
        std::fs::write(&key, "not a real private key\n").unwrap();
        std::fs::write(
            self.paths.ssh_dir.join(format!("{name}.pub")),
            "ssh-ed25519 AAAAFAKEKEY fake@example.invalid\n",
        )
        .unwrap();
        let store = self.store.lock().unwrap();
        let identity = core::create_identity(
            &store,
            &self.paths,
            &IdentityFields {
                label: "acme".into(),
                name: "Acme Dev".into(),
                email: "dev@acme.example.invalid".into(),
                key_path: key.to_string_lossy().into_owned(),
                host: host.into(),
            },
        )
        .unwrap();
        core::link_project(
            &store,
            &self.paths,
            &SystemRunner,
            &self.project,
            &identity.id,
        )
        .unwrap();
        identity
    }

    fn git(&self, args: &[&str]) -> String {
        let mut command = std::process::Command::new("git");
        command.args(args).current_dir(&self.project);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().to_uppercase().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command.envs(self.paths.env.iter().map(|(k, v)| (k, v)));
        let output = command.output().unwrap();
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    /// `includeIf "gitdir:"` only applies inside a repository.
    fn init_repo(&self) {
        self.git(&["init", "-q"]);
    }

    fn identities(&self) -> Vec<core::Identity> {
        core::list_identities(&self.store.lock().unwrap()).unwrap()
    }
}

fn setup(cx: &mut TestAppContext, fixture: &Fixture) -> WindowHandle<Shell> {
    let (window, _, _) = window(cx);
    let env = fixture.env();
    cx.update(|cx| {
        crate::input::bind(cx);
        crate::popover::bind(cx);
        cx.set_global(EnvOverride(env));
        cx.set_global(TestDialogHeight(1280.));
    });
    window
}

fn open(window: &WindowHandle<Shell>, cx: &mut TestAppContext, path: &str) {
    let path = path.to_owned();
    window
        .update(cx, |shell, w, cx| {
            shell.open_project_settings(
                path,
                Some(ProjectSettingsSection::GitIdentity),
                None,
                w,
                cx,
            )
        })
        .unwrap();
    cx.run_until_parked();
    cx.refresh().unwrap();
}

fn has(window: &WindowHandle<Shell>, cx: &mut TestAppContext, selector: &'static str) -> bool {
    let visual = &mut VisualTestContext::from_window((*window).into(), cx);
    visual.refresh().unwrap();
    visual.debug_bounds(selector).is_some()
}

fn click(window: &WindowHandle<Shell>, cx: &mut TestAppContext, selector: &'static str) {
    let visual = &mut VisualTestContext::from_window((*window).into(), cx);
    visual.refresh().unwrap();
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("no element {selector}"));
    visual.simulate_click(bounds.center(), Default::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
}

fn page(window: &WindowHandle<Shell>, cx: &mut TestAppContext) -> Entity<GitIdentitySettings> {
    window
        .read_with(cx, |shell, _| {
            shell
                .project_settings
                .as_ref()
                .unwrap()
                .views
                .git_identity
                .clone()
                .unwrap()
        })
        .unwrap()
}

#[gpui::test]
fn the_section_renders_for_a_local_project(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    for selector in [
        "project-settings-git-identity",
        "git-identity-select",
        "git-identity-new-button",
    ] {
        assert!(has(&window, cx, selector), "{selector}");
    }
    assert!(!has(&window, cx, "git-identity-remote-project"));
    // The nav lists the section for a local project.
    assert!(ProjectSettingsSection::GitIdentity.visible(false));
}

#[gpui::test]
fn a_linked_project_shows_the_identity_rows_with_the_key_under_tilde(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    fixture.linked_identity();
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    for selector in [
        "git-identity-name",
        "git-identity-email",
        "git-identity-key-path",
        "git-identity-copy-key",
        "git-identity-add-github",
        "git-identity-status",
        "git-identity-unlink",
    ] {
        assert!(has(&window, cx, selector), "{selector}");
    }
    let shown = page(&window, cx).read_with(cx, |p, _| p.displayed_key_for_test());
    assert_eq!(shown.as_deref(), Some("~/.ssh/id_acme"));
    // Opening the page never runs the network test.
    assert!(fixture.fake.calls(Tool::Ssh).is_empty());
    click(&window, cx, "git-identity-test");
    let ssh = fixture.fake.calls(Tool::Ssh);
    assert_eq!(ssh.len(), 1);
    assert!(ssh[0].iter().any(|a| a == "IdentitiesOnly=yes"));
}

#[gpui::test]
fn a_remote_project_says_the_section_is_not_available(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    let window = setup(cx, &fixture);
    open(&window, cx, "remote://box/work/monocode");
    assert!(has(&window, cx, "git-identity-remote-project"));
    for gone in ["git-identity-select", "git-identity-new-button"] {
        assert!(!has(&window, cx, gone), "{gone}");
    }
    assert_eq!(REMOTE_NOTE, "Not available for remote projects.");
    // Nothing was run for a folder on another machine.
    assert!(fixture.fake.calls.lock().unwrap().is_empty());
    assert!(ProjectSettingsSection::GitIdentity.visible(true));
}

#[gpui::test]
fn the_new_identity_flow_generates_a_key_without_a_passphrase_and_links(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    fixture.init_repo();
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    click(&window, cx, "git-identity-new-button");
    assert!(has(&window, cx, "git-identity-new"));
    assert!(has(&window, cx, "git-identity-key-generate"));
    assert!(NO_PASSPHRASE_NOTE.contains("no passphrase"));
    page(&window, cx).update(cx, |p, cx| {
        p.fill_new_for_test("acme", "Acme Dev", "dev@acme.example.invalid", cx)
    });
    click(&window, cx, "git-identity-new-create");

    let identities = fixture.identities();
    assert_eq!(identities.len(), 1);
    let identity = &identities[0];
    assert_eq!(identity.email, "dev@acme.example.invalid");
    assert!(identity.key_path.ends_with("id_ed25519_zptah_acme"));
    assert!(std::path::Path::new(&identity.key_path).is_file());
    // ssh-keygen got an empty passphrase and the email as comment.
    let keygen = fixture.fake.calls(Tool::SshKeygen);
    assert_eq!(keygen.len(), 1);
    let args = &keygen[0];
    let at = args.iter().position(|a| a == "-N").unwrap();
    assert_eq!(args[at + 1], "");
    assert!(args.contains(&"dev@acme.example.invalid".to_string()));
    // The project is linked and git resolves the identity's email in it.
    assert_eq!(
        core::linked_identity(&fixture.store.lock().unwrap(), &fixture.project)
            .unwrap()
            .map(|i| i.id),
        Some(identity.id.clone())
    );
    assert_eq!(
        fixture.git(&["config", "user.email"]),
        "dev@acme.example.invalid"
    );
    // The form closed and the identity rows are up.
    assert!(!has(&window, cx, "git-identity-new"));
    assert!(has(&window, cx, "git-identity-key-path"));
}

#[gpui::test]
fn a_new_identity_needs_label_name_and_email(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    click(&window, cx, "git-identity-new-button");
    click(&window, cx, "git-identity-new-create");
    assert!(fixture.identities().is_empty());
    assert!(has(&window, cx, "git-identity-error"));
    assert!(fixture.fake.calls(Tool::SshKeygen).is_empty());
}

#[gpui::test]
fn adding_the_key_names_the_account_first_and_uploads_after_a_confirm(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    fixture.linked_identity();
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    click(&window, cx, "git-identity-add-github");
    assert!(has(&window, cx, "git-identity-upload-account"));
    // Nothing was uploaded yet.
    assert!(
        !fixture
            .fake
            .calls(Tool::Gh)
            .iter()
            .any(|a| a.first().map(String::as_str) == Some("ssh-key"))
    );
    click(&window, cx, "git-identity-upload-confirm");
    assert!(has(&window, cx, "git-identity-upload-done"));
    let upload: Vec<_> = fixture
        .fake
        .calls(Tool::Gh)
        .into_iter()
        .filter(|a| a.first().map(String::as_str) == Some("ssh-key"))
        .collect();
    assert_eq!(upload.len(), 1);
    assert!(upload[0].contains(&"zptah acme".to_string()));
}

#[gpui::test]
fn a_missing_scope_shows_the_fix_and_the_copy_and_open_fallback(cx: &mut TestAppContext) {
    let fixture = Fixture::new(true);
    fixture.linked_identity();
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    click(&window, cx, "git-identity-add-github");
    click(&window, cx, "git-identity-upload-confirm");
    for selector in [
        "git-identity-scope-missing",
        "git-identity-scope-command",
        "git-identity-copy-command",
        "git-identity-fallback-copy",
        "git-identity-fallback-open",
    ] {
        assert!(has(&window, cx, selector), "{selector}");
    }
    assert_eq!(
        core::REFRESH_SCOPE_COMMAND,
        "gh auth refresh -h github.com -s admin:public_key"
    );
    assert_eq!(core::NEW_KEY_URL, "https://github.com/settings/ssh/new");
    // The fallback copies the public key (not the private one).
    click(&window, cx, "git-identity-fallback-copy");
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(
        copied.as_deref(),
        Some("ssh-ed25519 AAAAFAKEKEY fake@example.invalid")
    );
}

#[gpui::test]
fn switching_origin_to_ssh_needs_a_confirm(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    fixture.git(&["init", "-q"]);
    fixture.git(&["remote", "add", "origin", "https://github.com/acme/app.git"]);
    fixture.linked_identity();
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    assert!(has(&window, cx, "git-identity-remote-https"));
    // Cancel leaves the remote alone.
    click(&window, cx, "git-identity-switch");
    assert!(has(&window, cx, "git-identity-switch-confirm"));
    click(&window, cx, "git-identity-switch-no");
    assert!(!has(&window, cx, "git-identity-switch-confirm"));
    assert_eq!(
        fixture.git(&["remote", "get-url", "origin"]),
        "https://github.com/acme/app.git"
    );
    // Confirming rewrites it.
    click(&window, cx, "git-identity-switch");
    click(&window, cx, "git-identity-switch-yes");
    assert_eq!(
        fixture.git(&["remote", "get-url", "origin"]),
        "git@github.com:acme/app.git"
    );
    assert!(!has(&window, cx, "git-identity-remote-https"));
}

#[gpui::test]
fn deleting_is_refused_while_linked_and_can_remove_the_key_files_after_unlinking(
    cx: &mut TestAppContext,
) {
    let fixture = Fixture::new(false);
    let identity = fixture.linked_with_key("id_ed25519_zptah_acme", "");
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    click(&window, cx, "git-identity-delete");
    click(&window, cx, "git-identity-delete-yes");
    assert_eq!(fixture.identities().len(), 1, "still used by the project");
    assert!(has(&window, cx, "git-identity-error"));
    assert!(std::path::Path::new(&identity.key_path).is_file());

    click(&window, cx, "git-identity-unlink");
    assert!(
        core::linked_identity(&fixture.store.lock().unwrap(), &fixture.project)
            .unwrap()
            .is_none()
    );
    // Without the tick the key files stay.
    click(&window, cx, "git-identity-delete");
    click(&window, cx, "git-identity-delete-no");
    assert_eq!(fixture.identities().len(), 1);
    // With it they go, and the panel names them.
    click(&window, cx, "git-identity-delete");
    assert!(has(&window, cx, "git-identity-delete-file-0"));
    click(&window, cx, "git-identity-delete-files");
    click(&window, cx, "git-identity-delete-yes");
    assert!(fixture.identities().is_empty());
    assert!(!std::path::Path::new(&identity.key_path).exists());
    assert!(!std::path::Path::new(&format!("{}.pub", identity.key_path)).exists());
}

#[gpui::test]
fn unlinking_removes_the_rule(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    fixture.init_repo();
    fixture.linked_identity();
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    assert_eq!(
        fixture.git(&["config", "user.email"]),
        "dev@acme.example.invalid"
    );
    click(&window, cx, "git-identity-unlink");
    let global = std::fs::read_to_string(&fixture.paths.global_gitconfig).unwrap_or_default();
    assert!(!global.contains("includeIf"), "{global}");
    assert!(has(&window, cx, "git-identity-link"));
}

#[gpui::test]
fn deleting_never_offers_or_removes_a_picked_key(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    let identity = fixture.linked_identity();
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    click(&window, cx, "git-identity-unlink");
    click(&window, cx, "git-identity-delete");
    assert!(has(&window, cx, "git-identity-keys-kept"));
    assert!(!has(&window, cx, "git-identity-delete-files"));
    click(&window, cx, "git-identity-delete-yes");
    assert!(fixture.identities().is_empty());
    assert!(std::path::Path::new(&identity.key_path).is_file());
    assert!(std::path::Path::new(&format!("{}.pub", identity.key_path)).is_file());
}

#[gpui::test]
fn an_existing_key_can_be_picked_and_no_key_is_generated(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    std::fs::create_dir_all(&fixture.paths.ssh_dir).unwrap();
    let key = fixture.paths.ssh_dir.join("id_work");
    std::fs::write(&key, "not a real private key\n").unwrap();
    std::fs::write(
        fixture.paths.ssh_dir.join("id_work.pub"),
        "ssh-ed25519 AAAAFAKEKEY fake@example.invalid\n",
    )
    .unwrap();
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    click(&window, cx, "git-identity-new-button");
    click(&window, cx, "git-identity-key-existing-0");
    page(&window, cx).update(cx, |p, cx| {
        p.fill_new_for_test("work", "Work Dev", "dev@work.example.invalid", cx)
    });
    click(&window, cx, "git-identity-new-create");
    assert!(fixture.fake.calls(Tool::SshKeygen).is_empty());
    let identities = fixture.identities();
    assert_eq!(identities.len(), 1);
    assert_eq!(identities[0].key_path, key.to_string_lossy());
}

#[gpui::test]
fn a_bad_form_generates_no_key(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    click(&window, cx, "git-identity-new-button");
    page(&window, cx).update(cx, |p, cx| {
        p.fill_new_for_test("acme", "Acme Dev", "not-an-email", cx)
    });
    click(&window, cx, "git-identity-new-create");
    assert!(fixture.fake.calls(Tool::SshKeygen).is_empty());
    assert!(
        !fixture.paths.ssh_dir.exists()
            || std::fs::read_dir(&fixture.paths.ssh_dir)
                .unwrap()
                .next()
                .is_none()
    );
    assert!(has(&window, cx, "git-identity-error"));
    assert!(fixture.identities().is_empty());
}

#[gpui::test]
fn another_host_gets_the_manual_copy_note_instead_of_add_to_github(cx: &mut TestAppContext) {
    let fixture = Fixture::new(false);
    fixture.linked_with_key("id_other", "git.example.invalid");
    let window = setup(cx, &fixture);
    open(&window, cx, &fixture.project);
    assert!(has(&window, cx, "git-identity-manual-host"));
    assert!(has(&window, cx, "git-identity-copy-key"));
    assert!(!has(&window, cx, "git-identity-add-github"));
}
