//! The "Git identity" page of the Project settings dialog: which identity (name, email and SSH
//! key) git uses inside the project's folder. The core (`monocode_core::git_identity`) does the
//! work; this view only asks. Every call runs on the background executor (`git`, `ssh`,
//! `ssh-keygen` and `gh` can block), one at a time, and an answer is dropped when a newer
//! reload was asked for.
use crate::{
    cloud_dialog_ui::{alert, button, field_box, muted},
    cloud_settings::SELECT_PRIORITY,
    input::{self, Input},
    popover::{AnchorSlot, Choice, ChoiceEvent, Choices, Popover},
    runtime::{Database, locked},
    settings::widgets::checkbox,
    theme::*,
};
use gpui::{
    AnyElement, App, Context, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight,
    IntoElement, Render, Role, SharedString, Window, div, prelude::*, px, rgb,
};
use monocode_core::git_identity::{
    self as core, DeleteError, EffectiveIdentity, EffectiveSource, ExistingKey, Identity,
    IdentityFields, IdentityRunner, Paths, RemoteInfo, RemoteKind, SshTest, SystemRunner,
    UploadError,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const GREEN: u32 = 0x34d399;
const AMBER: u32 = 0xfbbf24;

/// Shown for a `remote://` project: its folder is on another machine.
pub(crate) const REMOTE_NOTE: &str = "Not available for remote projects.";
/// Said wherever a key is generated (owner decision D4).
pub(crate) const NO_PASSPHRASE_NOTE: &str =
    "The new key has no passphrase, so it can be used without a prompt.";

/// The outside world the page reaches.
#[derive(Clone)]
pub(crate) struct Env {
    pub store: Database,
    /// `None` when the home folder cannot be found.
    pub paths: Option<Paths>,
    pub runner: Arc<dyn IdentityRunner>,
}

impl Env {
    /// The real world. Tests install an [`EnvOverride`] so a page opened through the shell
    /// reaches only its fakes.
    pub(crate) fn for_shell(store: Database, cx: &App) -> Self {
        if let Some(over) = cx.try_global::<EnvOverride>() {
            return over.0.clone();
        }
        Self {
            store,
            paths: Paths::system(),
            runner: Arc::new(SystemRunner),
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct EnvOverride(pub Env);
impl gpui::Global for EnvOverride {}

/// What one reload found.
#[derive(Clone, Debug)]
struct Snapshot {
    identities: Vec<Identity>,
    /// The identity this project is linked to.
    linked: Option<String>,
    effective: Result<EffectiveIdentity, String>,
    /// Whether the project folder is a git repository (`includeIf gitdir:` needs one).
    is_repo: bool,
    remote: Result<Option<RemoteInfo>, String>,
    keys: Vec<ExistingKey>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Upload {
    Idle,
    /// Reading the account `gh` is signed in as.
    Checking,
    /// Waiting for the user to confirm the account.
    Confirm(String),
    Uploading,
    Done(String),
    /// The token lacks `admin:public_key`: the fix and the manual fallback are shown.
    MissingScope,
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KeyChoice {
    Generate,
    Existing(usize),
}

struct NewForm {
    label: Entity<Input>,
    name: Entity<Input>,
    email: Entity<Input>,
    key: KeyChoice,
}

struct OpenSelect {
    choices: Choices<String>,
}

pub(crate) struct GitIdentitySettings {
    env: Env,
    project: String,
    remote: bool,
    focus: FocusHandle,
    snapshot: Option<Snapshot>,
    /// The last "Test connection" result, with the identity it was run for.
    ssh: Option<(String, Result<SshTest, String>)>,
    reload_gen: u64,
    /// The identity the rows show: the linked one, or the one just unlinked.
    shown: Option<String>,
    busy: Option<&'static str>,
    error: Option<String>,
    notice: Option<String>,
    name: Entity<Input>,
    email: Entity<Input>,
    new: Option<NewForm>,
    upload: Upload,
    confirm_switch: bool,
    /// `Some(delete the key files too)` while the delete confirmation is up.
    confirm_delete: Option<bool>,
    /// The key files the delete panel offers, read when it opens (not while drawing).
    deletable: Vec<PathBuf>,
    select: Option<OpenSelect>,
    select_anchor: AnchorSlot,
    _events: Vec<gpui::Subscription>,
}

fn field(
    label: &'static str,
    placeholder: &'static str,
    cx: &mut Context<GitIdentitySettings>,
) -> Entity<Input> {
    cx.new(|cx| Input::field(label, placeholder, content(0.35), cx))
}

/// `path` with the home folder written as `~`.
fn tilde(path: &str, home: Option<&Path>) -> String {
    if let Some(home) = home
        && let Ok(rest) = Path::new(path).strip_prefix(home)
    {
        let rest = rest.to_string_lossy().replace('\\', "/");
        return if rest.is_empty() {
            "~".into()
        } else {
            format!("~/{rest}")
        };
    }
    path.to_owned()
}

fn source_label(source: &EffectiveSource) -> &'static str {
    match source {
        EffectiveSource::Zptah => "zptah rule",
        EffectiveSource::Repo => "repository config",
        EffectiveSource::Global => "global git config",
        EffectiveSource::OtherInclude => "another git include rule",
        EffectiveSource::Other => "command line or environment",
    }
}

impl GitIdentitySettings {
    pub(crate) fn new(project: String, env: Env, cx: &mut Context<Self>) -> Self {
        let remote = project.starts_with(monocode_core::remote::REMOTE_PATH_PREFIX);
        let name = field("Name", "Your name", cx);
        let email = field("Email", "you@example.com", cx);
        let events = [&name, &email]
            .into_iter()
            .map(|input| cx.subscribe(input, |_, _, _: &input::Changed, cx| cx.notify()))
            .collect();
        let mut this = Self {
            env,
            project,
            remote,
            focus: cx.focus_handle(),
            snapshot: None,
            ssh: None,
            reload_gen: 0,
            shown: None,
            busy: None,
            error: None,
            notice: None,
            name,
            email,
            new: None,
            upload: Upload::Idle,
            confirm_switch: false,
            confirm_delete: None,
            deletable: Vec::new(),
            select: None,
            select_anchor: AnchorSlot::default(),
            _events: events,
        };
        if !remote {
            this.reload(cx);
        }
        this
    }

    // ------------------------------------------------------------------ state

    fn home(&self) -> Option<&Path> {
        self.env.paths.as_ref().map(|p| p.home.as_path())
    }

    fn shown_identity(&self) -> Option<&Identity> {
        let id = self.shown.as_ref()?;
        self.snapshot
            .as_ref()?
            .identities
            .iter()
            .find(|i| &i.id == id)
    }

    fn linked_id(&self) -> Option<&str> {
        self.snapshot.as_ref()?.linked.as_deref()
    }

    fn is_linked(&self) -> bool {
        self.shown.is_some() && self.shown.as_deref() == self.linked_id()
    }

    /// Whether something floats above the page that Escape closes first.
    pub(crate) fn select_open(&self) -> bool {
        self.select.is_some()
    }

    /// Closes what is open above the page: a select list, then a confirmation, then the New
    /// identity form. True when something was closed.
    pub(crate) fn dismiss_transient(
        &mut self,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(open) = self.select.take() {
            match window {
                Some(window) => open.choices.close(window, cx),
                None => {
                    open.choices.release(cx);
                }
            }
            cx.notify();
            return true;
        }
        if self.confirm_switch || self.confirm_delete.is_some() || self.new.is_some() {
            self.confirm_switch = false;
            self.confirm_delete = None;
            self.new = None;
            cx.notify();
            return true;
        }
        false
    }

    fn sync_inputs(&mut self, cx: &mut Context<Self>) {
        let (name, email) = self
            .shown_identity()
            .map(|i| (i.name.clone(), i.email.clone()))
            .unwrap_or_default();
        self.name.update(cx, |input, cx| input.set_text(name, cx));
        self.email.update(cx, |input, cx| input.set_text(email, cx));
    }

    fn dirty(&self, cx: &App) -> bool {
        self.shown_identity().is_some_and(|i| {
            self.name.read(cx).content.trim() != i.name
                || self.email.read(cx).content.trim() != i.email
        })
    }

    // ------------------------------------------------------------------ background work

    /// Runs `work` off the UI thread and then `done` with its answer. One job at a time.
    fn run<T: Send + 'static>(
        &mut self,
        busy: &'static str,
        work: impl FnOnce(Env) -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(busy);
        self.error = None;
        self.notice = None;
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let out = cx
                .background_executor()
                .spawn(async move { work(env) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = None;
                done(this, out, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Reads identities, link, effective email, `ssh -T` and the remote again.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if self.remote {
            return;
        }
        self.reload_gen += 1;
        let generation = self.reload_gen;
        let (env, project) = (self.env.clone(), self.project.clone());
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { load(&env, &project) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.reload_gen != generation {
                    return;
                }
                match loaded {
                    Ok(snapshot) => {
                        let keep = this
                            .shown
                            .as_ref()
                            .is_some_and(|id| snapshot.identities.iter().any(|i| &i.id == id));
                        if snapshot.linked.is_some() || !keep {
                            this.shown = snapshot.linked.clone();
                        }
                        this.snapshot = Some(snapshot);
                        this.sync_inputs(cx);
                    }
                    Err(message) => this.error = Some(message),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn link(&mut self, id: String, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let project = self.project.clone();
        self.shown = Some(id.clone());
        self.upload = Upload::Idle;
        self.ssh = None;
        self.run(
            "Linking...",
            move |env| {
                let paths = env.paths.as_ref().ok_or("Home folder not found")?;
                core::link_project_shared(&env.store, paths, &*env.runner, &project, &id)
            },
            |this, result: Result<(), String>, cx| {
                this.error = result.err();
                this.reload(cx);
            },
            cx,
        );
    }

    fn unlink(&mut self, cx: &mut Context<Self>) {
        self.ssh = None;
        let project = self.project.clone();
        self.run(
            "Unlinking...",
            move |env| {
                let paths = env.paths.as_ref().ok_or("Home folder not found")?;
                core::unlink_project_shared(&env.store, paths, &*env.runner, &project)
            },
            |this, result: Result<(), String>, cx| {
                match result {
                    Ok(()) => this.notice = Some("Unlinked from this project.".into()),
                    Err(message) => this.error = Some(message),
                }
                this.reload(cx);
            },
            cx,
        );
    }

    fn save_edits(&mut self, cx: &mut Context<Self>) {
        let Some(identity) = self.shown_identity().cloned() else {
            return;
        };
        let fields = IdentityFields {
            label: identity.label.clone(),
            name: self.name.read(cx).content.trim().to_owned(),
            email: self.email.read(cx).content.trim().to_owned(),
            key_path: identity.key_path.clone(),
            host: identity.host.clone(),
        };
        self.run(
            "Saving...",
            move |env| {
                let paths = env.paths.as_ref().ok_or("Home folder not found")?;
                let store = locked(&env.store)?;
                core::update_identity(&store, paths, &identity.id, &fields).map(|_| ())
            },
            |this, result: Result<(), String>, cx| {
                match result {
                    Ok(()) => this.notice = Some("Saved.".into()),
                    Err(message) => this.error = Some(message),
                }
                this.reload(cx);
            },
            cx,
        );
    }

    fn create(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.new else {
            return;
        };
        let (label, name, email) = (
            form.label.read(cx).content.trim().to_owned(),
            form.name.read(cx).content.trim().to_owned(),
            form.email.read(cx).content.trim().to_owned(),
        );
        if label.is_empty() || name.is_empty() || email.is_empty() {
            self.error = Some("Label, name and email are required.".into());
            cx.notify();
            return;
        }
        let existing = match form.key {
            KeyChoice::Generate => None,
            KeyChoice::Existing(ix) => self
                .snapshot
                .as_ref()
                .and_then(|s| s.keys.get(ix))
                .map(|k| k.private_path.clone()),
        };
        if form.key != KeyChoice::Generate && existing.is_none() {
            self.error = Some("Pick a key.".into());
            cx.notify();
            return;
        }
        let project = self.project.clone();
        self.run(
            "Creating...",
            move |env| {
                let paths = env.paths.as_ref().ok_or("Home folder not found")?;
                let generate = existing.is_none();
                let key = existing.unwrap_or_else(|| core::default_key_path(paths, &label));
                let fields = IdentityFields {
                    label,
                    name,
                    email: email.clone(),
                    key_path: key.to_string_lossy().into_owned(),
                    host: String::new(),
                };
                // Refuse before a key is generated, so a bad form leaves nothing behind.
                core::check_new_identity(&*locked(&env.store)?, &fields)?;
                let mut created = Vec::new();
                if generate {
                    let files = core::generate_key(&*env.runner, paths, &key, &email)?;
                    created = vec![files.private_path, files.public_path];
                }
                let made = (|| {
                    let identity = core::create_identity(&*locked(&env.store)?, paths, &fields)?;
                    core::link_project_shared(
                        &env.store,
                        paths,
                        &*env.runner,
                        &project,
                        &identity.id,
                    )?;
                    Ok::<_, String>(identity.id)
                })();
                if made.is_err() {
                    // Only what this job generated.
                    for file in created {
                        let _ = std::fs::remove_file(file);
                    }
                }
                made
            },
            |this, result: Result<String, String>, cx| {
                match result {
                    Ok(id) => {
                        this.new = None;
                        this.shown = Some(id);
                        this.upload = Upload::Idle;
                        this.notice = Some("Identity created and linked.".into());
                    }
                    Err(message) => this.error = Some(message),
                }
                this.reload(cx);
            },
            cx,
        );
    }

    fn delete(&mut self, delete_files: bool, cx: &mut Context<Self>) {
        let Some(id) = self.shown.clone() else {
            return;
        };
        self.run(
            "Deleting...",
            move |env| {
                let paths = env
                    .paths
                    .as_ref()
                    .ok_or(DeleteError::Other("Home folder not found".into()))?;
                let store = locked(&env.store).map_err(DeleteError::Other)?;
                core::delete_identity(&store, paths, &id, delete_files)
            },
            |this, result: Result<(), DeleteError>, cx| {
                this.confirm_delete = None;
                match result {
                    Ok(()) => {
                        this.shown = None;
                        this.notice = Some("Identity deleted.".into());
                    }
                    Err(DeleteError::InUse(projects)) => {
                        this.error = Some(format!(
                            "This identity is still used by {} project(s). Unlink it first.",
                            projects.len()
                        ));
                    }
                    Err(other) => this.error = Some(other.to_string()),
                }
                this.reload(cx);
            },
            cx,
        );
    }

    fn switch_origin(&mut self, cx: &mut Context<Self>) {
        self.confirm_switch = false;
        let project = self.project.clone();
        self.run(
            "Switching origin...",
            move |env| {
                let paths = env.paths.as_ref().ok_or("Home folder not found")?;
                core::switch_remote_to_ssh(&*env.runner, paths, Path::new(&project))
            },
            |this, result: Result<String, String>, cx| {
                match result {
                    Ok(url) => this.notice = Some(format!("origin now uses {url}")),
                    Err(message) => this.error = Some(message),
                }
                this.reload(cx);
            },
            cx,
        );
    }

    fn copy_public_key(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.shown_identity().map(|i| i.key_path.clone()) else {
            return;
        };
        self.run(
            "Reading the key...",
            move |_| core::read_public_key(Path::new(&key)),
            |this, result: Result<String, String>, cx| match result {
                Ok(text) => {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                    this.notice = Some("Public key copied.".into());
                }
                Err(message) => this.error = Some(message),
            },
            cx,
        );
    }

    /// First step of "Add to GitHub": say which account gets the key.
    fn add_to_github(&mut self, cx: &mut Context<Self>) {
        self.upload = Upload::Checking;
        self.run(
            "Checking the GitHub account...",
            |env| {
                let paths = env
                    .paths
                    .as_ref()
                    .ok_or(UploadError::Other("Home folder not found".into()))?;
                core::gh_account(&*env.runner, paths)
            },
            |this, result: Result<String, UploadError>, _| {
                this.upload = match result {
                    Ok(account) => Upload::Confirm(account),
                    Err(UploadError::MissingScope) => Upload::MissingScope,
                    Err(other) => Upload::Failed(other.to_string()),
                };
            },
            cx,
        );
    }

    fn confirm_upload(&mut self, cx: &mut Context<Self>) {
        let Upload::Confirm(account) = self.upload.clone() else {
            return;
        };
        let Some(identity) = self.shown_identity().cloned() else {
            return;
        };
        self.upload = Upload::Uploading;
        self.run(
            "Uploading the key...",
            move |env| {
                let paths = env
                    .paths
                    .as_ref()
                    .ok_or(UploadError::Other("Home folder not found".into()))?;
                let public = core::public_key_path(Path::new(&identity.key_path));
                core::upload_public_key(&*env.runner, paths, &public, &identity.label)
            },
            move |this, result: Result<(), UploadError>, _| {
                this.upload = match result {
                    Ok(()) => Upload::Done(account),
                    Err(UploadError::MissingScope) => Upload::MissingScope,
                    Err(other) => Upload::Failed(other.to_string()),
                };
            },
            cx,
        );
    }

    /// Runs `ssh -T` for the shown identity. A network call, so only on request.
    fn test_connection(&mut self, cx: &mut Context<Self>) {
        let Some(identity) = self.shown_identity().cloned() else {
            return;
        };
        self.run(
            "Testing the connection...",
            {
                let identity = identity.clone();
                move |env| {
                    let paths = env.paths.as_ref().ok_or("Home folder not found")?;
                    core::test_ssh(
                        &*env.runner,
                        paths,
                        Path::new(&identity.key_path),
                        &identity.host,
                    )
                }
            },
            move |this, result: Result<SshTest, String>, _| {
                this.ssh = Some((identity.id, result));
            },
            cx,
        );
    }

    // ------------------------------------------------------------------ the identity select

    fn choices(&self) -> Vec<Choice<String>> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        snapshot
            .identities
            .iter()
            .map(|i| Choice {
                value: i.id.clone(),
                label: format!("{} ({})", i.label, i.email).into(),
                checked: self.shown.as_ref() == Some(&i.id),
            })
            .collect()
    }

    fn toggle_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.select.take() {
            open.choices.close(window, cx);
            cx.notify();
            return;
        }
        let choices = self.choices();
        if choices.is_empty() || self.busy.is_some() {
            return;
        }
        let width = self
            .select_anchor
            .get()
            .map_or(260., |bounds| bounds.size.width.as_f32());
        let choices = Choices::open(
            "git-identity",
            choices,
            width,
            window,
            cx,
            |this, event, _, cx| {
                this.select = None;
                if let ChoiceEvent::Picked(id) = event
                    && this.linked_id() != Some(id.as_str())
                {
                    this.link(id, cx);
                }
                cx.notify();
            },
        );
        self.select = Some(OpenSelect { choices });
        cx.notify();
    }

    fn select_popover(&self, cx: &App) -> Option<Popover> {
        let open = self.select.as_ref()?;
        Some(
            open.choices
                .popover(&self.select_anchor, SELECT_PRIORITY, cx),
        )
    }

    fn open_new_form(&mut self, cx: &mut Context<Self>) {
        let form = NewForm {
            label: field("Label", "work", cx),
            name: field("Name", "Your name", cx),
            email: field("Email", "you@example.com", cx),
            key: KeyChoice::Generate,
        };
        self.new = Some(form);
        self.error = None;
        self.notice = None;
        cx.notify();
    }

    // ------------------------------------------------------------------ test hooks

    #[cfg(test)]
    pub(crate) fn fill_new_for_test(
        &mut self,
        label: &str,
        name: &str,
        email: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(form) = &self.new {
            for (input, text) in [
                (&form.label, label),
                (&form.name, name),
                (&form.email, email),
            ] {
                input.update(cx, |input, cx| input.set_text(text.into(), cx));
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn displayed_key_for_test(&self) -> Option<String> {
        let identity = self.shown_identity()?;
        Some(tilde(&identity.key_path, self.home()))
    }

    // ------------------------------------------------------------------ drawing

    fn row(label: &'static str, body: impl IntoElement) -> Div {
        div()
            .flex()
            .items_start()
            .gap_4()
            .py(px(6.))
            .child(
                div()
                    .w(px(84.))
                    .flex_shrink_0()
                    .pt(px(8.))
                    .text_size(px(12.))
                    .text_color(content(0.6))
                    .child(label),
            )
            .child(div().flex_1().min_w_0().child(body))
    }

    fn text(text: impl Into<SharedString>) -> Div {
        div()
            .min_w_0()
            .text_size(px(12.5))
            .line_height(px(20.))
            .child(text.into())
    }

    fn select_trigger(&self, label: String, cx: &mut Context<Self>) -> Div {
        let open = self.select.is_some();
        div().flex().flex_col().child(
            div()
                .id("git-identity-select")
                .debug_selector(|| "git-identity-select".into())
                .role(Role::ComboBox)
                .aria_label(label.clone())
                .aria_expanded(open)
                .relative()
                .h(px(34.))
                .min_w_0()
                .px_3()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .rounded_lg()
                .border_1()
                .border_color(content(if open { 0.3 } else { 0.15 }))
                .bg(content(0.03))
                .cursor_pointer()
                .text_size(px(12.5))
                .hover(|s| s.bg(content(0.06)))
                .on_click(cx.listener(|this, _, window, cx| this.toggle_select(window, cx)))
                .child(self.select_anchor.probe())
                .child(div().min_w_0().truncate().child(label))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(content(0.5))
                        .child(if open { "\u{25b4}" } else { "\u{25be}" }),
                ),
        )
    }

    fn act(
        &self,
        id: &'static str,
        label: &'static str,
        disabled: bool,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        let disabled = disabled || self.busy.is_some();
        let b = button(id, label, disabled);
        if disabled {
            b.into_any_element()
        } else {
            b.on_click(cx.listener(move |this, _, _, cx| run(this, cx)))
                .into_any_element()
        }
    }

    fn new_form(&self, form: &NewForm, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let keys = self
            .snapshot
            .as_ref()
            .map(|s| s.keys.clone())
            .unwrap_or_default();
        let home = self.home().map(Path::to_path_buf);
        let mut key_rows = div().flex().flex_col().gap(px(6.));
        key_rows = key_rows.child(self.key_option(
            "git-identity-key-generate".into(),
            "git-identity-key-generate".into(),
            "Generate a new ed25519 key",
            form.key == KeyChoice::Generate,
            cx,
            |this, cx| {
                if let Some(form) = &mut this.new {
                    form.key = KeyChoice::Generate;
                }
                cx.notify();
            },
        ));
        if form.key == KeyChoice::Generate {
            key_rows = key_rows.child(muted(NO_PASSPHRASE_NOTE));
        }
        for (ix, key) in keys.iter().enumerate() {
            let shown = tilde(&key.private_path.to_string_lossy(), home.as_deref());
            key_rows = key_rows.child(self.key_option(
                ElementId::NamedInteger("git-identity-key-existing".into(), ix as u64),
                format!("git-identity-key-existing-{ix}"),
                format!("Use {shown}"),
                form.key == KeyChoice::Existing(ix),
                cx,
                move |this, cx| {
                    if let Some(form) = &mut this.new {
                        form.key = KeyChoice::Existing(ix);
                    }
                    cx.notify();
                },
            ));
        }
        div()
            .id("git-identity-new")
            .debug_selector(|| "git-identity-new".into())
            .flex()
            .flex_col()
            .p_4()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("New identity"),
            )
            .child(Self::row(
                "Label",
                field_box("git-identity-new-label", &form.label),
            ))
            .child(Self::row(
                "Name",
                field_box("git-identity-new-name", &form.name),
            ))
            .child(Self::row(
                "Email",
                field_box("git-identity-new-email", &form.email),
            ))
            .child(Self::row("SSH key", key_rows))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(self.act(
                        "git-identity-new-cancel",
                        "Cancel",
                        false,
                        cx,
                        |this, cx| {
                            this.new = None;
                            this.error = None;
                            cx.notify();
                        },
                    ))
                    .child(self.act(
                        "git-identity-new-create",
                        "Create and link",
                        false,
                        cx,
                        |this, cx| this.create(cx),
                    )),
            )
    }

    fn key_option(
        &self,
        id: ElementId,
        selector: String,
        label: impl Into<SharedString>,
        selected: bool,
        cx: &mut Context<Self>,
        pick: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<Div> {
        let label = label.into();
        div()
            .id(id)
            .debug_selector(move || selector.clone())
            .role(Role::RadioButton)
            .aria_label(label.clone())
            .aria_toggled(if selected {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .text_size(px(12.5))
            .on_click(cx.listener(move |this, _, _, cx| pick(this, cx)))
            .child(
                div()
                    .size(px(12.))
                    .flex_shrink_0()
                    .rounded_full()
                    .border_1()
                    .border_color(content(0.4))
                    .when(selected, |d| d.bg(content(0.8))),
            )
            .child(div().min_w_0().truncate().child(label))
    }

    fn upload_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let panel = div().flex().flex_col().gap(px(6.)).mt(px(6.));
        match &self.upload {
            Upload::Idle => None,
            Upload::Checking | Upload::Uploading => Some(panel.child(muted("Working..."))),
            Upload::Confirm(account) => Some(
                panel
                    .child(
                        Self::text(format!("The key will be added to the GitHub account {account}."))
                            .id("git-identity-upload-account")
                            .debug_selector(|| "git-identity-upload-account".into()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.act("git-identity-upload-confirm", "Add key", false, cx, |this, cx| {
                                this.confirm_upload(cx)
                            }))
                            .child(self.act("git-identity-upload-cancel", "Cancel", false, cx, |this, cx| {
                                this.upload = Upload::Idle;
                                cx.notify();
                            })),
                    ),
            ),
            Upload::Done(account) => Some(panel.child(
                Self::text(format!("Key added to {account}."))
                    .id("git-identity-upload-done")
                    .debug_selector(|| "git-identity-upload-done".into()),
            )),
            Upload::Failed(message) => Some(panel.child(alert("git-identity-upload-failed", message.clone()))),
            Upload::MissingScope => Some(
                panel
                    .child(alert(
                        "git-identity-scope-missing",
                        "gh is signed in without the admin:public_key scope, so it cannot add keys.",
                    ))
                    .child(Self::text("Run this in a terminal, then try again:"))
                    .child(
                        div()
                            .id("git-identity-scope-command")
                            .debug_selector(|| "git-identity-scope-command".into())
                            .rounded_md()
                            .border_1()
                            .border_color(content(0.1))
                            .px_2()
                            .py_1()
                            .text_size(px(12.))
                            .child(core::REFRESH_SCOPE_COMMAND),
                    )
                    .child(Self::text(
                        "Or add the key by hand: copy it, then paste it on GitHub.",
                    ))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.act("git-identity-copy-command", "Copy command", false, cx, |this, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    core::REFRESH_SCOPE_COMMAND.into(),
                                ));
                                this.notice = Some("Command copied.".into());
                                cx.notify();
                            }))
                            .child(self.act("git-identity-fallback-copy", "Copy public key", false, cx, |this, cx| {
                                this.copy_public_key(cx)
                            }))
                            .child(self.act("git-identity-fallback-open", "Open GitHub", false, cx, |_, cx| {
                                cx.open_url(core::NEW_KEY_URL)
                            })),
                    ),
            ),
        }
    }

    fn status_text(&self, identity: &Identity) -> Vec<(String, bool)> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        let tested = self
            .ssh
            .as_ref()
            .filter(|(id, _)| *id == identity.id)
            .map(|(_, result)| result);
        match tested {
            Some(Ok(test)) if test.ok => lines.push((
                format!(
                    "ssh -T {} -> {}",
                    identity.host,
                    test.user.clone().unwrap_or_default()
                ),
                true,
            )),
            Some(Ok(test)) => lines.push((format!("ssh -T failed: {}", test.message), false)),
            Some(Err(message)) => lines.push((format!("ssh could not run: {message}"), false)),
            None => lines.push((
                format!(
                    "ssh not tested yet (the first test accepts the host key of {})",
                    identity.host
                ),
                false,
            )),
        }
        lines.push(self.effective_line(snapshot));
        if !snapshot.is_repo {
            lines.push((
                "This folder is not a git repository yet: the identity applies inside repositories."
                    .into(),
                false,
            ));
        }
        lines
    }

    fn effective_line(&self, snapshot: &Snapshot) -> (String, bool) {
        match &snapshot.effective {
            Ok(e) => match &e.email {
                Some(email) => (
                    format!(
                        "effective user.email: {email} ({})",
                        source_label(&e.source)
                    ),
                    e.source == EffectiveSource::Zptah,
                ),
                None => ("effective user.email: not set".into(), false),
            },
            Err(message) => (format!("could not read user.email: {message}"), false),
        }
    }

    fn remote_row(&self, cx: &mut Context<Self>) -> Option<Div> {
        let snapshot = self.snapshot.as_ref()?;
        let info = snapshot.remote.as_ref().ok()?.as_ref()?;
        match info.kind {
            RemoteKind::Https => {
                let mut body = div().flex().flex_col().gap(px(6.)).child(
                    Self::text("origin uses HTTPS: the SSH key is not used.")
                        .id("git-identity-remote-https")
                        .debug_selector(|| "git-identity-remote-https".into())
                        .text_color(rgb(AMBER)),
                );
                body = body.child(muted(info.url.clone()));
                if let Some(ssh) = &info.ssh_url {
                    if self.confirm_switch {
                        body = body.child(
                            div()
                                .id("git-identity-switch-confirm")
                                .debug_selector(|| "git-identity-switch-confirm".into())
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(Self::text(format!(
                                    "Change origin from {} to {ssh}?",
                                    info.url
                                )))
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .child(self.act(
                                            "git-identity-switch-yes",
                                            "Switch origin",
                                            false,
                                            cx,
                                            |this, cx| this.switch_origin(cx),
                                        ))
                                        .child(self.act(
                                            "git-identity-switch-no",
                                            "Cancel",
                                            false,
                                            cx,
                                            |this, cx| {
                                                this.confirm_switch = false;
                                                cx.notify();
                                            },
                                        )),
                                ),
                        );
                    } else {
                        body = body.child(div().flex().child(self.act(
                            "git-identity-switch",
                            "Switch origin to SSH",
                            false,
                            cx,
                            |this, cx| {
                                this.confirm_switch = true;
                                cx.notify();
                            },
                        )));
                    }
                }
                Some(Self::row("Remote", body))
            }
            RemoteKind::Ssh => Some(Self::row(
                "Remote",
                Self::text(format!("origin uses SSH ({})", info.url)),
            )),
            RemoteKind::Other => None,
        }
    }

    fn identity_rows(&self, identity: &Identity, cx: &mut Context<Self>) -> Div {
        let linked = self.is_linked();
        let dirty = self.dirty(cx);
        let key = tilde(&identity.key_path, self.home());
        let mut rows = div()
            .flex()
            .flex_col()
            .child(Self::row(
                "Name",
                field_box("git-identity-name", &self.name),
            ))
            .child(Self::row(
                "Email",
                field_box("git-identity-email", &self.email),
            ));
        if dirty {
            rows = rows.child(Self::row(
                "",
                div().flex().child(self.act(
                    "git-identity-save",
                    "Save changes",
                    false,
                    cx,
                    |this, cx| this.save_edits(cx),
                )),
            ));
        }
        rows = rows.child(Self::row(
            "SSH key",
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("git-identity-key-path")
                                .debug_selector(|| "git-identity-key-path".into())
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.5))
                                .child(key),
                        )
                        .child(self.act(
                            "git-identity-copy-key",
                            "Copy public key",
                            false,
                            cx,
                            |this, cx| this.copy_public_key(cx),
                        ))
                        .when(identity.host == core::DEFAULT_HOST, |d| {
                            d.child(self.act(
                                "git-identity-add-github",
                                "Add to GitHub",
                                false,
                                cx,
                                |this, cx| this.add_to_github(cx),
                            ))
                        }),
                )
                .when(identity.host != core::DEFAULT_HOST, |d| {
                    d.child(
                        muted(format!(
                            "Add the public key to {} by hand: copy it and paste it there.",
                            identity.host
                        ))
                        .id("git-identity-manual-host")
                        .debug_selector(|| "git-identity-manual-host".into()),
                    )
                })
                .children(self.upload_panel(cx)),
        ));
        if linked {
            let lines = self.status_text(identity);
            let mut status = div().flex_1().min_w_0().flex().flex_col().gap(px(2.));
            for (ix, (line, good)) in lines.into_iter().enumerate() {
                status = status.child(
                    div()
                        .id(ElementId::NamedInteger(
                            "git-identity-status".into(),
                            ix as u64,
                        ))
                        .text_size(px(12.5))
                        .line_height(px(20.))
                        .text_color(if good {
                            rgb(GREEN).into()
                        } else {
                            content(0.8)
                        })
                        .child(line),
                );
            }
            rows = rows.child(Self::row(
                "Status",
                div()
                    .id("git-identity-status")
                    .debug_selector(|| "git-identity-status".into())
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(status)
                    .child(self.act(
                        "git-identity-test",
                        "Test connection",
                        false,
                        cx,
                        |this, cx| this.test_connection(cx),
                    )),
            ));
            rows = rows.children(self.remote_row(cx));
        } else if let Some(snapshot) = &self.snapshot {
            let (line, _) = self.effective_line(snapshot);
            rows = rows.child(Self::row(
                "Status",
                Self::text(format!("Not linked to this project. {line}")),
            ));
        }
        let mut footer = div().flex().gap_2().pt_2();
        footer = if linked {
            footer.child(self.act(
                "git-identity-unlink",
                "Unlink from this project",
                false,
                cx,
                |this, cx| this.unlink(cx),
            ))
        } else {
            let id = identity.id.clone();
            footer.child(self.act(
                "git-identity-link",
                "Link to this project",
                false,
                cx,
                move |this, cx| this.link(id.clone(), cx),
            ))
        };
        footer = footer.child(self.act(
            "git-identity-delete",
            "Delete identity...",
            false,
            cx,
            |this, cx| {
                this.deletable = match (
                    this.env.paths.as_ref(),
                    this.shown_identity(),
                    this.snapshot.as_ref(),
                ) {
                    (Some(paths), Some(identity), Some(snapshot)) => {
                        core::deletable_key_files(paths, identity, &snapshot.identities)
                    }
                    _ => Vec::new(),
                };
                this.confirm_delete = Some(false);
                this.error = None;
                cx.notify();
            },
        ));
        rows = rows.child(footer);
        if let Some(files) = self.confirm_delete {
            rows = rows.child(self.delete_panel(files, cx));
        }
        rows
    }

    fn delete_panel(&self, files: bool, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
        let deletable = Some(self.deletable.clone());
        div()
            .id("git-identity-delete-confirm")
            .debug_selector(|| "git-identity-delete-confirm".into())
            .flex()
            .flex_col()
            .gap(px(8.))
            .mt_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(content(0.1))
            .child(Self::text(
                "Delete this identity? It is refused while a project is linked to it.",
            ))
            .child(match deletable {
                Some(list) if !list.is_empty() => {
                    let listed = list
                        .iter()
                        .map(|f| tilde(&f.to_string_lossy(), self.home()))
                        .collect::<Vec<_>>();
                    div()
                        .id("git-identity-delete-files-row")
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .items_start()
                                .gap_2()
                                .cursor_pointer()
                                .on_mouse_down(
                                    gpui::MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.confirm_delete = Some(!files);
                                        cx.notify();
                                    }),
                                )
                                .child(checkbox(
                                    "git-identity-delete-files",
                                    "Also delete the key files",
                                    files,
                                    false,
                                ))
                                .child(Self::text("Also delete the key files zptah generated:")),
                        )
                        .children(listed.into_iter().enumerate().map(|(ix, file)| {
                            muted(file)
                                .id(ElementId::NamedInteger(
                                    "git-identity-delete-file".into(),
                                    ix as u64,
                                ))
                                .debug_selector(move || format!("git-identity-delete-file-{ix}"))
                        }))
                }
                _ => div()
                    .id("git-identity-keys-kept")
                    .debug_selector(|| "git-identity-keys-kept".into())
                    .child(muted(
                        "The SSH key files are kept: zptah did not generate this key, \
                         or another identity uses it.",
                    )),
            })
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(self.act(
                        "git-identity-delete-yes",
                        "Delete",
                        false,
                        cx,
                        move |this, cx| this.delete(files, cx),
                    ))
                    .child(
                        self.act("git-identity-delete-no", "Cancel", false, cx, |this, cx| {
                            this.confirm_delete = None;
                            cx.notify();
                        }),
                    ),
            )
    }
}

impl Focusable for GitIdentitySettings {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for GitIdentitySettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut page = div()
            .id("project-settings-git-identity")
            .debug_selector(|| "project-settings-git-identity".into())
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_8()
            .pt_6()
            .pb_8()
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("Git identity"),
            );
        if self.remote {
            return page.child(
                div()
                    .id("git-identity-remote-project")
                    .debug_selector(|| "git-identity-remote-project".into())
                    .pt_4()
                    .text_size(px(12.5))
                    .text_color(content(0.6))
                    .child(REMOTE_NOTE),
            );
        }
        page = page.child(
            div()
                .pt_1()
                .pb_2()
                .text_size(px(12.))
                .text_color(content(0.4))
                .child(
                    "The name, email and SSH key git uses in this project's folder, nested \
                     repositories and linked worktrees.",
                ),
        );
        if self.env.paths.is_none() {
            return page.child(alert(
                "git-identity-no-home",
                "The home folder was not found.",
            ));
        }
        if let Some(busy) = self.busy {
            page = page.child(
                div()
                    .id("git-identity-busy")
                    .debug_selector(|| "git-identity-busy".into())
                    .text_size(px(12.))
                    .text_color(content(0.5))
                    .child(busy),
            );
        }
        if let Some(message) = &self.error {
            page = page.child(alert("git-identity-error", message.clone()));
        }
        if let Some(message) = &self.notice {
            page = page.child(
                div()
                    .id("git-identity-notice")
                    .debug_selector(|| "git-identity-notice".into())
                    .text_size(px(12.))
                    .text_color(content(0.6))
                    .child(message.clone()),
            );
        }
        if self.snapshot.is_none() {
            return page.child(muted("Loading..."));
        }
        let current = match self.shown_identity() {
            Some(identity) => format!("{} ({})", identity.label, identity.email),
            None if self
                .snapshot
                .as_ref()
                .is_some_and(|s| s.identities.is_empty()) =>
            {
                "No identities yet".to_owned()
            }
            None => "None".to_owned(),
        };
        let select = self.select_trigger(current, cx);
        page = page.child(Self::row(
            "Identity",
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().flex_1().min_w_0().child(select))
                .child(self.act(
                    "git-identity-new-button",
                    "+ New identity",
                    false,
                    cx,
                    |this, cx| this.open_new_form(cx),
                )),
        ));
        if let Some(form) = &self.new {
            page = page.child(self.new_form(form, cx));
        } else if let Some(identity) = self.shown_identity().cloned() {
            page = page.child(self.identity_rows(&identity, cx));
        }
        page.children(self.select_popover(cx))
    }
}

/// Everything one reload reads. Blocking: call off the UI thread.
fn load(env: &Env, project: &str) -> Result<Snapshot, String> {
    let paths = env.paths.as_ref().ok_or("Home folder not found")?;
    let (identities, linked) = {
        let store = locked(&env.store)?;
        (
            core::list_identities(&store)?,
            core::linked_identity(&store, project)?,
        )
    };
    let dir = PathBuf::from(project);
    let effective = core::effective_identity(&*env.runner, paths, &dir);
    let remote = core::inspect_remote(&*env.runner, paths, &dir);
    let is_repo = dir.join(".git").exists();
    Ok(Snapshot {
        identities,
        linked: linked.map(|i| i.id),
        effective,
        is_repo,
        remote,
        keys: core::list_existing_keys(paths),
    })
}
