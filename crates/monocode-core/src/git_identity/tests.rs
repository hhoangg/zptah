use super::*;
use std::sync::Mutex;

/// A store in a temp dir.
fn store(root: &Path) -> Store {
    Store::open(&root.join("store.db")).unwrap()
}

fn fields(label: &str, email: &str, key: &str) -> IdentityFields {
    IdentityFields {
        label: label.into(),
        name: "Test User".into(),
        email: email.into(),
        key_path: key.into(),
        host: String::new(),
    }
}

/// Real git with the isolated environment of `paths`.
fn git(paths: &Paths, cwd: &Path, args: &[&str]) -> String {
    let mut command = std::process::Command::new("git");
    command.args(args).current_dir(cwd);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().to_uppercase().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    command.envs(paths.env.iter().map(|(k, v)| (k, v)));
    command
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid");
    let out = command.output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn global_config_text(paths: &Paths) -> String {
    std::fs::read_to_string(&paths.global_gitconfig).unwrap_or_default()
}

fn include_lines(paths: &Paths) -> usize {
    global_config_text(paths)
        .lines()
        .filter(|l| l.trim_start().starts_with("path"))
        .count()
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    paths: Paths,
    store: Store,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let paths = Paths::isolated(&root);
    std::fs::create_dir_all(&paths.home).unwrap();
    let store = store(&root);
    Fixture {
        _dir: dir,
        root,
        paths,
        store,
    }
}

fn init_repo(paths: &Paths, dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    git(paths, dir, &["init", "-q"]);
}

fn email_in(paths: &Paths, dir: &Path) -> String {
    git(paths, dir, &["config", "user.email"])
        .trim()
        .to_string()
}

fn make_identity(fx: &Fixture, label: &str, email: &str) -> Identity {
    let key = fx.paths.ssh_dir.join(format!("id_{label}"));
    create_identity(
        &fx.store,
        &fx.paths,
        &fields(label, email, &key.to_string_lossy()),
    )
    .unwrap()
}

#[test]
fn link_adds_one_rule_per_path_and_unlink_removes_it() {
    let fx = fixture();
    git(
        &fx.paths,
        &fx.root,
        &["config", "--global", "user.email", "global@example.invalid"],
    );
    git(
        &fx.paths,
        &fx.root,
        &[
            "config",
            "--global",
            "includeIf.gitdir:/foreign/.path",
            "/foreign.cfg",
        ],
    );
    let identity = make_identity(&fx, "acme", "acme@example.invalid");
    let project = fx.root.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let project_str = project.to_string_lossy().into_owned();
    let before = include_lines(&fx.paths);
    let rules = include_keys(&project).len();

    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &project_str,
        &identity.id,
    )
    .unwrap();
    assert_eq!(include_lines(&fx.paths), before + rules);
    assert_eq!(
        linked_identity(&fx.store, &project_str)
            .unwrap()
            .unwrap()
            .id,
        identity.id
    );

    unlink_project(&fx.store, &fx.paths, &SystemRunner, &project_str).unwrap();
    assert_eq!(include_lines(&fx.paths), before);
    assert!(global_config_text(&fx.paths).contains("/foreign.cfg"));
    assert!(linked_identity(&fx.store, &project_str).unwrap().is_none());
    // The backup was taken from the pre-link config.
    assert!(fx.paths.backup_file().is_file());
    assert!(!std::fs::read_to_string(fx.paths.backup_file())
        .unwrap()
        .contains("zptah"));
}

#[test]
fn relinking_is_idempotent() {
    let fx = fixture();
    let identity = make_identity(&fx, "acme", "acme@example.invalid");
    let project = fx.root.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let project_str = project.to_string_lossy().into_owned();
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &project_str,
        &identity.id,
    )
    .unwrap();
    let once = global_config_text(&fx.paths);
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &project_str,
        &identity.id,
    )
    .unwrap();
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &project_str,
        &identity.id,
    )
    .unwrap();
    assert_eq!(global_config_text(&fx.paths), once);
}

#[test]
fn switching_identity_replaces_the_rule() {
    let fx = fixture();
    let a = make_identity(&fx, "a", "a@example.invalid");
    let b = make_identity(&fx, "b", "b@example.invalid");
    let project = fx.root.join("proj");
    init_repo(&fx.paths, &project);
    let project_str = project.to_string_lossy().into_owned();
    link_project(&fx.store, &fx.paths, &SystemRunner, &project_str, &a.id).unwrap();
    link_project(&fx.store, &fx.paths, &SystemRunner, &project_str, &b.id).unwrap();
    assert_eq!(email_in(&fx.paths, &project), "b@example.invalid");
    assert!(!global_config_text(&fx.paths).contains("a.gitconfig"));
}

#[test]
fn repo_nested_repo_and_linked_worktree_resolve_the_identity() {
    let fx = fixture();
    git(
        &fx.paths,
        &fx.root,
        &["config", "--global", "user.email", "global@example.invalid"],
    );
    let identity = make_identity(&fx, "acme", "acme@example.invalid");
    let project = fx.root.join("work");
    let repo = project.join("repo");
    let nested = project.join("group").join("nested");
    init_repo(&fx.paths, &repo);
    init_repo(&fx.paths, &nested);
    git(
        &fx.paths,
        &repo,
        &["commit", "-q", "--allow-empty", "-m", "x"],
    );
    let outside = fx.root.join("elsewhere").join("wt");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    git(
        &fx.paths,
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "wt",
            &outside.to_string_lossy(),
        ],
    );
    let other = fx.root.join("other");
    init_repo(&fx.paths, &other);

    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &project.to_string_lossy(),
        &identity.id,
    )
    .unwrap();

    assert_eq!(email_in(&fx.paths, &repo), "acme@example.invalid");
    assert_eq!(email_in(&fx.paths, &nested), "acme@example.invalid");
    assert_eq!(email_in(&fx.paths, &outside), "acme@example.invalid");
    assert_eq!(email_in(&fx.paths, &other), "global@example.invalid");
    let ssh = git(&fx.paths, &repo, &["config", "core.sshCommand"]);
    assert!(
        ssh.contains("IdentitiesOnly=yes") && ssh.contains("-i \""),
        "{ssh}"
    );

    let effective = effective_identity(&SystemRunner, &fx.paths, &repo).unwrap();
    assert_eq!(effective.email.as_deref(), Some("acme@example.invalid"));
    assert_eq!(effective.name.as_deref(), Some("Test User"));
    assert_eq!(effective.source, EffectiveSource::Zptah);
    let effective = effective_identity(&SystemRunner, &fx.paths, &other).unwrap();
    assert_eq!(effective.source, EffectiveSource::Global);
}

#[test]
fn detection_reports_a_foreign_include_and_repo_config() {
    let fx = fixture();
    let project = fx.root.join("proj");
    init_repo(&fx.paths, &project);
    let foreign = fx.root.join("zit-work.gitconfig");
    std::fs::write(&foreign, "[user]\n\temail = zit@example.invalid\n").unwrap();
    let pattern = git_dir_pattern(&std::fs::canonicalize(&project).unwrap().to_string_lossy());
    let key = format!("includeIf.{}{pattern}.path", include_prefix());
    git(
        &fx.paths,
        &fx.root,
        &[
            "config",
            "--global",
            &key,
            &forward_slashes(&foreign.to_string_lossy()),
        ],
    );

    let effective = effective_identity(&SystemRunner, &fx.paths, &project).unwrap();
    assert_eq!(effective.email.as_deref(), Some("zit@example.invalid"));
    assert_eq!(effective.source, EffectiveSource::OtherInclude);

    git(
        &fx.paths,
        &project,
        &["config", "user.email", "repo@example.invalid"],
    );
    let effective = effective_identity(&SystemRunner, &fx.paths, &project).unwrap();
    assert_eq!(effective.email.as_deref(), Some("repo@example.invalid"));
    assert_eq!(effective.source, EffectiveSource::Repo);
}

#[test]
fn generated_file_keeps_quotes_and_forward_slashes() {
    let fx = fixture();
    let key = fx.root.join("a key dir").join("id");
    let identity = create_identity(
        &fx.store,
        &fx.paths,
        &IdentityFields {
            name: "Ann \"A\" Lee".into(),
            ..fields("quoted", "ann@example.invalid", &key.to_string_lossy())
        },
    )
    .unwrap();
    let file = fx.paths.identity_file(&identity.id);
    let name = git(
        &fx.paths,
        &fx.root,
        &["config", "--file", &file.to_string_lossy(), "user.name"],
    );
    assert_eq!(name.trim(), "Ann \"A\" Lee");
    let ssh = git(
        &fx.paths,
        &fx.root,
        &[
            "config",
            "--file",
            &file.to_string_lossy(),
            "core.sshCommand",
        ],
    );
    let expected = format!(
        "ssh -i \"{}\" -o IdentitiesOnly=yes",
        forward_slashes(&key.to_string_lossy())
    );
    assert_eq!(ssh.trim(), expected);
}

#[test]
fn windows_path_forms() {
    assert_eq!(strip_verbatim(r"\\?\C:\Users\me"), r"C:\Users\me");
    assert_eq!(strip_verbatim(r"\\?\UNC\srv\share\p"), r"\\srv\share\p");
    assert_eq!(strip_verbatim("/home/me"), "/home/me");
    assert_eq!(
        git_dir_pattern(r"\\?\C:\Users\me\proj"),
        "C:/Users/me/proj/"
    );
    assert_eq!(git_dir_pattern("/home/me/proj/"), "/home/me/proj/");
    assert_eq!(git_dir_pattern("/home/me/pro[j]"), "/home/me/pro\\[j]/");
    assert_eq!(forward_slashes(r"C:\a\b"), "C:/a/b");
}

#[test]
fn include_condition_matches_the_platform() {
    let keys = include_keys(Path::new("/tmp"));
    let want = if cfg!(target_os = "linux") {
        "includeIf.gitdir:"
    } else {
        "includeIf.gitdir/i:"
    };
    assert!(
        keys.iter()
            .all(|k| k.starts_with(want) && k.ends_with("/.path")),
        "{keys:?}"
    );
}

#[test]
fn identity_crud_and_validation() {
    let fx = fixture();
    let a = make_identity(&fx, "Acme Co", "a@example.invalid");
    assert_eq!(a.id, "acme-co");
    assert_eq!(a.host, DEFAULT_HOST);
    assert!(fx.paths.identity_file(&a.id).is_file());
    assert!(create_identity(
        &fx.store,
        &fx.paths,
        &fields("acme co", "x@example.invalid", "/k")
    )
    .is_err());
    assert!(create_identity(&fx.store, &fx.paths, &fields("bad", "no-at", "/k")).is_err());
    assert!(create_identity(&fx.store, &fx.paths, &fields("", "x@example.invalid", "/k")).is_err());

    let updated = update_identity(
        &fx.store,
        &fx.paths,
        &a.id,
        &fields("Acme Co", "new@example.invalid", "/k"),
    )
    .unwrap();
    assert_eq!(updated.email, "new@example.invalid");
    assert!(std::fs::read_to_string(fx.paths.identity_file(&a.id))
        .unwrap()
        .contains("new@example.invalid"));
    assert_eq!(list_identities(&fx.store).unwrap().len(), 1);
}

#[test]
fn delete_is_refused_while_linked_and_key_files_are_optional() {
    let fx = fixture();
    std::fs::create_dir_all(&fx.paths.ssh_dir).unwrap();
    let key = fx.paths.ssh_dir.join("id_ed25519_zptah_del");
    std::fs::write(&key, "fake private").unwrap();
    std::fs::write(public_key_path(&key), "ssh-ed25519 AAAA fake").unwrap();
    let identity = create_identity(
        &fx.store,
        &fx.paths,
        &fields("del", "d@example.invalid", &key.to_string_lossy()),
    )
    .unwrap();
    let project = fx.root.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let project_str = project.to_string_lossy().into_owned();
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &project_str,
        &identity.id,
    )
    .unwrap();

    assert_eq!(
        delete_identity(&fx.store, &fx.paths, &identity.id, true),
        Err(DeleteError::InUse(vec![project_str.clone()]))
    );
    assert!(key.exists());

    unlink_project(&fx.store, &fx.paths, &SystemRunner, &project_str).unwrap();
    delete_identity(&fx.store, &fx.paths, &identity.id, false).unwrap();
    assert!(key.exists() && !fx.paths.identity_file(&identity.id).exists());
    assert!(list_identities(&fx.store).unwrap().is_empty());

    let again = create_identity(
        &fx.store,
        &fx.paths,
        &fields("del", "d@example.invalid", &key.to_string_lossy()),
    )
    .unwrap();
    delete_identity(&fx.store, &fx.paths, &again.id, true).unwrap();
    assert!(!key.exists() && !public_key_path(&key).exists());
    assert_eq!(
        delete_identity(&fx.store, &fx.paths, "nope", false),
        Err(DeleteError::NotFound)
    );
}

#[test]
fn delete_never_removes_a_key_outside_the_ssh_dir() {
    let fx = fixture();
    let key = fx.root.join("elsewhere_key");
    std::fs::write(&key, "fake").unwrap();
    let identity = create_identity(
        &fx.store,
        &fx.paths,
        &fields("out", "o@example.invalid", &key.to_string_lossy()),
    )
    .unwrap();
    delete_identity(&fx.store, &fx.paths, &identity.id, true).unwrap();
    assert!(key.exists());
}

type Reply = Box<dyn Fn(&Cmd) -> Result<CmdOutput, String> + Send + Sync>;

/// Fake runner: records calls and answers with `reply`.
struct Fake {
    calls: Mutex<Vec<Cmd>>,
    reply: Reply,
}

impl Fake {
    fn new(reply: impl Fn(&Cmd) -> Result<CmdOutput, String> + Send + Sync + 'static) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            reply: Box::new(reply),
        }
    }
    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl IdentityRunner for Fake {
    fn run(&self, cmd: &Cmd) -> Result<CmdOutput, String> {
        self.calls.lock().unwrap().push(cmd.clone());
        (self.reply)(cmd)
    }
}

fn ok(stdout: &str, stderr: &str, code: i32) -> Result<CmdOutput, String> {
    Ok(CmdOutput {
        code: Some(code),
        stdout: stdout.into(),
        stderr: stderr.into(),
    })
}

#[test]
fn keygen_refuses_to_overwrite() {
    let fx = fixture();
    std::fs::create_dir_all(&fx.paths.ssh_dir).unwrap();
    let key = default_key_path(&fx.paths, "Acme");
    assert!(key.ends_with("id_ed25519_zptah_acme"));
    let fake = Fake::new(|_| ok("", "", 0));

    std::fs::write(&key, "existing").unwrap();
    assert!(generate_key(&fake, &fx.paths, &key, "a@example.invalid").is_err());
    std::fs::remove_file(&key).unwrap();
    std::fs::write(public_key_path(&key), "existing").unwrap();
    assert!(generate_key(&fake, &fx.paths, &key, "a@example.invalid").is_err());
    assert_eq!(fake.count(), 0);
    assert_eq!(
        std::fs::read_to_string(public_key_path(&key)).unwrap(),
        "existing"
    );
}

#[test]
fn keygen_runs_ssh_keygen_without_a_passphrase() {
    let fx = fixture();
    let key = default_key_path(&fx.paths, "Acme");
    let fake = Fake::new(|cmd| {
        let f = cmd.args.iter().position(|a| a == "-f").unwrap();
        std::fs::write(&cmd.args[f + 1], "fake").unwrap();
        std::fs::write(format!("{}.pub", cmd.args[f + 1]), "ssh-ed25519 AAAA c").unwrap();
        ok("", "", 0)
    });
    let files = generate_key(&fake, &fx.paths, &key, "a@example.invalid").unwrap();
    assert_eq!(files.private_path, key);
    let calls = fake.calls.lock().unwrap();
    assert_eq!(calls[0].tool, Tool::SshKeygen);
    let args = calls[0].args.join(" ");
    assert!(args.contains("-t ed25519") && args.contains("-C a@example.invalid"));
    assert_eq!(calls[0].args.last().map(String::as_str), Some(""));
    assert_eq!(calls[0].args[calls[0].args.len() - 2], "-N");
    drop(calls);
    assert_eq!(
        list_existing_keys(&fx.paths),
        vec![ExistingKey {
            private_path: key.clone(),
            public_path: public_key_path(&key)
        }]
    );
    assert_eq!(read_public_key(&key).unwrap(), "ssh-ed25519 AAAA c");
}

#[test]
fn existing_keys_skip_files_without_a_public_half() {
    let fx = fixture();
    std::fs::create_dir_all(&fx.paths.ssh_dir).unwrap();
    for name in ["id_a", "id_a.pub", "known_hosts", "config", "lonely.pub"] {
        std::fs::write(fx.paths.ssh_dir.join(name), "x").unwrap();
    }
    let keys = list_existing_keys(&fx.paths);
    assert_eq!(keys.len(), 1);
    assert!(keys[0].private_path.ends_with("id_a"));
    assert!(read_public_key(&fx.paths.ssh_dir.join("id_a")).is_err());
}

#[test]
fn ssh_greeting_parsing() {
    let text = "Hi acme-hoang! You've successfully authenticated, but GitHub does not provide shell access.";
    assert_eq!(parse_ssh_greeting(text).as_deref(), Some("acme-hoang"));
    assert_eq!(
        parse_ssh_greeting("Welcome to GitLab, @bob!").as_deref(),
        Some("bob")
    );
    assert_eq!(
        parse_ssh_greeting("git@github.com: Permission denied (publickey)."),
        None
    );
    assert_eq!(parse_ssh_greeting("Hi there you!"), None);
}

#[test]
fn ssh_test_treats_exit_1_with_greeting_as_success() {
    let fx = fixture();
    let fake = Fake::new(|_| {
        ok("", "Hi bob! You've successfully authenticated, but GitHub does not provide shell access.\n", 1)
    });
    let result = test_ssh(&fake, &fx.paths, Path::new("/k/id"), "github.com").unwrap();
    assert!(result.ok);
    assert_eq!(result.user.as_deref(), Some("bob"));
    let args = fake.calls.lock().unwrap()[0].args.clone();
    assert!(
        args.contains(&"IdentitiesOnly=yes".to_string())
            && args.contains(&"git@github.com".to_string())
    );

    let fake = Fake::new(|_| ok("", "git@github.com: Permission denied (publickey).\n", 255));
    let result = test_ssh(&fake, &fx.paths, Path::new("/k/id"), "github.com").unwrap();
    assert!(!result.ok);
    assert!(result.message.contains("Permission denied"));
}

#[test]
fn upload_reports_a_missing_scope() {
    let fx = fixture();
    let fake = Fake::new(|_| {
        ok("", "error: this API operation needs the \"admin:public_key\" scope. To request it, run: gh auth refresh -h github.com -s admin:public_key", 1)
    });
    assert_eq!(
        upload_public_key(&fake, &fx.paths, Path::new("/k/id.pub"), "acme"),
        Err(UploadError::MissingScope)
    );
    let calls = fake.calls.lock().unwrap();
    assert_eq!(
        calls[0].args,
        ["ssh-key", "add", "/k/id.pub", "--title", "zptah acme"]
    );
    drop(calls);
    let fake = Fake::new(|_| ok("", "HTTP 422: key is already in use", 1));
    assert!(matches!(
        upload_public_key(&fake, &fx.paths, Path::new("/k/id.pub"), "a"),
        Err(UploadError::Other(_))
    ));
    let fake = Fake::new(|_| Err("not found".into()));
    assert!(matches!(
        upload_public_key(&fake, &fx.paths, Path::new("/k/id.pub"), "a"),
        Err(UploadError::GhUnavailable(_))
    ));
    let fake = Fake::new(|_| ok("", "", 0));
    assert_eq!(
        upload_public_key(&fake, &fx.paths, Path::new("/k/id.pub"), "a"),
        Ok(())
    );
}

#[test]
fn gh_account_reads_the_login() {
    let fx = fixture();
    let fake = Fake::new(|_| ok("{\"login\":\"hoang\",\"id\":1}", "", 0));
    assert_eq!(gh_account(&fake, &fx.paths).unwrap(), "hoang");
    let fake = Fake::new(|_| ok("", "not logged in", 1));
    assert!(gh_account(&fake, &fx.paths).is_err());
}

#[test]
fn remote_url_detection_and_conversion() {
    assert_eq!(
        classify_remote_url("https://github.com/o/r.git"),
        RemoteKind::Https
    );
    assert_eq!(
        classify_remote_url("git@github.com:o/r.git"),
        RemoteKind::Ssh
    );
    assert_eq!(
        classify_remote_url("ssh://git@github.com/o/r"),
        RemoteKind::Ssh
    );
    assert_eq!(classify_remote_url("/local/path"), RemoteKind::Other);
    assert_eq!(
        ssh_url_for("https://github.com/o/r.git").as_deref(),
        Some("git@github.com:o/r.git")
    );
    assert_eq!(
        ssh_url_for("https://github.com/o/r/").as_deref(),
        Some("git@github.com:o/r")
    );
    assert_eq!(ssh_url_for("https://user:tok@github.com/o/r"), None);
    assert_eq!(ssh_url_for("git@github.com:o/r.git"), None);
    assert_eq!(ssh_url_for("https://github.com/o"), None);
}

#[test]
fn inspect_and_switch_remote_with_real_git() {
    let fx = fixture();
    let project = fx.root.join("proj");
    init_repo(&fx.paths, &project);
    assert_eq!(
        inspect_remote(&SystemRunner, &fx.paths, &project).unwrap(),
        None
    );
    git(
        &fx.paths,
        &project,
        &["remote", "add", "origin", "https://github.com/o/r.git"],
    );
    let info = inspect_remote(&SystemRunner, &fx.paths, &project)
        .unwrap()
        .unwrap();
    assert_eq!(info.kind, RemoteKind::Https);
    assert_eq!(info.ssh_url.as_deref(), Some("git@github.com:o/r.git"));
    assert_eq!(
        switch_remote_to_ssh(&SystemRunner, &fx.paths, &project).unwrap(),
        "git@github.com:o/r.git"
    );
    let info = inspect_remote(&SystemRunner, &fx.paths, &project)
        .unwrap()
        .unwrap();
    assert_eq!(info.kind, RemoteKind::Ssh);
    assert!(switch_remote_to_ssh(&SystemRunner, &fx.paths, &project).is_err());
}

#[test]
fn slugs_are_file_safe() {
    assert_eq!(slugify("Hoang @ Acme!"), "hoang-acme");
    assert_eq!(slugify("../../x"), "x");
    assert_eq!(slugify("***"), "identity");
}

#[test]
fn a_picked_key_is_never_deleted_and_a_generated_one_lists_its_files() {
    let fx = fixture();
    std::fs::create_dir_all(&fx.paths.ssh_dir).unwrap();
    let picked = fx.paths.ssh_dir.join("id_ed25519");
    std::fs::write(&picked, "fake private").unwrap();
    std::fs::write(public_key_path(&picked), "ssh-ed25519 AAAA fake").unwrap();
    let identity = create_identity(
        &fx.store,
        &fx.paths,
        &fields("mine", "m@example.invalid", &picked.to_string_lossy()),
    )
    .unwrap();
    let all = list_identities(&fx.store).unwrap();
    assert!(deletable_key_files(&fx.paths, &identity, &all).is_empty());
    delete_identity(&fx.store, &fx.paths, &identity.id, true).unwrap();
    assert!(picked.exists() && public_key_path(&picked).exists());

    let generated = fx.paths.ssh_dir.join("id_ed25519_zptah_gen");
    std::fs::write(&generated, "fake private").unwrap();
    std::fs::write(public_key_path(&generated), "ssh-ed25519 AAAA fake").unwrap();
    let identity = create_identity(
        &fx.store,
        &fx.paths,
        &fields("gen", "g@example.invalid", &generated.to_string_lossy()),
    )
    .unwrap();
    let all = list_identities(&fx.store).unwrap();
    assert_eq!(
        deletable_key_files(&fx.paths, &identity, &all),
        vec![generated.clone(), public_key_path(&generated)]
    );
    // A second identity sharing the key keeps it.
    let other = create_identity(
        &fx.store,
        &fx.paths,
        &fields("gen2", "g2@example.invalid", &generated.to_string_lossy()),
    )
    .unwrap();
    let all = list_identities(&fx.store).unwrap();
    assert!(deletable_key_files(&fx.paths, &identity, &all).is_empty());
    delete_identity(&fx.store, &fx.paths, &other.id, true).unwrap();
    assert!(generated.exists());
}

#[test]
fn home_is_found_from_the_process_environment_alone() {
    let vars = |home: &'static str| {
        move |key: &str| (key == "HOME" || key == "USERPROFILE").then(|| home.to_string())
    };
    let paths = Paths::from_lookup(vars("/users/someone")).unwrap();
    assert_eq!(paths.home, PathBuf::from("/users/someone"));
    assert_eq!(paths.ssh_dir, PathBuf::from("/users/someone/.ssh"));
    assert!(paths.env.is_empty());
    assert!(Paths::from_lookup(|_| None).is_none());
    assert!(Paths::from_lookup(vars("")).is_none());
    let drive = |key: &str| match key {
        "HOMEDRIVE" => Some("C:".to_string()),
        "HOMEPATH" => Some("/Users/x".to_string()),
        _ => None,
    };
    assert_eq!(
        Paths::from_lookup(drive).unwrap().home,
        PathBuf::from("C:/Users/x")
    );
}

/// A fixture whose home folder has `dir` as a component.
fn fixture_in(dir: &str) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join(dir);
    std::fs::create_dir_all(&root).unwrap();
    let paths = Paths::isolated(&root);
    std::fs::create_dir_all(&paths.home).unwrap();
    let store = store(&root);
    Fixture {
        _dir: tmp,
        root,
        paths,
        store,
    }
}

#[test]
fn detection_classifies_origins_that_git_would_quote() {
    // Non-ASCII folder names (git would C-quote the origin).
    // A backslash in a folder name is not covered: the rules use forward slashes on every
    // platform, which only matches on Windows.
    let name = "ho\u{e0}ng v\u{1ec7}";
    {
        let fx = fixture_in(name);
        let identity = make_identity(&fx, "acme", "acme@example.invalid");
        let project = fx.root.join("proj");
        init_repo(&fx.paths, &project);
        git(
            &fx.paths,
            &fx.root,
            &["config", "--global", "user.email", "global@example.invalid"],
        );
        let outside = fx.root.join("elsewhere");
        init_repo(&fx.paths, &outside);
        let e = effective_identity(&SystemRunner, &fx.paths, &outside).unwrap();
        assert_eq!(e.source, EffectiveSource::Global, "{name}");
        assert_eq!(e.email.as_deref(), Some("global@example.invalid"));
        link_project(
            &fx.store,
            &fx.paths,
            &SystemRunner,
            &project.to_string_lossy(),
            &identity.id,
        )
        .unwrap();
        let e = effective_identity(&SystemRunner, &fx.paths, &project).unwrap();
        assert_eq!(e.source, EffectiveSource::Zptah, "{name}");
        assert_eq!(e.email.as_deref(), Some("acme@example.invalid"));
    }
}

#[test]
fn origin_output_is_split_on_nul() {
    assert_eq!(
        parse_show_origin("file:/h/a\\b/c\0v@x\0"),
        Some(("file:/h/a\\b/c".to_string(), "v@x".to_string()))
    );
    assert_eq!(parse_show_origin(""), None);
}

#[test]
fn key_paths_that_a_shell_would_expand_are_refused() {
    let fx = fixture();
    for bad in ["/k/a\"b", "/k/$HOME/id", "/k/`x`/id"] {
        let err = create_identity(
            &fx.store,
            &fx.paths,
            &fields("bad", "b@example.invalid", bad),
        )
        .unwrap_err();
        assert!(err.contains("shell"), "{bad}: {err}");
    }
    assert!(list_identities(&fx.store).unwrap().is_empty());
}

#[test]
fn check_new_identity_refuses_before_anything_is_written() {
    let fx = fixture();
    assert!(check_new_identity(&fx.store, &fields("l", "no-at", "/k/id")).is_err());
    assert!(check_new_identity(&fx.store, &fields("l", "a@b.example", "/k/id")).is_ok());
    make_identity(&fx, "taken", "t@example.invalid");
    assert!(check_new_identity(&fx.store, &fields("Taken", "a@b.example", "/k/id")).is_err());
}

#[test]
fn the_first_write_leaves_a_marker_when_there_was_no_global_config() {
    let fx = fixture();
    let identity = make_identity(&fx, "acme", "acme@example.invalid");
    let project = fx.root.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    assert!(!fx.paths.global_gitconfig.exists());
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &project.to_string_lossy(),
        &identity.id,
    )
    .unwrap();
    assert!(!fx.paths.backup_file().exists());
    assert!(fx.paths.git_dir().join("gitconfig.backup.none").exists());
    // The next write must not back up the file zptah created.
    let other = fx.root.join("proj2");
    std::fs::create_dir_all(&other).unwrap();
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &other.to_string_lossy(),
        &identity.id,
    )
    .unwrap();
    assert!(!fx.paths.backup_file().exists());
}

#[cfg(unix)]
#[test]
fn unlink_finds_the_rules_of_a_project_that_moved() {
    let fx = fixture();
    let identity = make_identity(&fx, "acme", "acme@example.invalid");
    let real = fx.root.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let alias = fx.root.join("alias");
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    let alias_str = alias.to_string_lossy().into_owned();
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &alias_str,
        &identity.id,
    )
    .unwrap();
    assert!(include_lines(&fx.paths) >= 2);
    // The alias is gone: only the recorded keys still name the real folder.
    std::fs::remove_file(&alias).unwrap();
    unlink_project(&fx.store, &fx.paths, &SystemRunner, &alias_str).unwrap();
    assert_eq!(
        include_lines(&fx.paths),
        0,
        "{}",
        global_config_text(&fx.paths)
    );
}

#[test]
fn a_duplicated_zptah_value_is_removed_and_a_foreign_one_stays() {
    let fx = fixture();
    let identity = make_identity(&fx, "acme", "acme@example.invalid");
    let project = fx.root.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let project_str = project.to_string_lossy().into_owned();
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &project_str,
        &identity.id,
    )
    .unwrap();
    let key = include_keys(&project).remove(0);
    let file = forward_slashes(&fx.paths.identity_file(&identity.id).to_string_lossy());
    git(
        &fx.paths,
        &fx.root,
        &["config", "--global", "--add", &key, &file],
    );
    git(
        &fx.paths,
        &fx.root,
        &["config", "--global", "--add", &key, "/foreign.cfg"],
    );
    unlink_project(&fx.store, &fx.paths, &SystemRunner, &project_str).unwrap();
    let text = global_config_text(&fx.paths);
    assert!(
        text.contains("/foreign.cfg") && !text.contains(".gitconfig\n"),
        "{text}"
    );
    assert!(!text.contains(&file), "{text}");
}

#[test]
fn the_shared_store_variants_link_and_unlink() {
    let fx = fixture();
    let identity = make_identity(&fx, "acme", "acme@example.invalid");
    let project = fx.root.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let project_str = project.to_string_lossy().into_owned();
    let shared = Mutex::new(fx.store);
    link_project_shared(
        &shared,
        &fx.paths,
        &SystemRunner,
        &project_str,
        &identity.id,
    )
    .unwrap();
    assert!(linked_identity(&shared.lock().unwrap(), &project_str)
        .unwrap()
        .is_some());
    unlink_project_shared(&shared, &fx.paths, &SystemRunner, &project_str).unwrap();
    assert!(linked_identity(&shared.lock().unwrap(), &project_str)
        .unwrap()
        .is_none());
    assert_eq!(include_lines(&fx.paths), 0);
}

#[test]
fn an_apostrophe_in_the_key_path_is_accepted_and_the_command_is_intact() {
    let fx = fixture();
    let key = "/home/John O'Brien/.ssh/id_x";
    let identity = create_identity(
        &fx.store,
        &fx.paths,
        &fields("obrien", "o@example.invalid", key),
    )
    .unwrap();
    let file = fx.paths.identity_file(&identity.id);
    let ssh = git(
        &fx.paths,
        &fx.root,
        &[
            "config",
            "--file",
            &file.to_string_lossy(),
            "core.sshCommand",
        ],
    );
    assert_eq!(
        ssh.trim(),
        "ssh -i \"/home/John O'Brien/.ssh/id_x\" -o IdentitiesOnly=yes"
    );
    // Git runs the command through `sh -c`: the path must arrive as one argument.
    #[cfg(unix)]
    {
        let probe = ssh.trim().replacen("ssh ", "printf '%s\\n' ", 1);
        let out = std::process::Command::new("sh")
            .args(["-c", &probe])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("-i\n{key}\n-o\nIdentitiesOnly=yes\n")
        );
    }
}

#[test]
fn an_email_from_the_xdg_global_config_is_global() {
    let fx = fixture();
    let mut paths = fx.paths.clone();
    paths.env.retain(|(k, _)| k != "GIT_CONFIG_GLOBAL");
    let xdg = paths.home.join(".config").join("git").join("config");
    std::fs::create_dir_all(xdg.parent().unwrap()).unwrap();
    std::fs::write(&xdg, "[user]\n\temail = xdg@example.invalid\n").unwrap();
    let repo = fx.root.join("repo");
    init_repo(&paths, &repo);
    let e = effective_identity(&SystemRunner, &paths, &repo).unwrap();
    assert_eq!(e.email.as_deref(), Some("xdg@example.invalid"));
    assert_eq!(e.source, EffectiveSource::Global);
}

#[cfg(unix)]
#[test]
fn relinking_after_the_project_moved_removes_the_old_recorded_rules() {
    let fx = fixture();
    let identity = make_identity(&fx, "acme", "acme@example.invalid");
    let real = fx.root.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let alias = fx.root.join("alias");
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    let alias_str = alias.to_string_lossy().into_owned();
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &alias_str,
        &identity.id,
    )
    .unwrap();
    assert_eq!(include_lines(&fx.paths), 2);
    // The alias now points somewhere else: the canonical rule of `real` is stale.
    let other = fx.root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::remove_file(&alias).unwrap();
    std::os::unix::fs::symlink(&other, &alias).unwrap();
    link_project(
        &fx.store,
        &fx.paths,
        &SystemRunner,
        &alias_str,
        &identity.id,
    )
    .unwrap();
    let text = global_config_text(&fx.paths);
    assert!(!text.contains("/real/"), "{text}");
    assert!(text.contains("/other/"), "{text}");
    assert_eq!(include_lines(&fx.paths), 2);
}
