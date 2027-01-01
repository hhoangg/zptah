//! Who may call what: the method permission table as data (architecture.md
//! 7.1), the device context every request carries, and the enforcement of
//! permission, desktop toggles and project/Mono selection. A paired QUIC phone
//! (control, no selection) keeps today's answers, except for the deliberate
//! tightenings: full-access is refused for phones too (H-03), and approvals
//! stay off until the U-13 review gate passes (H-08).
use super::cloud_policy;
use super::host::Device;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::RwLock;

/// The kind of device behind a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Phone,
    Web,
    /// A desktop of the same account acting as a device (the primary of the desktop peers
    /// feature). It may call only [`PEER_METHODS`] and never a `chief.*` method.
    Peer,
}

/// What a device may do: `Read` devices get `read_only` for control methods.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    Read,
    Control,
}

/// The identity, permission and selection of the device behind a request.
/// `None` for `projects` or `monos` means all of them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceContext {
    pub id: String,
    pub kind: DeviceKind,
    pub permission: Permission,
    pub projects: Option<Vec<String>>,
    pub monos: Option<Vec<String>>,
}

impl DeviceContext {
    /// The context of a peer desktop. A peer must have explicit selections: `None`, which means
    /// "all" for a phone or a browser, is refused here.
    pub fn peer(
        id: &str,
        permission: Permission,
        projects: Option<Vec<String>>,
        monos: Option<Vec<String>>,
    ) -> Option<Self> {
        Some(Self {
            id: id.to_owned(),
            kind: DeviceKind::Peer,
            permission,
            projects: Some(projects?),
            monos: Some(monos?),
        })
    }

    /// A paired QUIC phone, as the host treats it today: it may control, and
    /// sees every project and Mono.
    pub fn phone(device: &Device) -> Self {
        Self {
            id: device.id.clone(),
            kind: DeviceKind::Phone,
            permission: Permission::Control,
            projects: None,
            monos: None,
        }
    }
}

/// Desktop toggles that gate parts of the policy. All default to off, except
/// `show_push_content`, which only picks what a web notification says, and
/// `remote_git_push` (issue #316: only payments always ask, so a remote push is
/// allowed unless the user turns it off). A saved file without a key reads as
/// its default; an explicitly saved `false` stays off.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PolicyFlags {
    /// "Remote push in Git". Default on.
    pub remote_git_push: bool,
    /// "Remote cloud start".
    pub remote_cloud_start: bool,
    /// "Answer approvals from remote devices" (H-08). Effective together with
    /// [`REMOTE_APPROVALS_ENABLED`].
    pub remote_approvals: bool,
    /// "Show message content in notifications": web pushes carry the session
    /// or Mono name and a short preview. Off sends the generic text. Default on.
    pub show_push_content: bool,
    // "Allow browser setup from the web" (`remoteBrowserSetup`) was retired: a web device with
    // Control raises a Mono's browser and its Full access with a passkey ticket alone (security.md
    // "Mono browser setup"). An earlier file that still has the key reads fine (unknown keys are
    // ignored) and the next save leaves it out.
}

/// The toggles of a fresh install, and of every key a saved file leaves out.
const DEFAULT_FLAGS: PolicyFlags = PolicyFlags {
    remote_git_push: true,
    remote_cloud_start: false,
    remote_approvals: false,
    show_push_content: true,
};

impl Default for PolicyFlags {
    fn default() -> Self {
        DEFAULT_FLAGS
    }
}

/// The file name of the saved policy settings, next to the mobile config.
pub const SETTINGS_FILE: &str = "mobile-policy.json";

/// Whether remote devices may answer tool approvals. The U-13 review gate
/// passed on 2026-11-18 (H-08), so this is on. The desktop's own toggle
/// (`PolicyFlags::remote_approvals`, default off) must be on as well: see
/// [`approvals_effective`].
pub const REMOTE_APPROVALS_ENABLED: bool = true;

/// Whether remote approvals are on: the U-13 `gate` AND the desktop toggle.
pub fn approvals_effective(flags: &PolicyFlags, gate: bool) -> bool {
    gate && flags.remote_approvals
}

/// [`approvals_effective`] for the process-wide toggles and the real gate.
pub fn approvals_enabled() -> bool {
    approvals_effective(&flags(), REMOTE_APPROVALS_ENABLED)
}

/// The desktop's policy settings: the toggles and, per project path, the
/// extra deny patterns.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PolicySettings {
    #[serde(flatten)]
    pub flags: PolicyFlags,
    /// Extra deny patterns by project path.
    pub deny_patterns: BTreeMap<String, Vec<String>>,
    /// The ids of the web devices (rows of this desktop's own list) the user
    /// allowed to open a shell here. Empty by default, written only by the
    /// desktop's own settings page: nothing the web server sends reaches it.
    /// Left out of the file while empty, so an earlier file is unchanged.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub terminal_devices: BTreeSet<String>,
}

static SETTINGS: RwLock<PolicySettings> = RwLock::new(PolicySettings {
    flags: DEFAULT_FLAGS,
    deny_patterns: BTreeMap::new(),
    terminal_devices: BTreeSet::new(),
});

/// The saved settings at `path`. A missing, unreadable or invalid file gives
/// the defaults.
pub fn load_settings(path: &Path) -> PolicySettings {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Saves `settings` to `path`: written to a temporary file, then renamed.
pub fn save_settings(path: &Path, settings: &PolicySettings) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(settings).map_err(|e| e.to_string())?;
    // A name of its own per call, so two saves never share a temporary file.
    static SAVES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut temp = path.as_os_str().to_owned();
    temp.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        SAVES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let temp = std::path::PathBuf::from(temp);
    std::fs::write(&temp, bytes).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, path).map_err(|e| {
        let _ = std::fs::remove_file(&temp);
        e.to_string()
    })
}

/// Writes the process-wide settings to `path`. One save runs at a time and
/// each writes the settings as they are when it runs, so the last save always
/// holds the latest state.
pub fn persist_settings(path: &Path) -> Result<(), String> {
    static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one_at_a_time = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    save_settings(path, &settings()).or_else(|_| save_settings(path, &settings()))
}

/// Makes `settings` the process-wide policy settings.
pub fn install_settings(settings: PolicySettings) {
    *SETTINGS.write().unwrap_or_else(|e| e.into_inner()) = settings;
}

/// The process-wide policy settings.
pub fn settings() -> PolicySettings {
    SETTINGS.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The process-wide toggles.
pub fn flags() -> PolicyFlags {
    settings().flags
}

/// Tests that move the process-wide settings or toggles hold this, so they run one at a time.
#[cfg(test)]
pub(crate) static TEST_SETTINGS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Replaces the process-wide toggles, keeping the deny patterns.
pub fn set_flags(flags: PolicyFlags) {
    SETTINGS.write().unwrap_or_else(|e| e.into_inner()).flags = flags;
}

/// Whether the user allowed the web device `device_id` to open a shell on
/// this desktop ("Allow web terminal", default off, per device).
pub fn terminal_allowed(device_id: &str) -> bool {
    SETTINGS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .terminal_devices
        .contains(device_id)
}

/// Sets the "Allow web terminal" toggle of one device in the process-wide
/// settings. The caller saves the file. Only the desktop's own settings code
/// calls this: there is no wire path to it.
pub fn set_terminal_allowed(device_id: &str, on: bool) {
    let mut settings = SETTINGS.write().unwrap_or_else(|e| e.into_inner());
    if on {
        settings.terminal_devices.insert(device_id.to_owned());
    } else {
        settings.terminal_devices.remove(device_id);
    }
}

/// Declares `Code` with its wire names and the list of all variants in one
/// place, so a new variant cannot be left out of either.
macro_rules! codes {
    ($($variant:ident => $name:literal),* $(,)?) => {
        /// Stable error keys for the web client (architecture.md 5.5). The error
        /// text the QUIC transport sends is unchanged.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Code {
            $($variant),*
        }

        impl Code {
            /// Every code.
            pub const ALL: &'static [Code] = &[$(Code::$variant),*];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(Code::$variant => $name),*
                }
            }
        }
    };
}

codes! {
    ReadOnly => "read_only",
    Forbidden => "forbidden",
    NotSelected => "not_selected",
    PathDenied => "path_denied",
    NotFound => "not_found",
    Revoked => "revoked",
    Disabled => "disabled",
    TooLarge => "too_large",
    Unsupported => "unsupported",
    UnsupportedTarget => "unsupported_target",
    Busy => "busy",
    Starting => "starting",
    AutoStopping => "auto_stopping",
    InstanceBusy => "instance_busy",
    NotPending => "not_pending",
    NeedsDesktop => "needs_desktop",
    WakeRequired => "wake_required",
    FreshRequired => "fresh_required",
    ReauthRequired => "reauth_required",
    ReauthFailed => "reauth_failed",
    RepositoryChanged => "repository_changed",
    CommitAlreadyMade => "commit_already_made",
    InProgress => "in_progress",
}

impl Code {
    /// The failure of this code: its canonical text and the code itself.
    pub fn failure(self) -> Failure {
        Denial::new(self).into()
    }

    /// The one fixed error text of this code. The QUIC transport sends it
    /// and the web channel carries the code itself in the failure.
    pub fn message(self) -> &'static str {
        match self {
            Code::ReadOnly => "This device can only read on this desktop",
            Code::Forbidden => "Not allowed from a remote device",
            Code::NotSelected => "Not in this device's project selection",
            Code::PathDenied => "Hidden: sensitive file",
            Code::NotFound => "File not found",
            Code::Revoked => "Device revoked",
            Code::Disabled => "Turned off on the desktop",
            Code::TooLarge => "Too large for a remote device",
            Code::Unsupported => "Unsupported mobile operation",
            Code::UnsupportedTarget => "Not available for this session",
            Code::Busy => "Desktop is busy; try again",
            Code::Starting => "The cloud instance is still starting",
            Code::AutoStopping => "The cloud instance is stopping on its own",
            Code::InstanceBusy => "The cloud instance is busy with another operation",
            Code::NotPending => "Approval is no longer pending",
            // Clients without the code compare how this one begins: keep the text.
            Code::InProgress => "Desktop is still working on this; try again",
            Code::NeedsDesktop => "Answer this request on the desktop",
            Code::WakeRequired => "Sending wakes the stopped cloud instance; confirm to continue",
            Code::FreshRequired => "Confirm with your passkey again",
            Code::ReauthRequired => "Ask for a new code on the desktop",
            Code::ReauthFailed => "That code is not right",
            // Clients without the code read how these two begin: keep the first words.
            Code::RepositoryChanged => "The repository changed: it is on another branch or commit now. Check the Git status and confirm again.",
            Code::CommitAlreadyMade => "The commit was already made, and the branch or the staged changes are different now. Check the Git status before you push it or commit again.",
        }
    }
}

/// The code a failure carries, if it carries a known one.
pub fn code_of_failure(failure: &Failure) -> Option<Code> {
    let wanted = failure.code.as_deref()?;
    Code::ALL
        .iter()
        .copied()
        .find(|code| code.as_str() == wanted)
}

/// The code whose canonical text is exactly `text`.
pub fn code_of_error(text: &str) -> Option<Code> {
    Code::ALL
        .iter()
        .copied()
        .find(|code| code.message() == text)
}

/// A refused call: the stable key and the text the transport reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Denial {
    pub code: Code,
    pub error: String,
}

/// The refusal that carries a code to the web device, with its text.
pub use monocode_mobile_link::Failure;

impl From<Denial> for Failure {
    fn from(denial: Denial) -> Self {
        Self::coded(denial.code.as_str(), denial.error)
    }
}

impl Denial {
    /// A denial carrying the canonical text of `code`.
    pub fn new(code: Code) -> Self {
        Self {
            code,
            error: code.message().into(),
        }
    }
}

/// The class of a method in the table. Mirrors `web/protocol/methods.json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Read,
    Control,
    /// A shell on the desktop: web devices only, Control, and the desktop's
    /// own per-device toggle. Never implied by `Control`.
    Terminal,
    /// The class depends on the parameters: see [`classify`].
    Param,
    /// Denied for web devices in v1 (or never exposed).
    Denied,
    /// Answered `unsupported` on the web transport.
    UnsupportedWeb,
}

impl Class {
    pub fn as_str(self) -> &'static str {
        match self {
            Class::Read => "read",
            Class::Control => "control",
            Class::Terminal => "terminal",
            Class::Param => "param",
            Class::Denied => "denied",
            Class::UnsupportedWeb => "unsupportedWeb",
        }
    }
}

/// Who answers a method.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    /// The app, through [`super::host::Event::Request`].
    App,
    /// The host itself, inside `MobileHost::handle` or `watch`.
    Host,
}

impl Transport {
    pub fn as_str(self) -> &'static str {
        match self {
            Transport::App => "app",
            Transport::Host => "host",
        }
    }
}

/// One row of the permission table.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub name: &'static str,
    pub class: Class,
    pub transport: Transport,
}

const fn app(name: &'static str, class: Class) -> Entry {
    Entry {
        name,
        class,
        transport: Transport::App,
    }
}
const fn host(name: &'static str, class: Class) -> Entry {
    Entry {
        name,
        class,
        transport: Transport::Host,
    }
}

/// Every method a remote device may name, with its class (architecture.md
/// 7.1). A new method must be added here: the classification test fails
/// otherwise.
pub const METHODS: &[Entry] = &[
    app("conversation.read", Class::Read),
    app("conversation.older", Class::Read),
    // A scaled-down picture of an attachment of a user message (`mobile::attachment`), under the
    // access of `conversation.read`. The device never names a path.
    app("conversation.attachment", Class::Read),
    app("models.list", Class::Read),
    app("commands.list", Class::Read),
    app("commands.run", Class::Control),
    app("accounts.usage", Class::Param),
    // CPU, memory, load and the heavy processes of this desktop's sessions (executable names only, never arguments), cut to
    // the sessions of the device's selection. Read only: nothing can be stopped from a device.
    app("host.health", Class::Read),
    // Control. `runtimeMode: full-access` is refused for every remote device, except on a Mono's
    // own chat (`conversationId: mono:<id>`) from a web device: see `Access::MonoFullAccess`.
    app("session.configure", Class::Control),
    app("project.changes", Class::Read),
    app("project.worktrees", Class::Read),
    app("project.files", Class::Read),
    app("project.file", Class::Read),
    app("project.search", Class::Read),
    app("project.fileHighlight", Class::UnsupportedWeb),
    app("chat.mentionedFile", Class::Read),
    app("file.prepare", Class::Read),
    app("project.git", Class::Read),
    app("project.gitAction", Class::Param),
    app("session.start", Class::Param),
    app("conversation.send", Class::Control),
    // Changes to a message waiting in a conversation's queue (`mobile::queue`), under the
    // access of `conversation.send`.
    app("conversation.waitingEdit", Class::Control),
    app("conversation.waitingRemove", Class::Control),
    app("conversation.waitingSend", Class::Control),
    app("session.answerApproval", Class::Control),
    app("session.resumeUsage", Class::Control),
    app("session.resumeUsageAtReset", Class::Control),
    app("session.answerQuestion", Class::Control),
    app("session.keepQuestionOpen", Class::Control),
    app("session.cancel", Class::Control),
    app("session.rename", Class::Control),
    app("session.delete", Class::Control),
    app("session.archive", Class::Control),
    // A new session that starts from this one's brief (the desktop's "New session with summary"), on the same
    // provider and model. It creates a session and changes nothing in the source, so it is Control like a start.
    app("sessions.handoff", Class::Control),
    app("folder.create", Class::Control),
    app("folder.rename", Class::Control),
    app("folder.move", Class::Control),
    app("folder.delete", Class::Control),
    // A visual's control event (tap a tab, move a slider) sent by a paired web device. It is Read, so a Viewer device
    // may use it: the event runs in that device's own sandboxed copy of the visual (no filesystem, network or shell,
    // each call stops after 60 ms; each runtime holds at most 16 MiB and the desktop keeps at most 16 of them, so 256 MiB
    // at worst), changes nothing on the desktop and nothing another device sees, and the desktop limits how often and
    // how much foreground time one device and all devices together may use. Only a device that already passed the
    // relay's pairing reaches it.
    app("visual.dispatch", Class::Read),
    app("mono.document", Class::Read),
    app("mono.profile", Class::Read),
    app("mono.update", Class::Control),
    app("mono.reset", Class::Control),
    // Takes the Mono off the roster for good, exactly as the desktop's own Delete does. A web device
    // with Control and a fresh passkey ticket bound to this Mono and this action: see
    // `Access::WebPasskey` (and host.rs, which checks the ticket).
    app("mono.delete", Class::Control),
    app("mono.create", Class::Control),
    app("mono.file", Class::Read),
    // A Mono's task board (`mono::board`): reading is a read; marking done, reopening,
    // reprioritizing, deleting an item or leaving the Mono a note is Control, as the user.
    app("mono.board", Class::Read),
    app("mono.boardUpdate", Class::Control),
    app("mono.actionLog", Class::Read),
    // A Mono action (`mono::quick_actions`) sends its prompt to the Mono's chat as the user,
    // like a message: Control.
    app("mono.runAction", Class::Control),
    app("mono.emoji", Class::Read),
    app("mono.saveFile", Class::Denied),
    // A Mono's open browser approval cards (`mono::browser::trust::remote`). Listing is a read;
    // answering is Control AND the desktop's remote approvals toggle, like `session.answerApproval`.
    // A card about money is never answered from a device (the app refuses it).
    app("mono.browserApprovals", Class::Read),
    app("mono.answerBrowserApproval", Class::Control),
    // A Mono's browser settings from a web device (`mono::browser::web_setup`). Both are Control:
    // reading lists the desktop's Ardia profiles (ids and names only). An update that lowers is
    // allowed with Control alone; one that raises (a web device only) also needs a fresh passkey
    // ticket the host checks before the app sees the call. No desktop opt-in is needed.
    app("mono.browserSettings", Class::Control),
    app("mono.browserUpdate", Class::Control),
    // The zptah Vault (`mono::vault`), one store of secrets for the whole app. Every call is
    // Control: listing answers metadata only (names, sites, usernames, notes), never a value, but
    // which accounts exist is still the user's. Adding, editing and removing are Control too. Revealing a value is Control AND, from a web device only, a fresh
    // passkey ticket the host checks before the app sees the call (`TICKET_VERIFIED`); a phone
    // never reveals.
    app("vault.list", Class::Control),
    app("vault.add", Class::Control),
    app("vault.update", Class::Control),
    app("vault.remove", Class::Control),
    app("vault.reveal", Class::Control),
    // The Chief (a Mono that commands sessions). Reading its profile and proposals is a read. Edit and cancel are
    // Control. Send is Control AND the desktop's own "Allow Send from the web" setting of the Chief
    // (`chief_send_allowed`): the app checks that setting, so it can never be widened by the device.
    app("chief.profile", Class::Read),
    app("chief.proposals", Class::Read),
    app("chief.machines", Class::Read),
    app("chief.proposal.send", Class::Control),
    app("chief.proposal.edit", Class::Control),
    app("chief.proposal.cancel", Class::Control),
    // Settings from the web: Control, and the app accepts only name, look, model, effort and the delivery
    // notice (`Chief::apply_remote_update`): never enabled, harness, account, Send from the web or the soul.
    app("chief.update", Class::Control),
    app("cloud.instances", Class::Read),
    app("cloud.startOptions", Class::Read),
    app("cloud.stop", Class::Control),
    app("cloud.resume", Class::Control),
    app("cloud.retryStart", Class::Control),
    app("cloud.keepRunning", Class::Control),
    app("cloud.moveToCloud", Class::Control),
    app("cloud.moveToLocal", Class::Control),
    app("cloud.cancelMove", Class::Control),
    app("desktop.updateStatus", Class::Read),
    app("desktop.update", Class::Control),
    app("cloudSettings.get", Class::Read),
    app("cloudSettings.update", Class::Control),
    app("cloudSettings.removePlan", Class::Control),
    app("cloudSettings.removeAccount", Class::Control),
    app("workflows.list", Class::Read),
    app("workflows.runs", Class::Read),
    host("device.enroll", Class::Denied),
    host("device.leave", Class::Read),
    host("workspace.list", Class::Read),
    host("sessions.list", Class::Read),
    host("device.push", Class::UnsupportedWeb),
    host("device.selection", Class::Param),
    // Any confirmed web device may answer a pending device; the host method itself enforces the
    // ticket, that the target is not the caller and that it is waiting. Audited on success
    // (`audit::param_dependent`) although it is a "read".
    host("device.confirm", Class::Read),
    host("device.deny", Class::Read),
    host("conversation.watch", Class::Read),
    host("terminal.open", Class::Terminal),
    host("terminal.read", Class::Terminal),
    host("terminal.write", Class::Terminal),
    host("terminal.resize", Class::Terminal),
    host("terminal.close", Class::Terminal),
];

/// A desktop toggle a method waits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    RemoteCloudStart,
    RemoteGitPush,
}

/// What a call needs, once its parameters are known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Control,
    /// Control, and every listed toggle must be on (web devices).
    ControlWith(Vec<Toggle>),
    /// A shell: a web device with Control and the desktop's per-device toggle.
    Terminal,
    /// Denied for web devices in v1.
    DeniedForWeb,
    /// Denied for web devices unless the toggle is on.
    DeniedForWebUnless(Toggle),
    /// Denied for every remote device, phones included.
    DeniedForRemote,
    /// Full access on a Mono's own chat (`session.configure` with `runtimeMode: full-access` and
    /// `conversationId: mono:<id>`): a web device with Control, the warning confirmed
    /// (`confirmFullAccess`) and a passkey ticket the host verifies before the app sees the call.
    /// Phones never get it: they have no passkey.
    MonoFullAccess,
    /// A web device with Control, and a passkey ticket the host verifies for every such call before
    /// the app sees it (`mono.delete`). Phones never get it: they have no passkey.
    WebPasskey,
    /// Answered `unsupported` on the web transport.
    UnsupportedWeb,
}

/// The table row of `method`, if it has one.
pub fn entry(method: &str) -> Option<&'static Entry> {
    METHODS.iter().find(|entry| entry.name == method)
}

fn full_access(params: &Value) -> bool {
    params["runtimeMode"] == "full-access"
}

/// Whether the call names a Mono's own chat (`mono:<id>`, a non-empty id).
fn names_a_mono(params: &Value) -> bool {
    params["conversationId"]
        .as_str()
        .and_then(|id| id.strip_prefix("mono:"))
        .is_some_and(|id| !id.is_empty())
}

/// The host sets this on a call once the web server accepted (and consumed) its passkey ticket;
/// a device's own copy is dropped before anything reads the call. The same key as a browser
/// raise's ([`crate::mono::browser::web_setup::TICKET_VERIFIED`]).
pub const TICKET_VERIFIED: &str = crate::mono::browser::web_setup::TICKET_VERIFIED;

/// The gates of Full access on a Mono's chat from a remote device. A call that still carries its
/// `ticket` passes here only so the host can check the ticket with no lock held: the host routes
/// every such call to that check and only then sets [`TICKET_VERIFIED`] (and the app refuses Full
/// access without it).
fn mono_full_access_allowed(device: &DeviceContext, params: &Value) -> Result<(), Denial> {
    if device.kind != DeviceKind::Web {
        return Err(Denial::new(Code::Forbidden));
    }
    require_control(device)?;
    if params["confirmFullAccess"] != true {
        return Err(Denial::new(Code::Forbidden));
    }
    let verified = params[TICKET_VERIFIED] == true;
    let ticket = params["ticket"].as_str().is_some_and(|t| !t.is_empty());
    if !verified && !ticket {
        return Err(Denial::new(Code::FreshRequired));
    }
    Ok(())
}

/// What `method` called with `params` needs, or `None` for an unknown method.
/// Parameter-dependent rules follow architecture.md 7.1.
pub fn classify(method: &str, params: &Value) -> Option<Access> {
    let entry = entry(method)?;
    // `mono.file` saves when it carries `text` (or a save hash), so such a call
    // is exactly `mono.saveFile`, whatever the table class says for a read.
    if method == "mono.file" && (!params["text"].is_null() || !params["expectedHash"].is_null()) {
        return Some(Access::DeniedForWeb);
    }
    Some(match entry.class {
        Class::Read => Access::Read,
        Class::Denied => Access::DeniedForWeb,
        Class::Terminal => Access::Terminal,
        Class::UnsupportedWeb => Access::UnsupportedWeb,
        Class::Control => match method {
            "session.configure" if full_access(params) && names_a_mono(params) => {
                Access::MonoFullAccess
            }
            "session.configure" if full_access(params) => Access::DeniedForRemote,
            "mono.delete" => Access::WebPasskey,
            "cloud.moveToCloud" | "cloud.moveToLocal" | "cloud.cancelMove" => {
                Access::ControlWith(vec![Toggle::RemoteCloudStart, Toggle::RemoteGitPush])
            }
            _ => Access::Control,
        },
        Class::Param => match method {
            "accounts.usage" if params["refresh"] == true => Access::Control,
            "accounts.usage" => Access::Read,
            // The host's selection handler enforces who may narrow and who may
            // widen (it knows the device kind and the change), so the call
            // itself is a read for every parameter.
            "device.selection" => Access::Read,
            "session.start" if full_access(params) => Access::DeniedForRemote,
            "session.start" if !params["target"].is_null() => {
                Access::ControlWith(vec![Toggle::RemoteCloudStart])
            }
            "session.start" => Access::Control,
            "project.gitAction" => match params["action"].as_str() {
                Some("sync" | "pr") => Access::DeniedForWebUnless(Toggle::RemoteGitPush),
                Some("commit") if params["push"] == true || params["createPr"] == true => {
                    Access::DeniedForWebUnless(Toggle::RemoteGitPush)
                }
                Some("commit" | "stage" | "unstage" | "stageAll" | "unstageAll" | "generate") => {
                    Access::Control
                }
                // A missing or unknown action is refused, not assumed safe.
                _ => Access::DeniedForWeb,
            },
            _ => Access::Control,
        },
    })
}

fn toggle_on(toggle: Toggle, flags: &PolicyFlags) -> bool {
    match toggle {
        Toggle::RemoteCloudStart => flags.remote_cloud_start,
        Toggle::RemoteGitPush => flags.remote_git_push,
    }
}

/// The conversation id of the Chief's chat.
pub const CHIEF_CONVERSATION: &str = "chief";

/// Whether `method`/`params` reach the Chief (its methods or its chat).
fn names_the_chief(method: &str, params: &Value) -> bool {
    method.starts_with("chief.") || params["conversationId"] == CHIEF_CONVERSATION
}

/// Whether a device with `selection` may see the Chief at all. The Chief reads every session of
/// every project, so a device narrowed to some projects or Monos never gets it.
pub fn chief_visible(device: &DeviceContext) -> bool {
    device.kind != DeviceKind::Peer && device.projects.is_none() && device.monos.is_none()
}

/// The methods a peer desktop may call, with their class. Separate from [`METHODS`]: a peer
/// is refused every method of that table (and so every `chief.*`), and a phone or a browser
/// is refused every method of this one.
pub const PEER_METHODS: &[Entry] = &[
    app("peer.hello", Class::Read),
    app("peer.roster", Class::Read),
    app("peer.status", Class::Read),
    app("peer.command.send", Class::Control),
    app("peer.command.status", Class::Read),
    // Needs the row's `read_sessions` grant on top of the class (see `authorize_peer`).
    app("peer.readSession", Class::Read),
    // Phase 5: start new work through a Mono of this desktop. A separate permission from
    // `peer.command.send` (see `peer_start_allowed`).
    app("peer.start", Class::Control),
    // Phase 6: deliver a confirmed text straight to a session no Mono owns. The riskiest peer
    // permission, so its own switches (see `peer_direct_allowed`).
    app("peer.direct.send", Class::Control),
];

/// The capability name the executor advertises in its `state: confirmed` envelope for a peer row
/// that has the `read_sessions` grant (see [`peer_capabilities`]).
pub const PEER_CAP_READ_SESSIONS: &str = "readSessions";

/// The capabilities of a confirmed peer row, for the `capabilities` list of its `state`
/// envelope: `["readSessions"]` when the row has the grant, else empty. Peers are never offered
/// the browser capabilities.
pub fn peer_capabilities(device: &Device) -> Vec<String> {
    if device.kind == DeviceKind::Peer && device.read_sessions {
        vec![PEER_CAP_READ_SESSIONS.to_owned()]
    } else {
        Vec::new()
    }
}

/// The text of the denial for `peer.readSession` when the row has no `read_sessions` grant.
pub const READ_SESSIONS_OFF: &str = "Session reads are off for this desktop";

/// The rule of `peer.readSession` on the row: the executor's owner turned "Allow session reads"
/// on for this peer. The grant is never taken from the primary or the server.
pub fn peer_read_sessions_allowed(device: &Device) -> Result<(), Denial> {
    if device.kind != DeviceKind::Peer {
        return Err(Denial::new(Code::Forbidden));
    }
    if !device.read_sessions {
        return Err(Denial {
            code: Code::Disabled,
            error: READ_SESSIONS_OFF.to_owned(),
        });
    }
    Ok(())
}

/// The row of `method` in [`PEER_METHODS`].
pub fn peer_entry(method: &str) -> Option<&'static Entry> {
    PEER_METHODS.iter().find(|entry| entry.name == method)
}

/// The desktop's toggles for the desktop peers feature. Both default to off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PeerFlags {
    /// The master switch "Allow another desktop of mine to read status".
    pub enabled: bool,
    /// "Accept commands from peers": the executor's own opt-in for `peer.command.send`.
    pub accept_peer_commands: bool,
    /// "Accept session starts from peers": the executor's own opt-in for `peer.start`. Separate
    /// from `accept_peer_commands`: neither implies the other.
    pub accept_peer_starts: bool,
    /// "Accept direct sends from peers" (phase 6): the executor's own opt-in for
    /// `peer.direct.send`, a text delivered to a session no Mono owns. Separate from both
    /// `accept_peer_commands` and `accept_peer_starts`: none of the three implies another.
    pub accept_peer_direct: bool,
}

/// Whether a peer may be served at all: it must be a peer with explicit selections of projects
/// and Monos. The peer counterpart of [`chief_visible`].
pub fn peer_visible(device: &DeviceContext) -> bool {
    device.kind == DeviceKind::Peer && device.projects.is_some() && device.monos.is_some()
}

/// The rule of `peer.command.send`: the peer has `control`, the executor's own toggle
/// ("accept peer commands") is on, and the row's `acceptCommands` is on. A read-only peer is
/// refused whatever the toggles say.
pub fn peer_command_allowed(device: &Device, flags: &PeerFlags) -> Result<(), Denial> {
    if device.kind != DeviceKind::Peer {
        return Err(Denial::new(Code::Forbidden));
    }
    if device.permission != Permission::Control {
        return Err(Denial::new(Code::ReadOnly));
    }
    if !flags.accept_peer_commands || !device.accept_commands {
        return Err(Denial::new(Code::Disabled));
    }
    Ok(())
}

/// The rule of `peer.start`: the peer has `control`, the executor's own toggle ("accept session
/// starts from peers") is on, and the row's `acceptStarts` is on. Independent of
/// [`peer_command_allowed`]: a peer may command without starting and the other way round. A
/// read-only peer is refused whatever the toggles say.
pub fn peer_start_allowed(device: &Device, flags: &PeerFlags) -> Result<(), Denial> {
    if device.kind != DeviceKind::Peer {
        return Err(Denial::new(Code::Forbidden));
    }
    if device.permission != Permission::Control {
        return Err(Denial::new(Code::ReadOnly));
    }
    if !flags.accept_peer_starts || !device.accept_starts {
        return Err(Denial::new(Code::Disabled));
    }
    Ok(())
}

/// The rule of `peer.direct.send` (phase 6): the peer has `control`, the executor's own toggle
/// ("accept direct sends from peers") is on, and the row's `acceptDirect` is on. Independent of
/// [`peer_command_allowed`] and [`peer_start_allowed`]. A read-only peer is refused whatever the
/// toggles say. A direct send reaches a session without a Mono reading it first, so it has its own
/// permission and both switches default to off.
pub fn peer_direct_allowed(device: &Device, flags: &PeerFlags) -> Result<(), Denial> {
    if device.kind != DeviceKind::Peer {
        return Err(Denial::new(Code::Forbidden));
    }
    if device.permission != Permission::Control {
        return Err(Denial::new(Code::ReadOnly));
    }
    if !flags.accept_peer_direct || !device.accept_direct {
        return Err(Denial::new(Code::Disabled));
    }
    Ok(())
}

/// The rule for creating a Mono for a start: [`peer_start_allowed`] AND the row's
/// `acceptMonoCreate`. Creating needs starting; it is never granted on its own.
pub fn peer_mono_create_allowed(device: &Device, flags: &PeerFlags) -> Result<(), Denial> {
    peer_start_allowed(device, flags)?;
    if !device.accept_mono_create {
        return Err(Denial::new(Code::Disabled));
    }
    Ok(())
}

/// Checks a peer's call before it runs. Order: the device is a peer with selections, the method
/// is in [`PEER_METHODS`], the feature is on, the class (and for a command every toggle), then the
/// Mono and project the call names must be inside the selection.
pub fn authorize_peer(
    device: &Device,
    method: &str,
    params: &Value,
    flags: &PeerFlags,
) -> Result<(), Denial> {
    if device.kind != DeviceKind::Peer {
        return Err(Denial::new(Code::Forbidden));
    }
    let Some(context) = DeviceContext::peer(
        &device.id,
        device.permission,
        device.projects.clone(),
        device.monos.clone(),
    ) else {
        return Err(Denial::new(Code::NotSelected));
    };
    if !peer_visible(&context) {
        return Err(Denial::new(Code::NotSelected));
    }
    let Some(entry) = peer_entry(method) else {
        return Err(Denial::new(Code::Forbidden));
    };
    if !flags.enabled {
        return Err(Denial::new(Code::Disabled));
    }
    if entry.class == Class::Control {
        // Each control method has its own permission: a start is not a command.
        if method == "peer.start" {
            peer_start_allowed(device, flags)?;
        } else if method == "peer.direct.send" {
            peer_direct_allowed(device, flags)?;
        } else {
            peer_command_allowed(device, flags)?;
        }
    }
    if method == crate::mobile::peer_wire::READ_SESSION {
        peer_read_sessions_allowed(device)?;
    }
    for (key, list) in [
        ("monoId", &context.monos),
        ("project", &context.projects),
        ("projectId", &context.projects),
    ] {
        if let Some(id) = params[key].as_str() {
            if !listed(list, id) {
                return Err(Denial::new(Code::NotSelected));
            }
        }
    }
    Ok(())
}

/// The rule of `chief.proposal.send`, checked by the app with the Chief's own setting
/// (`allow_web_send`, off by default): a Control device AND the setting. A read-only device is
/// refused whatever the setting says.
pub fn chief_send_allowed(device: &DeviceContext, allow_web_send: bool) -> Result<(), Denial> {
    require_control(device)?;
    if !allow_web_send {
        return Err(Denial::new(Code::Disabled));
    }
    Ok(())
}

fn require_control(device: &DeviceContext) -> Result<(), Denial> {
    if device.permission == Permission::Read {
        return Err(Denial::new(Code::ReadOnly));
    }
    Ok(())
}

fn listed(selection: &Option<Vec<String>>, id: &str) -> bool {
    selection
        .as_ref()
        .is_none_or(|list| list.iter().any(|item| item == id))
}

/// Refuses ids the device did not select. `None` selections mean all.
fn check_selection(device: &DeviceContext, params: &Value) -> Result<(), Denial> {
    let outside = |ok: bool| {
        if ok {
            Ok(())
        } else {
            Err(Denial::new(Code::NotSelected))
        }
    };
    if let Some(project) = params["projectId"].as_str() {
        outside(listed(&device.projects, project))?;
    }
    if let Some(mono) = params["monoId"].as_str() {
        outside(listed(&device.monos, mono))?;
    }
    if let Some(mono) = params["conversationId"]
        .as_str()
        .and_then(|id| id.strip_prefix("mono:"))
    {
        outside(listed(&device.monos, mono))?;
    }
    Ok(())
}

/// Checks a call before it runs, against the process-wide toggles.
pub fn authorize(device: &DeviceContext, method: &str, params: &Value) -> Result<(), Denial> {
    authorize_full(
        device,
        method,
        params,
        &flags(),
        REMOTE_APPROVALS_ENABLED,
        terminal_allowed(&device.id),
    )
}

/// [`authorize`] with the toggles given. The device's terminal toggle counts
/// as off. Order: permission, forbidden, disabled and unsupported first, then
/// the selection.
pub fn authorize_with(
    device: &DeviceContext,
    method: &str,
    params: &Value,
    flags: &PolicyFlags,
    approvals_gate: bool,
) -> Result<(), Denial> {
    authorize_full(device, method, params, flags, approvals_gate, false)
}

/// [`authorize_with`] with the device's "Allow web terminal" toggle given.
pub fn authorize_full(
    device: &DeviceContext,
    method: &str,
    params: &Value,
    flags: &PolicyFlags,
    approvals_gate: bool,
    terminal_on: bool,
) -> Result<(), Denial> {
    // A peer desktop has its own table (`PEER_METHODS`, see `authorize_peer`): no method of the
    // phone and browser table is ever open to it, whatever the class says.
    if device.kind == DeviceKind::Peer {
        return Err(Denial::new(Code::Forbidden));
    }
    // Fail closed: a method with no class is unsupported, whoever answers it.
    let Some(access) = classify(method, params) else {
        return Err(Denial::new(Code::Unsupported));
    };
    let web = device.kind == DeviceKind::Web;
    match access {
        Access::Read => {}
        Access::Control => require_control(device)?,
        Access::Terminal => {
            // Only a browser opens a shell, and only with Control: a
            // read-only device never gets one, whatever the toggle says.
            if !web {
                return Err(Denial::new(Code::Forbidden));
            }
            require_control(device)?;
            if !terminal_on {
                return Err(Denial::new(Code::Disabled));
            }
        }
        Access::ControlWith(toggles) => {
            require_control(device)?;
            if toggles.iter().any(|toggle| !toggle_on(*toggle, flags)) {
                return Err(Denial::new(Code::Disabled));
            }
        }
        Access::DeniedForWeb => {
            if web {
                return Err(Denial::new(Code::Forbidden));
            }
            require_control(device)?;
        }
        Access::DeniedForWebUnless(toggle) => {
            if web && !toggle_on(toggle, flags) {
                return Err(Denial::new(Code::Forbidden));
            }
            require_control(device)?;
        }
        Access::DeniedForRemote => return Err(Denial::new(Code::Forbidden)),
        Access::MonoFullAccess => mono_full_access_allowed(device, params)?,
        Access::WebPasskey => {
            if !web {
                return Err(Denial::new(Code::Forbidden));
            }
            require_control(device)?;
        }
        Access::UnsupportedWeb => {
            if web {
                return Err(Denial::new(Code::Unsupported));
            }
        }
    }
    if matches!(
        method,
        "session.answerApproval" | "mono.answerBrowserApproval"
    ) && !approvals_effective(flags, approvals_gate)
    {
        return Err(Denial::new(Code::Disabled));
    }
    if names_the_chief(method, params) && !chief_visible(device) {
        return Err(Denial::new(Code::NotSelected));
    }
    check_selection(device, params)
}

/// Shapes a catalog reply (`workspace.list`, `sessions.list`) for `device`:
/// unselected projects and Monos, and what hangs off them, are removed. A
/// device with no selection gets the reply unchanged apart from the cloud
/// scope.
pub fn filter_reply(device: &DeviceContext, method: &str, reply: &mut Value) {
    if matches!(method, "workspace.list" | "sessions.list") {
        narrow_catalog(device, reply);
    }
    cloud_policy::scope_catalog(device, reply);
    if method == "workspace.list" {
        super::folders::scope(reply);
    }
}

fn narrow_catalog(device: &DeviceContext, reply: &mut Value) {
    if !chief_visible(device) {
        if let Some(map) = reply.as_object_mut() {
            map.remove("chief");
        }
    }
    let selected = |list: &Option<Vec<String>>, id: Option<&str>| match (list, id) {
        (None, _) => true,
        (Some(list), Some(id)) => list.iter().any(|v| v == id),
        (Some(_), None) => false,
    };
    if device.projects.is_some() {
        if let Some(list) = reply.get_mut("projects").and_then(Value::as_array_mut) {
            list.retain(|p| selected(&device.projects, p["id"].as_str()));
        }
    }
    if device.projects.is_some() {
        if let Some(list) = reply.get_mut("folders").and_then(Value::as_array_mut) {
            list.retain(|f| selected(&device.projects, f["projectId"].as_str()));
        }
    }
    // Mono sessions that belong to an unselected Mono.
    let mut hidden_sessions: Vec<String> = Vec::new();
    if let Some(list) = reply.get_mut("monos").and_then(Value::as_array_mut) {
        list.retain(|m| {
            let keep = selected(&device.monos, m["id"].as_str());
            if !keep {
                if let Some(session) = m["sessionId"].as_str() {
                    hidden_sessions.push(session.to_owned());
                }
            }
            keep
        });
        // A remaining Mono must not name projects the device did not select.
        if device.projects.is_some() {
            for mono in list {
                if let Some(ids) = mono.get_mut("projectIds").and_then(Value::as_array_mut) {
                    ids.retain(|id| selected(&device.projects, id.as_str()));
                }
            }
        }
    }
    if let Some(list) = reply.get_mut("sessions").and_then(Value::as_array_mut) {
        list.retain(|s| {
            let mono_ok = s["monoId"]
                .as_str()
                .is_none_or(|id| selected(&device.monos, Some(id)));
            let hidden = s["id"]
                .as_str()
                .is_some_and(|id| hidden_sessions.iter().any(|v| v == id));
            selected(&device.projects, s["projectId"].as_str()) && mono_ok && !hidden
        });
    }
    // Sessions a Mono started: both the project and that Mono must be selected. Of several
    // Monos the card names one the device selected, and never the others.
    if let Some(list) = reply.get_mut("monoSessions").and_then(Value::as_array_mut) {
        list.retain_mut(|s| {
            let owners = s.as_object_mut().and_then(|card| card.remove(MONO_IDS));
            if let Some(owner) = owners.as_ref().and_then(Value::as_array).and_then(|ids| {
                ids.iter()
                    .find(|id| selected(&device.monos, id.as_str()))
                    .cloned()
            }) {
                s["monoId"] = owner;
            }
            selected(&device.projects, s["projectId"].as_str())
                && selected(&device.monos, s["monoId"].as_str())
        });
    }
}

/// On a published `monoSessions` card, every Mono that lists the session when there are several.
/// [`filter_reply`] takes it off before a device gets the card.
pub const MONO_IDS: &str = "monoIds";

/// A validated selection a device narrowed itself to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selection {
    pub projects: Option<Vec<String>>,
    pub monos: Option<Vec<String>>,
}

/// The answer to `device.selection`: what the device is told, and the
/// narrower selection the host must persist, when there is one.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectionAnswer {
    pub reply: Value,
    pub narrowed: Option<Selection>,
}

/// A requested selection field: left alone, set to all, or set to a list.
pub(crate) enum Requested {
    Keep,
    All,
    List(Vec<String>),
}

pub(crate) fn requested(params: &Value, key: &str) -> Result<Requested, String> {
    const INVALID: &str = "Invalid mobile parameters";
    match params.get(key) {
        None => Ok(Requested::Keep),
        Some(Value::Null) => Ok(Requested::All),
        Some(Value::Array(items)) => {
            if items.len() > 1000 {
                return Err(INVALID.into());
            }
            let mut list: Vec<String> = Vec::new();
            for item in items {
                let id = item.as_str().filter(|id| id.len() <= 512).ok_or(INVALID)?;
                if !list.iter().any(|v| v == id) {
                    list.push(id.to_owned());
                }
            }
            Ok(Requested::List(list))
        }
        Some(_) => Err(INVALID.into()),
    }
}

/// The new value of one field, refusing a widening.
fn narrowed_field(
    current: &Option<Vec<String>>,
    request: Requested,
) -> Result<Option<Vec<String>>, Failure> {
    match request {
        Requested::Keep => Ok(current.clone()),
        Requested::All if current.is_none() => Ok(None),
        Requested::All => Err(Code::Forbidden.failure()),
        Requested::List(list) => match current {
            Some(have) if !list.iter().all(|id| have.contains(id)) => {
                Err(Code::Forbidden.failure())
            }
            _ => Ok(Some(list)),
        },
    }
}

/// Answers `device.selection`. Without `projects` or `monos` it reports the
/// current selection. With them, a phone may only narrow its selection;
/// widening is refused here as `forbidden`. A web device goes through the
/// host's own selection handler instead, where a control device may widen
/// with a server ticket.
pub fn device_selection(
    device: &DeviceContext,
    params: &Value,
) -> Result<SelectionAnswer, Failure> {
    let projects = requested(params, "projects")?;
    let monos = requested(params, "monos")?;
    let selection = Selection {
        projects: narrowed_field(&device.projects, projects)?,
        monos: narrowed_field(&device.monos, monos)?,
    };
    let reply = json!({"projects": selection.projects, "monos": selection.monos});
    let changed = selection.projects != device.projects || selection.monos != device.monos;
    Ok(SelectionAnswer {
        reply,
        narrowed: changed.then_some(selection),
    })
}

/// The capabilities the desktop advertises.
#[allow(dead_code)]
pub fn capabilities(flags: &PolicyFlags) -> Vec<String> {
    let mut list = capabilities_with(flags, REMOTE_APPROVALS_ENABLED);
    let hidden = HIDDEN_CAPABILITIES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    list.retain(|name| !hidden.contains(name));
    list
}

/// [`capabilities`] of one device: the desktop's list, plus `terminal` for a
/// web device that has Control and the desktop's "Allow web terminal" toggle.
pub fn device_capabilities(flags: &PolicyFlags, device: &Device) -> Vec<String> {
    let mut list = capabilities(flags);
    let hidden = |name: &str| {
        HIDDEN_CAPABILITIES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|hidden| hidden == name)
    };
    if device.kind == DeviceKind::Web {
        // Mono emoji pictures are display only: every web device gets them.
        if !hidden("monoEmoji") {
            list.push("monoEmoji".to_owned());
        }
        // A visual's controls run in a private sandbox copy per device: every web device gets them.
        if !hidden("visualControls") {
            list.push("visualControls".to_owned());
        }
        // Answering a pending device (`device.confirm`, `device.deny`): every web device, each
        // answer needs a ticket the server minted (a passkey for a confirm).
        if !hidden("deviceApproval") {
            list.push("deviceApproval".to_owned());
        }
        // Resetting a Mono is a Control action (and needs a fresh passkey ticket).
        if device.permission == Permission::Control && !hidden("monoReset") {
            list.push("monoReset".to_owned());
        }
        // Deleting a Mono: the same, with a ticket of its own.
        if device.permission == Permission::Control && !hidden("monoDelete") {
            list.push("monoDelete".to_owned());
        }
        // A Mono's browser settings: a Control device may read them and lower them (the remote
        // kill-switch) and raise them (each raise needs a fresh passkey ticket). Full access on a
        // Mono's chat is the same: a passkey ticket and the warning confirmed, no desktop opt-in.
        if device.permission == Permission::Control && !hidden("monoBrowser") {
            list.push("monoBrowser".to_owned());
            if !hidden("monoBrowserSetup") {
                list.push("monoBrowserSetup".to_owned());
            }
            // `mono.browserUpdate` takes the list of profiles a Mono may use.
            if !hidden("monoBrowserProfiles") {
                list.push("monoBrowserProfiles".to_owned());
            }
        }
        if device.permission == Permission::Control && !hidden("monoFullAccess") {
            list.push("monoFullAccess".to_owned());
        }
    }
    if device.kind == DeviceKind::Web
        && device.permission == Permission::Control
        && terminal_allowed(&device.id)
        && !HIDDEN_CAPABILITIES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|name| name == "terminal")
    {
        list.push("terminal".to_owned());
    }
    list
}

static HIDDEN_CAPABILITIES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Stops advertising `names`. Only the headless E2E desktop calls this, to behave like an older
/// release that lacks them; the app never does.
#[doc(hidden)]
pub fn hide_capabilities(names: &[String]) {
    *HIDDEN_CAPABILITIES
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = names.to_vec();
}

fn capabilities_with(flags: &PolicyFlags, approvals_gate: bool) -> Vec<String> {
    // The desktop supports cloud sessions: the web shows its cloud UI on this.
    let mut list = vec!["cloud".to_owned()];
    if flags.remote_git_push {
        list.push("gitPush".to_owned());
    }
    if flags.remote_cloud_start {
        list.push("cloudStart".to_owned());
    }
    if flags.remote_cloud_start && flags.remote_git_push {
        list.push("cloudMove".to_owned());
    }
    if approvals_effective(flags, approvals_gate) {
        list.push("approvals".to_owned());
    }
    // The app answers `chat.mentionedFile` (a read, always on).
    list.push("mentionedFiles".to_owned());
    // The widened evidence of rule 2 (a shell command or its output naming the file, or a file
    // made after the conversation began): a web that sees this knows a refusal is final.
    list.push("mentionedFiles2".to_owned());
    // `file.prepare`: files are opened through encrypted objects in R2 (a read, always on).
    list.push("fileTransfer".to_owned());
    // `commands.list` (a read) and `commands.run` (Control): the `/` menu of a session composer.
    list.push("slashCommands".to_owned());
    // `workflows.list` and `workflows.runs` (reads): the read-only Workflows screen.
    list.push("workflows".to_owned());
    // `host.health` (a read): CPU, memory and the heavy processes, for the status chip of the footer.
    list.push("hostHealth".to_owned());
    // `queue` in a conversation's state and the `conversation.waiting*` changes (`mobile::queue`).
    list.push("messageQueue".to_owned());
    // `conversation.attachment` (a read) and `files` on user messages: names and small pictures.
    list.push("messageAttachments".to_owned());
    // `monoSessions` in `workspace.list` and `includeMonoSessions` of `sessions.list`: the
    // sessions a Mono started that the sidebar hides.
    list.push("monoSessions".to_owned());
    list
}

#[cfg(test)]
mod tests {
    use super::super::host::{APP_METHODS, HOST_METHODS};
    use super::*;
    use serde_json::json;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn the_workflow_reads_are_plain_reads_and_have_a_capability() {
        for method in ["workflows.list", "workflows.runs"] {
            assert_eq!(classify(method, &json!({})), Some(Access::Read), "{method}");
            assert!(APP_METHODS.contains(&method), "{method}");
        }
        let flags = PolicyFlags::default();
        assert!(capabilities_with(&flags, false).contains(&"workflows".to_owned()));
    }

    #[test]
    fn every_app_and_host_method_has_a_class() {
        for method in APP_METHODS.iter().chain(HOST_METHODS) {
            assert!(entry(method).is_some(), "{method} has no class");
        }
        let known: BTreeSet<_> = APP_METHODS.iter().chain(HOST_METHODS).copied().collect();
        for entry in METHODS {
            assert!(known.contains(entry.name), "{} is not a method", entry.name);
        }
        let mut names = BTreeSet::new();
        for entry in METHODS {
            assert!(names.insert(entry.name), "{} listed twice", entry.name);
        }
    }

    #[test]
    fn transport_matches_who_answers() {
        for method in APP_METHODS {
            assert_eq!(entry(method).unwrap().transport, Transport::App, "{method}");
        }
        for method in HOST_METHODS {
            assert_eq!(
                entry(method).unwrap().transport,
                Transport::Host,
                "{method}"
            );
        }
    }

    #[test]
    fn unknown_methods_have_no_class() {
        assert_eq!(classify("cloud.delete", &json!({})), None);
    }

    #[test]
    fn parameter_dependent_classes_follow_the_table() {
        let c = |m: &str, p: Value| classify(m, &p).unwrap();
        assert_eq!(c("accounts.usage", json!({})), Access::Read);
        assert_eq!(
            c("accounts.usage", json!({"refresh": true})),
            Access::Control
        );
        for action in ["stage", "unstage", "stageAll", "unstageAll", "generate"] {
            assert_eq!(
                c("project.gitAction", json!({"action": action})),
                Access::Control
            );
        }
        assert_eq!(
            c("project.gitAction", json!({"action": "commit"})),
            Access::Control
        );
        let push = Access::DeniedForWebUnless(Toggle::RemoteGitPush);
        for params in [
            json!({"action": "sync"}),
            json!({"action": "pr"}),
            json!({"action": "commit", "push": true}),
            json!({"action": "commit", "createPr": true}),
        ] {
            assert_eq!(c("project.gitAction", params), push);
        }
        assert_eq!(c("project.gitAction", json!({})), Access::DeniedForWeb);
        assert_eq!(
            c("project.gitAction", json!({"action": "rebase"})),
            Access::DeniedForWeb
        );
        assert_eq!(c("device.selection", json!({})), Access::Read);
        // Who may narrow or widen is decided by the host's selection handler,
        // so the call is a read for every parameter.
        assert_eq!(c("device.selection", json!({"projects": []})), Access::Read);
        assert_eq!(
            c(
                "device.selection",
                json!({"addProjects": ["r"], "ticket": "t"})
            ),
            Access::Read
        );
        // Answering a pending device: the host checks the ticket, the target and the caller.
        for method in ["device.confirm", "device.deny"] {
            assert_eq!(
                c(method, json!({"deviceId": "x"})),
                Access::Read,
                "{method}"
            );
        }
        assert_eq!(c("session.start", json!({})), Access::Control);
        assert_eq!(
            c("session.start", json!({"target": {"kind": "cloud"}})),
            Access::ControlWith(vec![Toggle::RemoteCloudStart])
        );
        for method in ["session.start", "session.configure"] {
            assert_eq!(
                c(method, json!({"runtimeMode": "full-access"})),
                Access::DeniedForRemote
            );
        }
        assert_eq!(c("mono.saveFile", json!({})), Access::DeniedForWeb);
        assert_eq!(c("mono.delete", json!({})), Access::WebPasskey);
        assert_eq!(c("mono.reset", json!({})), Access::Control);
        assert_eq!(c("mono.emoji", json!({})), Access::Read);
        // A plain read stays a read; a write through mono.file is a save.
        assert_eq!(c("mono.file", json!({"file": "soul"})), Access::Read);
        assert_eq!(
            c("mono.file", json!({"file": "soul", "text": "x"})),
            Access::DeniedForWeb
        );
        assert_eq!(
            c("mono.file", json!({"file": "soul", "expectedHash": "h"})),
            Access::DeniedForWeb
        );
        for method in ["device.push", "project.fileHighlight"] {
            assert_eq!(c(method, json!({})), Access::UnsupportedWeb);
        }
    }

    #[test]
    fn a_queue_change_needs_control_and_follows_the_access_of_sending() {
        for method in [
            "conversation.waitingEdit",
            "conversation.waitingRemove",
            "conversation.waitingSend",
        ] {
            for conversation in ["mono:m1", "mono:m2", "chief", "s1"] {
                let params = json!({"conversationId": conversation, "messageId": "a"});
                for kind in [DeviceKind::Phone, DeviceKind::Web, DeviceKind::Peer] {
                    for permission in [Permission::Read, Permission::Control] {
                        for monos in [None, Some(vec!["m1".to_owned()])] {
                            let mut device = ctx(kind, permission);
                            device.monos = monos;
                            let send = call(&device, "conversation.send", params.clone(), &ON);
                            let change = call(&device, method, params.clone(), &ON);
                            assert_eq!(change, send, "{kind:?} {permission:?} {method}");
                        }
                    }
                }
            }
            let reader = ctx(DeviceKind::Web, Permission::Read);
            assert_eq!(
                call(&reader, method, json!({"conversationId": "s1"}), &ON),
                Some(Code::ReadOnly),
                "{method}"
            );
        }
    }

    #[test]
    fn a_message_attachment_follows_the_access_of_reading_the_conversation() {
        for conversation in ["mono:m1", "mono:m2", "chief", "s1"] {
            let params =
                json!({"conversationId": conversation, "turnId": "t0", "itemId": "r0", "index": 0});
            for kind in [DeviceKind::Phone, DeviceKind::Web, DeviceKind::Peer] {
                for monos in [None, Some(vec!["m1".to_owned()])] {
                    let mut reader = ctx(kind, Permission::Read);
                    reader.monos = monos.clone();
                    let answer = call(&reader, "conversation.attachment", params.clone(), &ON);
                    let read = call(&reader, "conversation.read", params.clone(), &ON);
                    assert_eq!(answer, read, "{kind:?} {conversation} {monos:?}");
                    if kind != DeviceKind::Peer {
                        let hidden = monos.is_some() && matches!(conversation, "mono:m2" | "chief");
                        assert_eq!(answer, hidden.then_some(Code::NotSelected));
                    }
                }
            }
        }
    }

    #[test]
    fn a_mentioned_file_read_is_an_app_read_for_every_device_and_follows_the_mono_selection() {
        let entry = entry("chat.mentionedFile").unwrap();
        assert_eq!(
            (entry.class, entry.transport),
            (Class::Read, Transport::App)
        );
        let params = json!({"conversationId": "mono:m1", "path": "a.html"});
        assert_eq!(classify("chat.mentionedFile", &params), Some(Access::Read));
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            let reader = ctx(kind, Permission::Read);
            assert_eq!(
                call(&reader, "chat.mentionedFile", params.clone(), &ON),
                None
            );
            let mut narrowed = ctx(kind, Permission::Control);
            narrowed.monos = Some(vec!["other".into()]);
            assert_eq!(
                call(&narrowed, "chat.mentionedFile", params.clone(), &ON),
                Some(Code::NotSelected)
            );
            narrowed.monos = Some(vec!["m1".into()]);
            assert_eq!(
                call(&narrowed, "chat.mentionedFile", params.clone(), &ON),
                None
            );
        }
        assert!(capabilities_with(&PolicyFlags::default(), false)
            .contains(&"mentionedFiles".to_owned()));
    }

    #[test]
    fn a_handoff_and_a_compact_window_pick_are_control_and_a_read_only_device_is_refused() {
        let handoff = entry("sessions.handoff").unwrap();
        assert_eq!(
            (handoff.class, handoff.transport),
            (Class::Control, Transport::App)
        );
        assert!(APP_METHODS.contains(&"sessions.handoff"));
        let params = json!({"conversationId": "s1"});
        assert_eq!(classify("sessions.handoff", &params), Some(Access::Control));
        // The compact window rides on `session.configure`, which stays Control.
        let pick = json!({"conversationId": "s1", "compactWindow": "full"});
        assert_eq!(classify("session.configure", &pick), Some(Access::Control));
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            let reader = ctx(kind, Permission::Read);
            let control = ctx(kind, Permission::Control);
            for (method, params) in [("sessions.handoff", &params), ("session.configure", &pick)] {
                assert_eq!(
                    call(&reader, method, params.clone(), &ON),
                    Some(Code::ReadOnly),
                    "{method}"
                );
                assert_eq!(
                    call(&control, method, params.clone(), &ON),
                    None,
                    "{method}"
                );
            }
            // A Mono the device did not select stays out of reach.
            let mut narrowed = ctx(kind, Permission::Control);
            narrowed.monos = Some(vec!["other".into()]);
            assert_eq!(
                call(
                    &narrowed,
                    "sessions.handoff",
                    json!({"conversationId": "mono:m1"}),
                    &ON
                ),
                Some(Code::NotSelected)
            );
        }
    }

    #[test]
    fn the_chief_methods_follow_read_and_control_and_send_needs_the_desktop_setting() {
        for (method, class) in [
            ("chief.profile", Class::Read),
            ("chief.proposals", Class::Read),
            ("chief.machines", Class::Read),
            ("chief.proposal.send", Class::Control),
            ("chief.proposal.edit", Class::Control),
            ("chief.proposal.cancel", Class::Control),
            ("chief.update", Class::Control),
        ] {
            let entry = entry(method).unwrap();
            assert_eq!((entry.class, entry.transport), (class, Transport::App));
        }
        let params = json!({"proposalId": "p_00000001", "instruction": "go"});
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            let reader = ctx(kind, Permission::Read);
            let control = ctx(kind, Permission::Control);
            for method in ["chief.profile", "chief.proposals", "chief.machines"] {
                assert_eq!(call(&reader, method, json!({}), &ON), None, "{method}");
            }
            // A read-only device may read the Chief's chat but not write to it, or act on a card.
            let chat = json!({"conversationId": "chief"});
            for method in [
                "conversation.read",
                "conversation.older",
                "conversation.attachment",
            ] {
                assert_eq!(call(&reader, method, chat.clone(), &ON), None, "{method}");
            }
            for method in [
                "conversation.send",
                "conversation.waitingEdit",
                "conversation.waitingRemove",
                "conversation.waitingSend",
                "chief.proposal.send",
                "chief.proposal.edit",
                "chief.proposal.cancel",
                "chief.update",
            ] {
                assert_eq!(
                    call(&reader, method, params.clone(), &ON),
                    Some(Code::ReadOnly),
                    "{method}"
                );
                assert_eq!(call(&control, method, params.clone(), &ON), None);
            }
            // Send: Control AND the Chief's own setting. The setting is not a policy flag, so
            // the app asks `chief_send_allowed` with it.
            assert_eq!(
                code(chief_send_allowed(&control, false)),
                Some(Code::Disabled)
            );
            assert_eq!(code(chief_send_allowed(&control, true)), None);
            assert_eq!(
                code(chief_send_allowed(&reader, true)),
                Some(Code::ReadOnly)
            );
        }
    }

    #[test]
    fn a_device_narrowed_to_some_projects_or_monos_never_reaches_the_chief() {
        let chat = json!({"conversationId": "chief"});
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            let mut device = ctx(kind, Permission::Control);
            device.projects = Some(vec!["p1".into()]);
            for (method, params) in [
                ("conversation.read", chat.clone()),
                ("conversation.attachment", chat.clone()),
                ("conversation.send", chat.clone()),
                ("chief.proposals", json!({})),
                ("chief.profile", json!({})),
                ("chief.machines", json!({})),
                ("chief.proposal.cancel", json!({"proposalId": "p_00000001"})),
                ("chief.update", json!({"name": "Boss"})),
            ] {
                assert_eq!(
                    call(&device, method, params, &ON),
                    Some(Code::NotSelected),
                    "{method}"
                );
            }
            device.projects = None;
            device.monos = Some(vec![]);
            assert_eq!(
                call(&device, "chief.proposals", json!({}), &ON),
                Some(Code::NotSelected)
            );
            let mut reply = json!({"projects": [], "chief": {"enabled": true}});
            filter_reply(&device, "workspace.list", &mut reply);
            assert!(reply.get("chief").is_none());
        }
        let mut reply = json!({"projects": [], "chief": {"enabled": true}});
        filter_reply(
            &ctx(DeviceKind::Web, Permission::Read),
            "workspace.list",
            &mut reply,
        );
        assert_eq!(reply["chief"]["enabled"], true);
    }

    #[test]
    fn error_codes_equal_the_web_link_list() {
        let mut ours: Vec<&str> = Code::ALL.iter().map(|c| c.as_str()).collect();
        ours.sort_unstable();
        assert_eq!(ours, super::super::web_link::frame::DESKTOP_ERROR_CODES);
        assert_eq!(Code::ReadOnly.as_str(), "read_only");
        assert_eq!(Code::InstanceBusy.as_str(), "instance_busy");
    }

    fn ctx(kind: DeviceKind, permission: Permission) -> DeviceContext {
        DeviceContext {
            id: "d".into(),
            kind,
            permission,
            projects: None,
            monos: None,
        }
    }

    const ON: PolicyFlags = PolicyFlags {
        remote_git_push: true,
        remote_cloud_start: true,
        remote_approvals: true,
        show_push_content: true,
    };

    /// Every toggle off, including the ones on by default.
    const OFF: PolicyFlags = PolicyFlags {
        remote_git_push: false,
        remote_cloud_start: false,
        remote_approvals: false,
        show_push_content: true,
    };

    fn code(result: Result<(), Denial>) -> Option<Code> {
        result.err().map(|d| d.code)
    }

    fn call(
        device: &DeviceContext,
        method: &str,
        params: Value,
        flags: &PolicyFlags,
    ) -> Option<Code> {
        code(authorize_with(device, method, &params, flags, true))
    }

    #[test]
    fn every_code_round_trips_through_its_text() {
        for code in Code::ALL {
            assert_eq!(code_of_error(code.message()), Some(*code));
            assert_eq!(Denial::new(*code).error, code.message());
        }
        assert_eq!(Code::Unsupported.message(), "Unsupported mobile operation");
        assert_eq!(Code::Busy.message(), "Desktop is busy; try again");
        assert_eq!(code_of_error("something else"), None);
    }

    #[test]
    fn phone_default_context_keeps_todays_answers() {
        let device = Device {
            id: "d".into(),
            name: "Phone".into(),
            fingerprint: "ab".into(),
            push: None,
            kind: DeviceKind::Phone,
            permission: Permission::Control,
            projects: None,
            monos: None,
            server_device_id: None,
            created_at: None,
            last_seen: None,
            accept_commands: false,
            read_sessions: false,
            accept_starts: false,
            accept_mono_create: false,
            created_monos: Vec::new(),
            accept_direct: false,
        };
        let phone = DeviceContext::phone(&device);
        assert_eq!(phone.kind, DeviceKind::Phone);
        assert_eq!(phone.permission, Permission::Control);
        assert!(phone.projects.is_none() && phone.monos.is_none());
        let off = OFF;
        for entry in METHODS {
            let params = match entry.name {
                "project.gitAction" => json!({"action": "stage"}),
                // Held back by design: see the checks below.
                "session.answerApproval"
                | "mono.answerBrowserApproval"
                | "cloud.moveToCloud"
                | "cloud.moveToLocal"
                | "cloud.cancelMove" => continue,
                // Needs a passkey, which a phone does not have.
                "mono.delete" => continue,
                // A shell is for browsers only: see the terminal tests.
                _ if entry.class == Class::Terminal => continue,
                _ => json!({}),
            };
            assert_eq!(
                call(&phone, entry.name, params, &off),
                None,
                "{}",
                entry.name
            );
        }
        assert_eq!(
            call(&phone, "mono.delete", json!({}), &off),
            Some(Code::Forbidden)
        );
        for action in ["sync", "pr"] {
            assert_eq!(
                call(&phone, "project.gitAction", json!({"action": action}), &off),
                None
            );
        }
        // The deliberate tightenings.
        for method in ["session.start", "session.configure"] {
            assert_eq!(
                call(&phone, method, json!({"runtimeMode": "full-access"}), &ON),
                Some(Code::Forbidden)
            );
        }
        assert_eq!(call(&phone, "session.answerApproval", json!({}), &ON), None);
        assert_eq!(
            code(authorize_with(
                &phone,
                "session.answerApproval",
                &json!({}),
                &ON,
                false
            )),
            Some(Code::Disabled)
        );
        assert_eq!(
            code(authorize(&phone, "session.answerApproval", &json!({}))),
            Some(Code::Disabled)
        );
        // A browser card follows the same toggle; listing them is a read.
        assert_eq!(
            call(&phone, "mono.answerBrowserApproval", json!({}), &ON),
            None
        );
        assert_eq!(
            code(authorize_with(
                &phone,
                "mono.answerBrowserApproval",
                &json!({}),
                &ON,
                false
            )),
            Some(Code::Disabled)
        );
        assert_eq!(
            call(&phone, "mono.answerBrowserApproval", json!({}), &off),
            Some(Code::Disabled)
        );
        assert_eq!(call(&phone, "mono.browserApprovals", json!({}), &off), None);
    }

    #[test]
    fn browser_approvals_follow_the_devices_mono_selection() {
        let mut device = ctx(DeviceKind::Web, Permission::Control);
        device.monos = Some(vec!["mira".into()]);
        for method in ["mono.browserApprovals", "mono.answerBrowserApproval"] {
            assert_eq!(
                code(authorize_with(
                    &device,
                    method,
                    &json!({"monoId": "other"}),
                    &ON,
                    true
                )),
                Some(Code::NotSelected),
                "{method}"
            );
            assert_eq!(
                code(authorize_with(
                    &device,
                    method,
                    &json!({"monoId": "mira"}),
                    &ON,
                    true
                )),
                None,
                "{method}"
            );
        }
        let reader = ctx(DeviceKind::Web, Permission::Read);
        assert_eq!(
            code(authorize_with(
                &reader,
                "mono.answerBrowserApproval",
                &json!({"monoId": "mira"}),
                &ON,
                true
            )),
            Some(Code::ReadOnly)
        );
    }

    #[test]
    fn every_method_follows_its_class_per_device() {
        let off = OFF;
        let devices = [
            (DeviceKind::Phone, Permission::Read),
            (DeviceKind::Phone, Permission::Control),
            (DeviceKind::Web, Permission::Read),
            (DeviceKind::Web, Permission::Control),
        ];
        for entry in METHODS {
            let params = match entry.name {
                "project.gitAction" => json!({"action": "stage"}),
                "session.answerApproval" => json!({}),
                _ => json!({}),
            };
            let Some(access) = classify(entry.name, &params) else {
                panic!("{} is unclassified", entry.name);
            };
            for (kind, permission) in devices {
                let device = ctx(kind, permission);
                let web = kind == DeviceKind::Web;
                let read = permission == Permission::Read;
                let expected = match &access {
                    Access::Read => None,
                    Access::Control => read.then_some(Code::ReadOnly),
                    Access::ControlWith(_) => {
                        Some(if read { Code::ReadOnly } else { Code::Disabled })
                    }
                    Access::DeniedForWeb | Access::DeniedForWebUnless(_) => {
                        if web {
                            Some(Code::Forbidden)
                        } else {
                            read.then_some(Code::ReadOnly)
                        }
                    }
                    Access::DeniedForRemote => Some(Code::Forbidden),
                    // Never with these empty params; covered by its own test.
                    Access::MonoFullAccess => unreachable!("{} with empty params", entry.name),
                    Access::WebPasskey => {
                        if web {
                            read.then_some(Code::ReadOnly)
                        } else {
                            Some(Code::Forbidden)
                        }
                    }
                    Access::UnsupportedWeb => web.then_some(Code::Unsupported),
                    // Read-only first, then the toggle, which is off here.
                    Access::Terminal => Some(if !web {
                        Code::Forbidden
                    } else if read {
                        Code::ReadOnly
                    } else {
                        Code::Disabled
                    }),
                };
                let expected = if matches!(
                    entry.name,
                    "session.answerApproval" | "mono.answerBrowserApproval"
                ) && expected.is_none()
                {
                    Some(Code::Disabled)
                } else {
                    expected
                };
                assert_eq!(
                    code(authorize_with(&device, entry.name, &params, &off, false)),
                    expected,
                    "{} for {kind:?}/{permission:?}",
                    entry.name
                );
            }
        }
        // An unclassified method fails closed, for every device.
        for device in [
            ctx(DeviceKind::Web, Permission::Read),
            ctx(DeviceKind::Web, Permission::Control),
            ctx(DeviceKind::Phone, Permission::Control),
        ] {
            assert_eq!(
                call(&device, "cloud.delete", json!({}), &off),
                Some(Code::Unsupported)
            );
        }
    }

    #[test]
    fn mono_file_with_text_is_a_save_for_every_device() {
        let write = json!({"monoId": "m1", "file": "soul", "text": "x"});
        let read = json!({"monoId": "m1", "file": "soul"});
        for permission in [Permission::Read, Permission::Control] {
            let web = ctx(DeviceKind::Web, permission);
            assert_eq!(
                call(&web, "mono.file", write.clone(), &ON),
                Some(Code::Forbidden)
            );
            assert_eq!(call(&web, "mono.file", read.clone(), &ON), None);
        }
        let read_phone = ctx(DeviceKind::Phone, Permission::Read);
        assert_eq!(
            call(&read_phone, "mono.file", write.clone(), &ON),
            Some(Code::ReadOnly)
        );
        assert_eq!(call(&read_phone, "mono.file", read.clone(), &ON), None);
        let phone = ctx(DeviceKind::Phone, Permission::Control);
        assert_eq!(call(&phone, "mono.file", write, &ON), None);
        assert_eq!(call(&phone, "mono.file", read, &ON), None);
    }

    #[test]
    fn web_cannot_write_monos_and_git_push_needs_the_toggle() {
        let off = OFF;
        let web = ctx(DeviceKind::Web, Permission::Control);
        assert_eq!(
            call(&web, "mono.saveFile", json!({}), &ON),
            Some(Code::Forbidden)
        );
        // A web Control device may reset a Mono (host.rs adds the passkey ticket check).
        assert_eq!(call(&web, "mono.reset", json!({}), &ON), None);
        let web_reader = ctx(DeviceKind::Web, Permission::Read);
        assert_eq!(
            call(&web_reader, "mono.reset", json!({}), &ON),
            Some(Code::ReadOnly)
        );
        let phone_control = ctx(DeviceKind::Phone, Permission::Control);
        assert_eq!(call(&phone_control, "mono.reset", json!({}), &ON), None);
        // Deleting one: the same for a web device, and never for a device without a passkey.
        assert_eq!(call(&web, "mono.delete", json!({}), &off), None);
        assert_eq!(
            call(&web_reader, "mono.delete", json!({}), &ON),
            Some(Code::ReadOnly)
        );
        for permission in [Permission::Read, Permission::Control] {
            assert_eq!(
                call(
                    &ctx(DeviceKind::Phone, permission),
                    "mono.delete",
                    json!({"ticket": "t", "ticketVerified": true}),
                    &ON
                ),
                Some(Code::Forbidden)
            );
        }
        // Only a Mono of the device's selection.
        let mut narrowed = ctx(DeviceKind::Web, Permission::Control);
        narrowed.monos = Some(vec!["m1".into()]);
        assert_eq!(
            call(&narrowed, "mono.delete", json!({"monoId": "m1"}), &ON),
            None
        );
        assert_eq!(
            call(&narrowed, "mono.delete", json!({"monoId": "m2"}), &ON),
            Some(Code::NotSelected)
        );
        let pushes = [
            json!({"action": "sync"}),
            json!({"action": "pr"}),
            json!({"action": "commit", "push": true}),
            json!({"action": "commit", "createPr": true}),
        ];
        for params in pushes {
            assert_eq!(
                call(&web, "project.gitAction", params.clone(), &off),
                Some(Code::Forbidden)
            );
            assert_eq!(call(&web, "project.gitAction", params.clone(), &ON), None);
            let reader = ctx(DeviceKind::Web, Permission::Read);
            assert_eq!(
                call(&reader, "project.gitAction", params, &ON),
                Some(Code::ReadOnly)
            );
        }
        for action in ["stage", "unstage", "generate", "commit"] {
            let params = json!({"action": action});
            assert_eq!(
                call(&web, "project.gitAction", params.clone(), &off),
                None,
                "{action}"
            );
            let reader = ctx(DeviceKind::Web, Permission::Read);
            assert_eq!(
                call(&reader, "project.gitAction", params, &off),
                Some(Code::ReadOnly)
            );
        }
    }

    #[test]
    fn only_a_control_device_may_update_the_desktop_app() {
        let off = OFF;
        for kind in [DeviceKind::Web, DeviceKind::Phone] {
            let reader = ctx(kind, Permission::Read);
            let control = ctx(kind, Permission::Control);
            assert_eq!(
                call(&reader, "desktop.update", json!({"confirm": true}), &off),
                Some(Code::ReadOnly)
            );
            assert_eq!(call(&control, "desktop.update", json!({}), &off), None);
            // The status is a read, and the update is never one (it is audited).
            assert_eq!(call(&reader, "desktop.updateStatus", json!({}), &off), None);
        }
        assert_eq!(
            classify("desktop.update", &json!({})),
            Some(Access::Control)
        );
        assert_eq!(
            classify("desktop.updateStatus", &json!({})),
            Some(Access::Read)
        );
    }

    #[test]
    fn full_access_is_forbidden_for_every_device() {
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            let device = ctx(kind, Permission::Control);
            for method in ["session.start", "session.configure"] {
                assert_eq!(
                    call(&device, method, json!({"runtimeMode": "full-access"}), &ON),
                    Some(Code::Forbidden)
                );
                assert_eq!(
                    call(&device, method, json!({"runtimeMode": "default"}), &ON),
                    None
                );
            }
        }
    }

    #[test]
    fn cloud_toggles_gate_every_device_kind() {
        let off = OFF;
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            let device = ctx(kind, Permission::Control);
            let start = json!({"target": {"kind": "cloud"}});
            assert_eq!(
                call(&device, "session.start", start.clone(), &off),
                Some(Code::Disabled)
            );
            assert_eq!(call(&device, "session.start", start, &ON), None);
            assert_eq!(
                call(&device, "cloud.moveToCloud", json!({}), &off),
                Some(Code::Disabled)
            );
            assert_eq!(call(&device, "cloud.moveToCloud", json!({}), &ON), None);
        }
    }

    #[test]
    fn selection_limits_projects_monos_and_mono_conversations() {
        let mut device = ctx(DeviceKind::Web, Permission::Control);
        device.projects = Some(vec!["p1".into()]);
        device.monos = Some(vec!["m1".into()]);
        let off = OFF;
        let cases = [
            ("project.files", json!({"projectId": "p1"}), None),
            (
                "project.files",
                json!({"projectId": "p2"}),
                Some(Code::NotSelected),
            ),
            ("mono.document", json!({"monoId": "m1"}), None),
            (
                "mono.document",
                json!({"monoId": "m2"}),
                Some(Code::NotSelected),
            ),
            (
                "conversation.read",
                json!({"conversationId": "mono:m1"}),
                None,
            ),
            (
                "conversation.read",
                json!({"conversationId": "mono:m2"}),
                Some(Code::NotSelected),
            ),
            (
                "conversation.read",
                json!({"conversationId": "session-x"}),
                None,
            ),
            (
                "sessions.list",
                json!({"projectId": "p2"}),
                Some(Code::NotSelected),
            ),
        ];
        for (method, params, expected) in cases {
            assert_eq!(
                call(&device, method, params.clone(), &off),
                expected,
                "{method} {params}"
            );
        }
        // Permission errors come before the selection.
        let mut reader = device.clone();
        reader.permission = Permission::Read;
        assert_eq!(
            call(
                &reader,
                "session.cancel",
                json!({"conversationId": "mono:m2"}),
                &off
            ),
            Some(Code::ReadOnly)
        );
        // No selection means all.
        let all = ctx(DeviceKind::Web, Permission::Control);
        assert_eq!(
            call(&all, "project.files", json!({"projectId": "p2"}), &off),
            None
        );
    }

    fn catalog() -> Value {
        json!({
            "projects": [{"id": "p1"}, {"id": "p2"}],
            "monos": [
                {"id": "m1", "projectIds": ["p1", "p2"], "sessionId": "s-m1"},
                {"id": "m2", "projectIds": ["p1"], "sessionId": "s-m2"}
            ],
            "sessions": [
                {"id": "a", "projectId": "p1"},
                {"id": "b", "projectId": "p2"},
                {"id": "s-m1", "projectId": "p1", "monoId": "m1"},
                {"id": "s-m2", "projectId": "p1", "monoId": "m2"}
            ],
            "push": true
        })
    }

    #[test]
    fn a_mono_session_card_needs_both_its_project_and_its_mono_selected() {
        let ids = |projects: Option<&[&str]>, monos: Option<&[&str]>| {
            let list = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<Vec<_>>();
            let mut device = ctx(DeviceKind::Web, Permission::Read);
            device.projects = projects.map(list);
            device.monos = monos.map(list);
            let mut reply = json!({"projects": [], "monos": [], "sessions": [], "monoSessions": [
                {"id": "a", "projectId": "p1", "monoId": "m1"},
                {"id": "b", "projectId": "p2", "monoId": "m1"},
                {"id": "c", "projectId": "p1", "monoId": "m2"},
                {"id": "d", "projectId": "p1"},
            ]});
            filter_reply(&device, "workspace.list", &mut reply);
            reply["monoSessions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["id"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(None, None), ["a", "b", "c", "d"]);
        assert_eq!(ids(Some(&["p1"]), None), ["a", "c", "d"]);
        // A card that names no Mono is not for a device limited to some.
        assert_eq!(ids(None, Some(&["m1"])), ["a", "b"]);
        assert_eq!(ids(Some(&["p1"]), Some(&["m1"])), ["a"]);
        assert!(ids(Some(&["p2"]), Some(&["m2"])).is_empty());
        assert!(ids(Some(&[]), None).is_empty());
        assert!(ids(None, Some(&[])).is_empty());
    }

    #[test]
    fn a_session_of_two_monos_names_only_one_the_device_selected() {
        for (monos, expected) in [
            (None, Some("m1")),
            (Some(vec!["m2".to_owned()]), Some("m2")),
            (Some(vec!["m3".to_owned()]), None),
        ] {
            let mut device = ctx(DeviceKind::Web, Permission::Read);
            device.monos = monos;
            for method in ["workspace.list", "sessions.list"] {
                let mut reply = json!({"monoSessions": [
                    {"id": "a", "projectId": "p", "monoId": "m1", "monoIds": ["m1", "m2"]}
                ]});
                filter_reply(&device, method, &mut reply);
                let left: Vec<Value> = expected
                    .iter()
                    .map(|mono| json!({"id": "a", "projectId": "p", "monoId": mono}))
                    .collect();
                assert_eq!(reply["monoSessions"], json!(left));
            }
        }
    }

    #[test]
    fn filter_reply_hides_unselected_projects_and_monos() {
        let all = ctx(DeviceKind::Web, Permission::Read);
        let mut reply = catalog();
        filter_reply(&all, "workspace.list", &mut reply);
        assert_eq!(reply.to_string(), catalog().to_string());

        let mut device = all.clone();
        device.projects = Some(vec!["p1".into()]);
        let mut reply = catalog();
        filter_reply(&device, "workspace.list", &mut reply);
        assert_eq!(reply["projects"], json!([{"id": "p1"}]));
        assert_eq!(reply["monos"][0]["projectIds"], json!(["p1"]));
        let ids: Vec<_> = reply["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].clone())
            .collect();
        assert_eq!(ids, [json!("a"), json!("s-m1"), json!("s-m2")]);

        device.projects = None;
        device.monos = Some(vec!["m1".into()]);
        let mut reply = catalog();
        filter_reply(&device, "sessions.list", &mut reply);
        assert_eq!(reply["monos"].as_array().unwrap().len(), 1);
        let ids: Vec<_> = reply["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].clone())
            .collect();
        assert_eq!(ids, [json!("a"), json!("b"), json!("s-m1")]);

        // Other methods are left alone.
        let mut reply = catalog();
        filter_reply(&device, "conversation.read", &mut reply);
        assert_eq!(reply, catalog());
    }

    #[test]
    fn device_selection_reports_and_only_narrows() {
        let mut device = ctx(DeviceKind::Web, Permission::Control);
        let get = device_selection(&device, &json!({})).unwrap();
        assert_eq!(get.reply, json!({"projects": null, "monos": null}));
        assert_eq!(get.narrowed, None);

        let narrow = device_selection(&device, &json!({"projects": ["a", "b", "a"]})).unwrap();
        assert_eq!(narrow.reply, json!({"projects": ["a", "b"], "monos": null}));
        assert_eq!(
            narrow.narrowed,
            Some(Selection {
                projects: Some(vec!["a".into(), "b".into()]),
                monos: None
            })
        );

        device.projects = Some(vec!["a".into(), "b".into()]);
        let same = device_selection(&device, &json!({"projects": ["b", "a"]})).unwrap();
        assert!(same.narrowed.is_some());
        let unchanged = device_selection(&device, &json!({"projects": ["a", "b"]})).unwrap();
        assert_eq!(unchanged.narrowed, None);
        let smaller = device_selection(&device, &json!({"projects": ["a"], "monos": []})).unwrap();
        assert_eq!(
            smaller.narrowed,
            Some(Selection {
                projects: Some(vec!["a".into()]),
                monos: Some(vec![])
            })
        );

        let widen = Code::Forbidden.failure();
        assert_eq!(
            device_selection(&device, &json!({"projects": null})).unwrap_err(),
            widen
        );
        assert_eq!(
            device_selection(&device, &json!({"projects": ["a", "c"]})).unwrap_err(),
            widen
        );
        assert_eq!(widen.code.as_deref(), Some("forbidden"));

        let invalid = "Invalid mobile parameters";
        let too_long = "x".repeat(513);
        let too_many: Vec<String> = (0..1001).map(|i| i.to_string()).collect();
        for params in [
            json!({"projects": "a"}),
            json!({"projects": [1]}),
            json!({"monos": {"a": 1}}),
            json!({"projects": [too_long]}),
            json!({"projects": too_many}),
        ] {
            assert_eq!(
                device_selection(&device, &params).unwrap_err(),
                Failure::from(invalid),
                "{params}"
            );
        }
        // The policy lets every device reach the handler, which decides who
        // may narrow (web: read and control) or widen (see `selection.rs`).
        let reader = ctx(DeviceKind::Web, Permission::Read);
        assert_eq!(
            call(&reader, "device.selection", json!({"projects": []}), &ON),
            None
        );
        assert_eq!(call(&reader, "device.selection", json!({}), &ON), None);
    }

    #[test]
    fn capabilities_follow_flags_and_the_approvals_gate() {
        // Git push is on by default; the other toggles are off.
        assert_eq!(
            capabilities_with(&PolicyFlags::default(), false),
            [
                "cloud",
                "gitPush",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        assert_eq!(
            capabilities_with(&OFF, false),
            [
                "cloud",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        assert_eq!(
            capabilities_with(&ON, false),
            [
                "cloud",
                "gitPush",
                "cloudStart",
                "cloudMove",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        // The gate alone does not list approvals: the desktop toggle is needed too.
        assert_eq!(
            capabilities_with(&OFF, true),
            [
                "cloud",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        let toggle = PolicyFlags {
            remote_approvals: true,
            ..OFF
        };
        assert_eq!(
            capabilities_with(&toggle, false),
            [
                "cloud",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        assert_eq!(
            capabilities_with(&toggle, true),
            [
                "cloud",
                "approvals",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        assert_eq!(
            capabilities_with(&ON, true),
            [
                "cloud",
                "gitPush",
                "cloudStart",
                "cloudMove",
                "approvals",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
    }

    /// H-11, H-14: `cloudStart` follows the cloud toggle, `cloudMove` needs it
    /// and the push toggle too (a move pushes a branch).
    #[test]
    fn cloud_capabilities_follow_their_toggles() {
        let flags = |push, cloud| PolicyFlags {
            remote_git_push: push,
            remote_cloud_start: cloud,
            remote_approvals: false,
            show_push_content: true,
        };
        assert_eq!(
            capabilities_with(&flags(false, true), false),
            [
                "cloud",
                "cloudStart",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        assert_eq!(
            capabilities_with(&flags(true, false), false),
            [
                "cloud",
                "gitPush",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        assert_eq!(
            capabilities_with(&flags(true, true), false),
            [
                "cloud",
                "gitPush",
                "cloudStart",
                "cloudMove",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        assert_eq!(
            capabilities_with(&flags(false, false), false),
            [
                "cloud",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
    }

    /// H-08: approvals are effective only with the U-13 gate AND the toggle.
    #[test]
    fn approvals_need_both_the_gate_and_the_desktop_toggle() {
        let phone = ctx(DeviceKind::Phone, Permission::Control);
        let web = ctx(DeviceKind::Web, Permission::Control);
        for (gate, toggle) in [(false, false), (false, true), (true, false), (true, true)] {
            let flags = PolicyFlags {
                remote_approvals: toggle,
                ..PolicyFlags::default()
            };
            let on = gate && toggle;
            assert_eq!(approvals_effective(&flags, gate), on, "{gate}/{toggle}");
            assert_eq!(
                capabilities_with(&flags, gate).contains(&"approvals".to_owned()),
                on,
                "{gate}/{toggle}"
            );
            for device in [&phone, &web] {
                assert_eq!(
                    code(authorize_with(
                        device,
                        "session.answerApproval",
                        &json!({}),
                        &flags,
                        gate
                    )),
                    (!on).then_some(Code::Disabled),
                    "{gate}/{toggle}/{:?}",
                    device.kind
                );
            }
        }
    }

    /// U-13 passed: the real gate is on, so the desktop toggle decides. Toggle
    /// off is refused with the existing code, toggle on lets a control device
    /// answer, and a read device is refused either way.
    #[test]
    fn with_the_real_gate_on_the_toggle_decides() {
        assert!(
            !PolicyFlags::default().remote_approvals,
            "the toggle defaults off"
        );
        assert!(!approvals_effective(
            &PolicyFlags::default(),
            REMOTE_APPROVALS_ENABLED
        ));
        let off = OFF;
        let on = PolicyFlags {
            remote_approvals: true,
            ..PolicyFlags::default()
        };
        let answer = |device: &DeviceContext, flags: &PolicyFlags| {
            code(authorize_with(
                device,
                "session.answerApproval",
                &json!({}),
                flags,
                REMOTE_APPROVALS_ENABLED,
            ))
        };
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            let control = ctx(kind, Permission::Control);
            let reader = ctx(kind, Permission::Read);
            assert_eq!(answer(&control, &off), Some(Code::Disabled), "{kind:?}");
            assert_eq!(answer(&control, &on), None, "{kind:?}");
            assert_eq!(answer(&reader, &on), Some(Code::ReadOnly), "{kind:?}");
            assert_eq!(answer(&reader, &off), Some(Code::ReadOnly), "{kind:?}");
        }
        assert_eq!(
            capabilities_with(&off, REMOTE_APPROVALS_ENABLED),
            [
                "cloud",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
        assert_eq!(
            capabilities_with(&on, REMOTE_APPROVALS_ENABLED),
            [
                "cloud",
                // Git push is on by default and `on` keeps the other defaults.
                "gitPush",
                "approvals",
                "mentionedFiles",
                "mentionedFiles2",
                "fileTransfer",
                "slashCommands",
                "workflows",
                "hostHealth",
                "messageQueue",
                "messageAttachments",
                "monoSessions"
            ]
        );
    }

    /// M1: saves from several threads never share a temporary file, so each
    /// one lands whole and none leaves a temp file behind.
    #[test]
    fn concurrent_saves_use_their_own_temporary_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SETTINGS_FILE);
        let threads: Vec<_> = (0..8)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let mut settings = PolicySettings::default();
                    settings.flags.remote_git_push = i % 2 == 0;
                    for _ in 0..20 {
                        save_settings(&path, &settings).unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let saved = std::fs::read(&path).unwrap();
        assert!(serde_json::from_slice::<PolicySettings>(&saved).is_ok());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn settings_round_trip_and_default_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SETTINGS_FILE);
        assert_eq!(load_settings(&path), PolicySettings::default());
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(load_settings(&path), PolicySettings::default());
        let mut settings = PolicySettings::default();
        // Git push defaults on, so turning it off is what the round trip must keep.
        settings.flags.remote_git_push = false;
        settings
            .deny_patterns
            .insert("/p".into(), vec!["*.pem".into()]);
        save_settings(&path, &settings).unwrap();
        assert_eq!(load_settings(&path), settings);
        let leftovers = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"remoteGitPush\": false") && text.contains("\"denyPatterns\""));
        let empty = serde_json::to_string(&PolicySettings::default()).unwrap();
        assert_eq!(
            empty,
            r#"{"remoteGitPush":true,"remoteCloudStart":false,"remoteApprovals":false,"showPushContent":true,"denyPatterns":{}}"#
        );
        // A file saved before the setting existed keeps it on.
        std::fs::write(&path, br#"{"remoteGitPush":true,"denyPatterns":{}}"#).unwrap();
        assert!(load_settings(&path).flags.show_push_content);
        std::fs::write(&path, br#"{"showPushContent":false}"#).unwrap();
        assert!(!load_settings(&path).flags.show_push_content);
        let partial: PolicySettings = serde_json::from_str("{}").unwrap();
        assert_eq!(partial, PolicySettings::default());
    }

    /// The Rust table and the TypeScript contract list the same methods with
    /// the same class.
    #[test]
    fn table_matches_the_typescript_contract() {
        let file: Value =
            serde_json::from_str(include_str!("../../../../web/protocol/methods.json")).unwrap();
        let theirs: BTreeMap<String, (String, String)> = file["methods"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["name"].as_str().unwrap().to_owned(),
                    (
                        m["class"].as_str().unwrap().to_owned(),
                        m["transport"].as_str().unwrap().to_owned(),
                    ),
                )
            })
            .collect();
        let ours: BTreeMap<String, (String, String)> = METHODS
            .iter()
            .map(|e| {
                (
                    e.name.to_owned(),
                    (e.class.as_str().to_owned(), e.transport.as_str().to_owned()),
                )
            })
            .collect();
        assert_eq!(ours, theirs);
    }

    const TERMINAL_METHODS: [&str; 5] = [
        "terminal.open",
        "terminal.read",
        "terminal.write",
        "terminal.resize",
        "terminal.close",
    ];

    #[test]
    fn the_terminal_is_its_own_class_and_control_does_not_imply_it() {
        for method in TERMINAL_METHODS {
            assert_eq!(entry(method).unwrap().class, Class::Terminal, "{method}");
            assert_eq!(entry(method).unwrap().transport, Transport::Host);
            assert_eq!(classify(method, &json!({})), Some(Access::Terminal));
        }
        assert_eq!(Class::Terminal.as_str(), "terminal");
        // A device with Control and every other toggle on still gets no shell.
        let control = ctx(DeviceKind::Web, Permission::Control);
        for method in TERMINAL_METHODS {
            assert_eq!(
                code(authorize_full(
                    &control,
                    method,
                    &json!({}),
                    &ON,
                    true,
                    false
                )),
                Some(Code::Disabled),
                "{method}"
            );
        }
        // And the shell toggle opens nothing but the shell.
        assert_eq!(
            code(authorize_full(
                &control,
                "mono.saveFile",
                &json!({}),
                &PolicyFlags::default(),
                false,
                true
            )),
            Some(Code::Forbidden)
        );
        assert_eq!(
            code(authorize_full(
                &control,
                "session.answerApproval",
                &json!({}),
                &PolicyFlags::default(),
                true,
                true
            )),
            Some(Code::Disabled)
        );
    }

    #[test]
    fn a_web_device_with_control_and_the_toggle_may_use_the_terminal_methods() {
        let control = ctx(DeviceKind::Web, Permission::Control);
        for method in TERMINAL_METHODS {
            let off = OFF;
            assert_eq!(
                code(authorize_full(
                    &control,
                    method,
                    &json!({}),
                    &off,
                    false,
                    true
                )),
                None,
                "{method}"
            );
        }
    }

    #[test]
    fn the_slash_menu_is_listed_by_any_device_and_run_only_with_control() {
        let params = json!({"conversationId": "s1", "command": "operator"});
        for kind in [DeviceKind::Web, DeviceKind::Phone] {
            let read = ctx(kind, Permission::Read);
            let control = ctx(kind, Permission::Control);
            assert_eq!(code(authorize(&read, "commands.list", &json!({}))), None);
            assert_eq!(
                code(authorize(&read, "commands.run", &params)),
                Some(Code::ReadOnly),
                "{kind:?}"
            );
            assert_eq!(code(authorize(&control, "commands.run", &params)), None);
        }
        assert_eq!(classify("commands.list", &json!({})), Some(Access::Read));
        assert_eq!(classify("commands.run", &params), Some(Access::Control));
        // Operator is no different from the other commands for a device outside its selection.
        let narrowed = DeviceContext {
            projects: Some(vec!["p1".into()]),
            ..ctx(DeviceKind::Web, Permission::Control)
        };
        assert_eq!(
            code(authorize(
                &narrowed,
                "commands.list",
                &json!({"projectId": "p2"})
            )),
            Some(Code::NotSelected)
        );
    }

    #[test]
    fn a_read_only_device_never_gets_the_terminal_whatever_the_toggle_says() {
        let read = ctx(DeviceKind::Web, Permission::Read);
        for method in TERMINAL_METHODS {
            for toggle in [false, true] {
                assert_eq!(
                    code(authorize_full(&read, method, &json!({}), &ON, true, toggle)),
                    Some(Code::ReadOnly),
                    "{method} toggle {toggle}"
                );
            }
        }
    }

    #[test]
    fn a_phone_never_gets_the_terminal() {
        for permission in [Permission::Read, Permission::Control] {
            let phone = ctx(DeviceKind::Phone, permission);
            for method in TERMINAL_METHODS {
                assert_eq!(
                    code(authorize_full(&phone, method, &json!({}), &ON, true, true)),
                    Some(Code::Forbidden),
                    "{method}"
                );
            }
        }
    }

    #[test]
    fn unknown_terminal_methods_fail_closed_even_with_the_toggle() {
        let control = ctx(DeviceKind::Web, Permission::Control);
        for method in [
            "terminal.exec",
            "terminal",
            "terminal.attach",
            "terminal.read ",
        ] {
            assert_eq!(
                code(authorize_full(
                    &control,
                    method,
                    &json!({}),
                    &ON,
                    true,
                    true
                )),
                Some(Code::Unsupported),
                "{method}"
            );
        }
    }

    #[test]
    fn the_terminal_selection_still_applies() {
        let mut control = ctx(DeviceKind::Web, Permission::Control);
        control.projects = Some(vec!["a".into()]);
        let params = json!({"projectId": "b"});
        assert_eq!(
            code(authorize_full(
                &control,
                "terminal.open",
                &params,
                &ON,
                true,
                true
            )),
            Some(Code::NotSelected)
        );
    }

    #[test]
    fn the_terminal_toggle_is_off_by_default_per_device_and_loads_from_old_files() {
        assert!(PolicySettings::default().terminal_devices.is_empty());
        // A file an earlier version wrote has no such field.
        let old: PolicySettings =
            serde_json::from_str(r#"{"remoteGitPush":true,"denyPatterns":{}}"#).unwrap();
        assert!(old.terminal_devices.is_empty());
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = settings();
        assert!(!terminal_allowed("policy-test-device"));
        set_terminal_allowed("policy-test-device", true);
        assert!(terminal_allowed("policy-test-device"));
        assert!(!terminal_allowed("another-policy-test-device"));
        // `authorize` reads the toggle of the device's own id.
        let mut web = ctx(DeviceKind::Web, Permission::Control);
        web.id = "policy-test-device".into();
        assert_eq!(code(authorize(&web, "terminal.open", &json!({}))), None);
        web.id = "another-policy-test-device".into();
        assert_eq!(
            code(authorize(&web, "terminal.open", &json!({}))),
            Some(Code::Disabled)
        );
        set_terminal_allowed("policy-test-device", false);
        assert!(!terminal_allowed("policy-test-device"));
        install_settings(before);
    }

    #[test]
    fn the_terminal_toggle_is_saved_with_the_settings() {
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = settings();
        let dir = std::env::temp_dir().join(format!("policy-terminal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(SETTINGS_FILE);
        set_terminal_allowed("saved-device", true);
        persist_settings(&path).unwrap();
        assert!(load_settings(&path)
            .terminal_devices
            .contains("saved-device"));
        set_terminal_allowed("saved-device", false);
        persist_settings(&path).unwrap();
        assert!(!load_settings(&path)
            .terminal_devices
            .contains("saved-device"));
        std::fs::remove_dir_all(&dir).unwrap();
        install_settings(before);
    }

    #[test]
    fn mono_reset_and_delete_are_advertised_to_control_web_devices_only_and_emoji_to_every_web_device(
    ) {
        let row = |kind, permission| Device {
            id: "caps-test-device".into(),
            name: "Laptop".into(),
            fingerprint: "f".into(),
            push: None,
            kind,
            permission,
            projects: None,
            monos: None,
            server_device_id: None,
            created_at: None,
            last_seen: None,
            accept_commands: false,
            read_sessions: false,
            accept_starts: false,
            accept_mono_create: false,
            created_monos: Vec::new(),
            accept_direct: false,
        };
        let flags = PolicyFlags::default();
        let has = |device: &Device, name: &str| {
            device_capabilities(&flags, device)
                .iter()
                .any(|cap| cap == name)
        };
        let web_control = row(DeviceKind::Web, Permission::Control);
        let web_read = row(DeviceKind::Web, Permission::Read);
        let phone = row(DeviceKind::Phone, Permission::Control);
        assert!(has(&web_control, "monoReset") && has(&web_control, "monoEmoji"));
        assert!(!has(&web_read, "monoReset") && has(&web_read, "monoEmoji"));
        assert!(!has(&phone, "monoReset") && !has(&phone, "monoEmoji"));
        assert!(has(&web_control, "monoDelete"));
        assert!(!has(&web_read, "monoDelete") && !has(&phone, "monoDelete"));
        assert!(has(&web_control, "visualControls") && has(&web_read, "visualControls"));
        assert!(!has(&phone, "visualControls"));
        // Answering a pending device is offered to every web device, never to a phone.
        assert!(has(&web_control, "deviceApproval") && has(&web_read, "deviceApproval"));
        assert!(!has(&phone, "deviceApproval"));
        // Browser settings and a Mono's Full access: a web device with Control reads, lowers and
        // raises them with the default flags (no desktop opt-in); a read-only device or a phone
        // is never told it can.
        for name in [
            "monoBrowser",
            "monoBrowserSetup",
            "monoBrowserProfiles",
            "monoFullAccess",
        ] {
            assert!(has(&web_control, name), "{name}");
            assert!(!has(&web_read, name) && !has(&phone, name), "{name}");
        }
    }

    /// Git push from a remote device is on by default (#316), for a fresh install and for a saved
    /// file without the key; a user who turned it off keeps it off.
    #[test]
    fn git_push_defaults_on_and_a_saved_off_stays_off() {
        assert!(PolicyFlags::default().remote_git_push);
        assert!(PolicySettings::default().flags.remote_git_push);
        assert_eq!(DEFAULT_FLAGS, PolicyFlags::default(), "the startup flags");
        let absent: PolicySettings = serde_json::from_str(r#"{"remoteCloudStart":true}"#).unwrap();
        assert!(absent.flags.remote_git_push && absent.flags.remote_cloud_start);
        let off: PolicySettings = serde_json::from_str(r#"{"remoteGitPush":false}"#).unwrap();
        assert!(!off.flags.remote_git_push);
        let saved = serde_json::to_string(&off).unwrap();
        assert!(saved.contains(r#""remoteGitPush":false"#), "{saved}");
        let back: PolicySettings = serde_json::from_str(&saved).unwrap();
        assert!(!back.flags.remote_git_push);
    }

    /// A settings file written while "Allow browser setup from the web" existed still reads, with
    /// every other toggle kept, and is saved without the retired key.
    #[test]
    fn a_file_with_the_retired_browser_setup_toggle_still_reads() {
        let old = r#"{"remoteGitPush":true,"remoteBrowserSetup":true,"showPushContent":false}"#;
        let read: PolicySettings = serde_json::from_str(old).unwrap();
        assert!(read.flags.remote_git_push && !read.flags.show_push_content);
        let saved = serde_json::to_string(&read).unwrap();
        assert!(!saved.contains("remoteBrowserSetup"), "{saved}");
    }

    /// Full access on a Mono's own chat: only a web device with Control, the warning confirmed and
    /// a passkey ticket (or the host's verified flag), and only for a Mono the device selected.
    /// Any other conversation stays refused for every device.
    #[test]
    fn full_access_on_a_mono_chat_needs_web_control_the_warning_and_a_ticket() {
        let flags = PolicyFlags::default();
        let web = ctx(DeviceKind::Web, Permission::Control);
        let call = |device: &DeviceContext, params: Value| {
            code(authorize_full(
                device,
                "session.configure",
                &params,
                &flags,
                true,
                false,
            ))
        };
        let full = |extra: Value| {
            let mut params = json!({"conversationId": "mono:m1", "runtimeMode": "full-access"});
            for (key, value) in extra.as_object().unwrap() {
                params[key] = value.clone();
            }
            params
        };
        assert_eq!(
            call(
                &web,
                full(json!({"confirmFullAccess": true, "ticket": "t"}))
            ),
            None
        );
        assert_eq!(
            call(
                &web,
                full(json!({"confirmFullAccess": true, "ticketVerified": true}))
            ),
            None
        );
        assert_eq!(
            call(&web, full(json!({"confirmFullAccess": true}))),
            Some(Code::FreshRequired)
        );
        assert_eq!(
            call(&web, full(json!({"ticket": "t"}))),
            Some(Code::Forbidden)
        );
        let read = ctx(DeviceKind::Web, Permission::Read);
        assert_eq!(
            call(
                &read,
                full(json!({"confirmFullAccess": true, "ticket": "t"}))
            ),
            Some(Code::ReadOnly)
        );
        for kind in [DeviceKind::Phone, DeviceKind::Peer] {
            let device = ctx(kind, Permission::Control);
            assert_eq!(
                call(
                    &device,
                    full(json!({"confirmFullAccess": true, "ticket": "t"}))
                ),
                Some(Code::Forbidden)
            );
        }
        let mut narrowed = web.clone();
        narrowed.monos = Some(vec!["m2".into()]);
        assert_eq!(
            call(
                &narrowed,
                full(json!({"confirmFullAccess": true, "ticket": "t"}))
            ),
            Some(Code::NotSelected)
        );
        for conversation in ["s1", "chief", "mono:"] {
            let params = json!({
                "conversationId": conversation,
                "runtimeMode": "full-access",
                "confirmFullAccess": true,
                "ticket": "t",
            });
            assert_eq!(call(&web, params), Some(Code::Forbidden), "{conversation}");
        }
        let start = json!({"monoId": "m1", "runtimeMode": "full-access", "confirmFullAccess": true, "ticket": "t"});
        assert_eq!(
            code(authorize_full(
                &web,
                "session.start",
                &start,
                &flags,
                true,
                false
            )),
            Some(Code::Forbidden)
        );
    }

    #[test]
    fn only_an_allowed_web_device_with_control_is_told_it_has_a_terminal() {
        let _guard = TEST_SETTINGS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let before = settings();
        let row = |id: &str, kind, permission| Device {
            id: id.into(),
            name: "Laptop".into(),
            fingerprint: "f".into(),
            push: None,
            kind,
            permission,
            projects: None,
            monos: None,
            server_device_id: None,
            created_at: None,
            last_seen: None,
            accept_commands: false,
            read_sessions: false,
            accept_starts: false,
            accept_mono_create: false,
            created_monos: Vec::new(),
            accept_direct: false,
        };
        let flags = PolicyFlags::default();
        let has = |device: &Device| {
            device_capabilities(&flags, device)
                .iter()
                .any(|name| name == "terminal")
        };
        set_terminal_allowed("cap-web", true);
        set_terminal_allowed("cap-read", true);
        set_terminal_allowed("cap-phone", true);
        assert!(has(&row("cap-web", DeviceKind::Web, Permission::Control)));
        assert!(!has(&row("cap-read", DeviceKind::Web, Permission::Read)));
        assert!(!has(&row(
            "cap-phone",
            DeviceKind::Phone,
            Permission::Control
        )));
        assert!(!has(&row("cap-off", DeviceKind::Web, Permission::Control)));
        // The desktop's own list never carries it.
        assert!(!capabilities(&flags).iter().any(|name| name == "terminal"));
        install_settings(before);
    }

    // ---- Peer desktops ----

    fn peer_row(permission: Permission, accept: bool) -> Device {
        Device {
            id: "peer-row".into(),
            name: "Studio".into(),
            fingerprint: "ab12".into(),
            push: None,
            kind: DeviceKind::Peer,
            permission,
            projects: Some(vec!["p1".into()]),
            monos: Some(vec!["m1".into()]),
            server_device_id: Some("peer-1".into()),
            created_at: None,
            last_seen: None,
            accept_commands: accept,
            read_sessions: false,
            accept_starts: accept,
            accept_mono_create: false,
            created_monos: Vec::new(),
            accept_direct: false,
        }
    }

    const PEER_ON: PeerFlags = PeerFlags {
        enabled: true,
        accept_peer_commands: true,
        accept_peer_starts: true,
        accept_peer_direct: true,
    };

    #[test]
    fn a_peer_device_kind_is_written_lowercase() {
        assert_eq!(
            serde_json::to_value(DeviceKind::Peer).unwrap(),
            json!("peer")
        );
        assert_eq!(
            serde_json::from_value::<DeviceKind>(json!("peer")).unwrap(),
            DeviceKind::Peer
        );
    }

    #[test]
    fn a_peer_context_needs_both_selections() {
        let list = Some(vec!["x".to_owned()]);
        assert!(DeviceContext::peer("d", Permission::Read, None, None).is_none());
        assert!(DeviceContext::peer("d", Permission::Read, list.clone(), None).is_none());
        assert!(DeviceContext::peer("d", Permission::Read, None, list.clone()).is_none());
        let context = DeviceContext::peer("d", Permission::Control, list.clone(), Some(vec![]))
            .expect("explicit selections, even an empty one");
        assert_eq!(context.kind, DeviceKind::Peer);
        assert_eq!(context.projects, list);
        assert_eq!(context.monos, Some(vec![]));
        assert!(peer_visible(&context));
        // A literal peer context with a missing selection is not visible either.
        let mut literal = context.clone();
        literal.monos = None;
        assert!(!peer_visible(&literal));
        // Phones and browsers are never peers.
        assert!(!peer_visible(&ctx(DeviceKind::Web, Permission::Control)));
    }

    #[test]
    fn the_peer_table_is_separate_from_the_browser_table() {
        let names: Vec<&str> = PEER_METHODS.iter().map(|e| e.name).collect();
        assert_eq!(
            names,
            [
                "peer.hello",
                "peer.roster",
                "peer.status",
                "peer.command.send",
                "peer.command.status",
                "peer.readSession",
                "peer.start",
                "peer.direct.send"
            ]
        );
        for entry in PEER_METHODS {
            assert!(
                super::entry(entry.name).is_none(),
                "{} is also in METHODS",
                entry.name
            );
            assert_eq!(peer_entry(entry.name).unwrap().name, entry.name);
        }
        assert_eq!(
            peer_entry("peer.command.send").unwrap().class,
            Class::Control
        );
        assert_eq!(peer_entry("peer.start").unwrap().class, Class::Control);
        assert_eq!(
            peer_entry("peer.direct.send").unwrap().class,
            Class::Control
        );
        for read in [
            "peer.hello",
            "peer.roster",
            "peer.status",
            "peer.command.status",
            "peer.readSession",
        ] {
            assert_eq!(peer_entry(read).unwrap().class, Class::Read, "{read}");
        }
        assert!(peer_entry("workspace.list").is_none());
        // No browser or phone may call a peer method: it is not in the table they use.
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            for entry in PEER_METHODS {
                assert_eq!(
                    call(&ctx(kind, Permission::Control), entry.name, json!({}), &ON),
                    Some(Code::Unsupported),
                    "{kind:?} {}",
                    entry.name
                );
            }
        }
    }

    #[test]
    fn a_peer_can_call_no_method_of_the_browser_table_and_never_a_chief_method() {
        let mut checked = 0;
        for permission in [Permission::Read, Permission::Control] {
            for (projects, monos) in [
                (Some(vec!["p1".to_owned()]), Some(vec!["m1".to_owned()])),
                (Some(vec![]), Some(vec![])),
                // A literal context with no selection, as a bug elsewhere might build it.
                (None, None),
            ] {
                let peer = DeviceContext {
                    id: "peer-1".into(),
                    kind: DeviceKind::Peer,
                    permission,
                    projects,
                    monos,
                };
                for entry in METHODS {
                    for params in [
                        json!({}),
                        json!({"conversationId": "chief"}),
                        json!({"monoId": "m1", "projectId": "p1"}),
                    ] {
                        let denied = authorize_with(&peer, entry.name, &params, &ON, true);
                        assert_eq!(
                            denied.err().map(|d| d.code),
                            Some(Code::Forbidden),
                            "{} {permission:?}",
                            entry.name
                        );
                        checked += 1;
                    }
                }
                assert!(!chief_visible(&peer));
            }
        }
        assert!(checked > 100);
        assert!(METHODS.iter().any(|e| e.name.starts_with("chief.")));
    }

    #[test]
    fn chief_machines_is_a_read_that_a_peer_never_reaches() {
        let entry = entry("chief.machines").unwrap();
        assert_eq!(
            (entry.class, entry.transport),
            (Class::Read, Transport::App)
        );
        assert!(!PEER_METHODS.iter().any(|e| e.name == "chief.machines"));
        for permission in [Permission::Read, Permission::Control] {
            let peer = DeviceContext {
                id: "peer-1".into(),
                kind: DeviceKind::Peer,
                permission,
                projects: None,
                monos: None,
            };
            assert_eq!(
                call(&peer, "chief.machines", json!({}), &ON),
                Some(Code::Forbidden)
            );
        }
    }

    #[test]
    fn a_peer_is_served_only_the_peer_methods_and_only_with_the_feature_on() {
        let mut row = peer_row(Permission::Control, true);
        row.read_sessions = true;
        row.accept_direct = true;
        for entry in PEER_METHODS {
            assert!(
                authorize_peer(&row, entry.name, &json!({}), &PEER_ON).is_ok(),
                "{}",
                entry.name
            );
            let off = PeerFlags {
                enabled: false,
                accept_peer_commands: true,
                accept_peer_starts: false,
                accept_peer_direct: false,
            };
            assert_eq!(
                authorize_peer(&row, entry.name, &json!({}), &off)
                    .unwrap_err()
                    .code,
                Code::Disabled
            );
        }
        // Every method of the browser table, `chief.*` included, is refused to a peer.
        for entry in METHODS {
            assert_eq!(
                authorize_peer(&row, entry.name, &json!({}), &PEER_ON)
                    .unwrap_err()
                    .code,
                Code::Forbidden,
                "{}",
                entry.name
            );
        }
        assert_eq!(
            authorize_peer(&row, "nothing.here", &json!({}), &PEER_ON)
                .unwrap_err()
                .code,
            Code::Forbidden
        );
        // A browser row never passes the peer door.
        let mut web = row.clone();
        web.kind = DeviceKind::Web;
        assert_eq!(
            authorize_peer(&web, "peer.roster", &json!({}), &PEER_ON)
                .unwrap_err()
                .code,
            Code::Forbidden
        );
    }

    #[test]
    fn a_peer_row_without_selections_is_refused_and_a_call_outside_them_is_not_selected() {
        let mut row = peer_row(Permission::Control, true);
        row.projects = None;
        assert_eq!(
            authorize_peer(&row, "peer.roster", &json!({}), &PEER_ON)
                .unwrap_err()
                .code,
            Code::NotSelected
        );
        let mut row = peer_row(Permission::Control, true);
        row.monos = None;
        assert_eq!(
            authorize_peer(&row, "peer.roster", &json!({}), &PEER_ON)
                .unwrap_err()
                .code,
            Code::NotSelected
        );
        let row = peer_row(Permission::Control, true);
        assert!(authorize_peer(
            &row,
            "peer.status",
            &json!({"monoId": "m1", "project": "p1"}),
            &PEER_ON
        )
        .is_ok());
        for params in [
            json!({"monoId": "other"}),
            json!({"project": "other"}),
            json!({"projectId": "other"}),
        ] {
            assert_eq!(
                authorize_peer(&row, "peer.status", &params, &PEER_ON)
                    .unwrap_err()
                    .code,
                Code::NotSelected,
                "{params}"
            );
        }
    }

    #[test]
    fn a_read_peer_is_refused_the_command_method_whatever_the_toggles_say() {
        let mut read = peer_row(Permission::Read, true);
        read.read_sessions = true;
        assert_eq!(
            authorize_peer(&read, "peer.command.send", &json!({}), &PEER_ON)
                .unwrap_err()
                .code,
            Code::ReadOnly
        );
        assert_eq!(
            authorize_peer(&read, "peer.start", &json!({}), &PEER_ON)
                .unwrap_err()
                .code,
            Code::ReadOnly
        );
        for method in [
            "peer.hello",
            "peer.roster",
            "peer.status",
            "peer.command.status",
            "peer.readSession",
        ] {
            assert!(
                authorize_peer(&read, method, &json!({}), &PEER_ON).is_ok(),
                "{method}"
            );
        }
    }

    #[test]
    fn the_peer_command_rule_is_control_and_the_executor_toggle_and_the_row_flag() {
        for permission in [Permission::Read, Permission::Control] {
            for toggle in [false, true] {
                for row_flag in [false, true] {
                    let flags = PeerFlags {
                        enabled: true,
                        accept_peer_commands: toggle,
                        accept_peer_starts: false,
                        accept_peer_direct: false,
                    };
                    let result = peer_command_allowed(&peer_row(permission, row_flag), &flags);
                    let expected = match (permission, toggle && row_flag) {
                        (Permission::Read, _) => Some(Code::ReadOnly),
                        (Permission::Control, false) => Some(Code::Disabled),
                        (Permission::Control, true) => None,
                    };
                    assert_eq!(
                        code(result),
                        expected,
                        "{permission:?} toggle={toggle} row={row_flag}"
                    );
                }
            }
        }
        // Not a peer row: never.
        let mut phone = peer_row(Permission::Control, true);
        phone.kind = DeviceKind::Phone;
        assert_eq!(
            code(peer_command_allowed(&phone, &PEER_ON)),
            Some(Code::Forbidden)
        );
        // The defaults are off.
        assert_eq!(
            PeerFlags::default(),
            PeerFlags {
                enabled: false,
                accept_peer_commands: false,
                accept_peer_starts: false,
                accept_peer_direct: false
            }
        );
    }

    fn start_row(permission: Permission, starts: bool, create: bool) -> Device {
        let mut row = peer_row(permission, false);
        row.accept_starts = starts;
        row.accept_mono_create = create;
        row
    }

    #[test]
    fn the_peer_start_rule_is_control_and_the_executor_switch_and_the_row_flag() {
        for kind in [DeviceKind::Phone, DeviceKind::Web, DeviceKind::Peer] {
            for permission in [Permission::Read, Permission::Control] {
                for master in [false, true] {
                    for starts in [false, true] {
                        for create in [false, true] {
                            let mut row = start_row(permission, starts, create);
                            row.kind = kind;
                            let flags = PeerFlags {
                                enabled: true,
                                accept_peer_commands: false,
                                accept_peer_starts: master,
                                accept_peer_direct: false,
                            };
                            let label = format!(
                                "{kind:?} {permission:?} master={master} starts={starts} create={create}"
                            );
                            let start = code(peer_start_allowed(&row, &flags));
                            let make = code(peer_mono_create_allowed(&row, &flags));
                            let (start_want, make_want) = match (kind, permission) {
                                (DeviceKind::Peer, Permission::Control) => {
                                    let start_ok = master && starts;
                                    (
                                        (!start_ok).then_some(Code::Disabled),
                                        (!(start_ok && create)).then_some(Code::Disabled),
                                    )
                                }
                                (DeviceKind::Peer, Permission::Read) => {
                                    (Some(Code::ReadOnly), Some(Code::ReadOnly))
                                }
                                _ => (Some(Code::Forbidden), Some(Code::Forbidden)),
                            };
                            assert_eq!(start, start_want, "{label}");
                            assert_eq!(make, make_want, "{label}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_start_works_with_commands_off_and_a_command_works_with_starts_off() {
        let starts_only = PeerFlags {
            enabled: true,
            accept_peer_commands: false,
            accept_peer_starts: true,
            accept_peer_direct: false,
        };
        let mut row = start_row(Permission::Control, true, false);
        row.accept_commands = false;
        assert!(authorize_peer(&row, "peer.start", &json!({}), &starts_only).is_ok());
        assert_eq!(
            authorize_peer(&row, "peer.command.send", &json!({}), &starts_only)
                .unwrap_err()
                .code,
            Code::Disabled
        );
        let commands_only = PeerFlags {
            enabled: true,
            accept_peer_commands: true,
            accept_peer_starts: false,
            accept_peer_direct: false,
        };
        let mut row = start_row(Permission::Control, false, false);
        row.accept_commands = true;
        assert!(authorize_peer(&row, "peer.command.send", &json!({}), &commands_only).is_ok());
        assert_eq!(
            authorize_peer(&row, "peer.start", &json!({}), &commands_only)
                .unwrap_err()
                .code,
            Code::Disabled
        );
        // The row flag alone is not enough either, and neither is the master switch alone.
        let both = PeerFlags {
            enabled: true,
            accept_peer_commands: true,
            accept_peer_starts: true,
            accept_peer_direct: false,
        };
        assert_eq!(
            authorize_peer(&row, "peer.start", &json!({}), &both)
                .unwrap_err()
                .code,
            Code::Disabled
        );
    }

    #[test]
    fn a_start_names_its_project_and_mono_inside_the_selection() {
        let row = start_row(Permission::Control, true, true);
        assert!(authorize_peer(
            &row,
            "peer.start",
            &json!({"project": "p1", "monoId": "m1"}),
            &PEER_ON
        )
        .is_ok());
        for params in [json!({"project": "other"}), json!({"monoId": "other"})] {
            assert_eq!(
                authorize_peer(&row, "peer.start", &params, &PEER_ON)
                    .unwrap_err()
                    .code,
                Code::NotSelected,
                "{params}"
            );
        }
    }

    #[test]
    fn a_device_row_keeps_the_start_flags_and_created_monos_off_the_file_until_set() {
        let row = peer_row(Permission::Control, false);
        let text = serde_json::to_value(&row).unwrap();
        for key in ["acceptStarts", "acceptMonoCreate", "createdMonos"] {
            assert!(text.get(key).is_none(), "{key}");
        }
        let mut on = start_row(Permission::Control, true, true);
        on.created_monos = vec!["m9".into()];
        let value = serde_json::to_value(&on).unwrap();
        assert_eq!(value["acceptStarts"], true);
        assert_eq!(value["acceptMonoCreate"], true);
        assert_eq!(value["createdMonos"], json!(["m9"]));
        let back: Device = serde_json::from_value(value).unwrap();
        assert_eq!(back, on);
        // A row an older build wrote reads as off.
        let old: Device = serde_json::from_value(text).unwrap();
        assert!(!old.accept_starts && !old.accept_mono_create && old.created_monos.is_empty());
        assert!(!PeerFlags::default().accept_peer_starts);
    }

    fn direct_row(permission: Permission, direct: bool) -> Device {
        let mut row = peer_row(permission, false);
        row.accept_direct = direct;
        row
    }

    #[test]
    fn the_peer_direct_rule_is_control_and_the_executor_switch_and_the_row_flag() {
        for kind in [DeviceKind::Phone, DeviceKind::Web, DeviceKind::Peer] {
            for permission in [Permission::Read, Permission::Control] {
                for master in [false, true] {
                    for row_flag in [false, true] {
                        let mut row = direct_row(permission, row_flag);
                        row.kind = kind;
                        let flags = PeerFlags {
                            enabled: true,
                            accept_peer_commands: true,
                            accept_peer_starts: true,
                            accept_peer_direct: master,
                        };
                        let got = code(peer_direct_allowed(&row, &flags));
                        let want = match (kind, permission) {
                            (DeviceKind::Peer, Permission::Control) => {
                                (!(master && row_flag)).then_some(Code::Disabled)
                            }
                            (DeviceKind::Peer, Permission::Read) => Some(Code::ReadOnly),
                            _ => Some(Code::Forbidden),
                        };
                        assert_eq!(
                            got, want,
                            "{kind:?} {permission:?} master={master} row={row_flag}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_direct_send_is_independent_of_commands_and_starts_in_both_directions() {
        let direct_only = PeerFlags {
            enabled: true,
            accept_peer_commands: false,
            accept_peer_starts: false,
            accept_peer_direct: true,
        };
        let mut row = direct_row(Permission::Control, true);
        row.accept_commands = false;
        row.accept_starts = false;
        assert!(authorize_peer(&row, "peer.direct.send", &json!({}), &direct_only).is_ok());
        for other in ["peer.command.send", "peer.start"] {
            assert_eq!(
                authorize_peer(&row, other, &json!({}), &direct_only)
                    .unwrap_err()
                    .code,
                Code::Disabled,
                "{other}"
            );
        }
        // Commands and starts fully on, direct off: the direct method is still refused.
        let mut row = direct_row(Permission::Control, false);
        row.accept_commands = true;
        row.accept_starts = true;
        let no_direct = PeerFlags {
            enabled: true,
            accept_peer_commands: true,
            accept_peer_starts: true,
            accept_peer_direct: false,
        };
        assert!(authorize_peer(&row, "peer.command.send", &json!({}), &no_direct).is_ok());
        assert!(authorize_peer(&row, "peer.start", &json!({}), &no_direct).is_ok());
        assert_eq!(
            authorize_peer(&row, "peer.direct.send", &json!({}), &no_direct)
                .unwrap_err()
                .code,
            Code::Disabled
        );
        // The row flag alone, or the master switch alone, is not enough.
        let row_only = direct_row(Permission::Control, true);
        assert_eq!(
            authorize_peer(&row_only, "peer.direct.send", &json!({}), &no_direct)
                .unwrap_err()
                .code,
            Code::Disabled
        );
        assert_eq!(
            authorize_peer(&row, "peer.direct.send", &json!({}), &direct_only)
                .unwrap_err()
                .code,
            Code::Disabled
        );
        // A read-only peer is refused whatever the switches say, and the feature switch gates all.
        let read = direct_row(Permission::Read, true);
        let all_on = PeerFlags {
            enabled: true,
            accept_peer_commands: true,
            accept_peer_starts: true,
            accept_peer_direct: true,
        };
        assert_eq!(
            authorize_peer(&read, "peer.direct.send", &json!({}), &all_on)
                .unwrap_err()
                .code,
            Code::ReadOnly
        );
        let off = PeerFlags {
            enabled: false,
            ..all_on
        };
        assert_eq!(
            authorize_peer(
                &direct_row(Permission::Control, true),
                "peer.direct.send",
                &json!({}),
                &off
            )
            .unwrap_err()
            .code,
            Code::Disabled
        );
    }

    #[test]
    fn phones_and_browsers_never_reach_the_direct_method() {
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            assert_eq!(
                call(
                    &ctx(kind, Permission::Control),
                    "peer.direct.send",
                    json!({}),
                    &ON
                ),
                Some(Code::Unsupported),
                "{kind:?}"
            );
        }
        let mut phone = direct_row(Permission::Control, true);
        phone.kind = DeviceKind::Phone;
        let all_on = PeerFlags {
            enabled: true,
            accept_peer_commands: true,
            accept_peer_starts: true,
            accept_peer_direct: true,
        };
        assert_eq!(
            authorize_peer(&phone, "peer.direct.send", &json!({}), &all_on)
                .unwrap_err()
                .code,
            Code::Forbidden
        );
    }

    #[test]
    fn a_device_row_keeps_accept_direct_off_the_file_until_set() {
        let row = peer_row(Permission::Control, false);
        let text = serde_json::to_value(&row).unwrap();
        assert!(text.get("acceptDirect").is_none());
        let on = direct_row(Permission::Control, true);
        let value = serde_json::to_value(&on).unwrap();
        assert_eq!(value["acceptDirect"], true);
        let back: Device = serde_json::from_value(value).unwrap();
        assert_eq!(back, on);
        // A row or a flags document an older build wrote reads as off.
        let old: Device = serde_json::from_value(text).unwrap();
        assert!(!old.accept_direct);
        let flags: PeerFlags = serde_json::from_value(json!({"enabled": true})).unwrap();
        assert!(!flags.accept_peer_direct && !PeerFlags::default().accept_peer_direct);
    }

    #[test]
    fn a_device_row_keeps_accept_commands_off_the_file_until_it_is_on() {
        let row = peer_row(Permission::Control, false);
        let text = serde_json::to_value(&row).unwrap();
        assert!(text.get("acceptCommands").is_none());
        assert_eq!(text["kind"], "peer");
        let on = serde_json::to_value(peer_row(Permission::Control, true)).unwrap();
        assert_eq!(on["acceptCommands"], true);
        let back: Device = serde_json::from_value(on).unwrap();
        assert!(back.accept_commands);
        // A row an older build wrote has no field and reads as off.
        let old: Device = serde_json::from_value(text).unwrap();
        assert!(!old.accept_commands);
    }

    #[test]
    fn peer_read_session_needs_the_row_grant_for_read_and_control_alike() {
        for permission in [Permission::Read, Permission::Control] {
            let mut row = peer_row(permission, true);
            let off = authorize_peer(&row, "peer.readSession", &json!({"sessionId": 7}), &PEER_ON)
                .unwrap_err();
            assert_eq!(off.code, Code::Disabled, "{permission:?}");
            assert_eq!(off.error, READ_SESSIONS_OFF);
            // The other peer methods stay open without the grant.
            assert!(authorize_peer(&row, "peer.status", &json!({}), &PEER_ON).is_ok());
            row.read_sessions = true;
            assert!(
                authorize_peer(&row, "peer.readSession", &json!({"sessionId": 7}), &PEER_ON)
                    .is_ok(),
                "{permission:?}"
            );
            // The executor's feature switch still wins over the grant.
            let off_flags = PeerFlags {
                enabled: false,
                accept_peer_commands: true,
                ..Default::default()
            };
            assert_eq!(
                authorize_peer(&row, "peer.readSession", &json!({}), &off_flags)
                    .unwrap_err()
                    .code,
                Code::Disabled
            );
            // A named Mono outside the selection is still refused.
            assert_eq!(
                authorize_peer(&row, "peer.readSession", &json!({"monoId": "zz"}), &PEER_ON)
                    .unwrap_err()
                    .code,
                Code::NotSelected
            );
        }
        // The grant text differs from the selection refusal.
        assert_ne!(READ_SESSIONS_OFF, Code::NotSelected.message());
        // The grant on a non-peer row is never honoured.
        let mut web = peer_row(Permission::Control, true);
        web.kind = DeviceKind::Web;
        web.read_sessions = true;
        assert_eq!(
            peer_read_sessions_allowed(&web).unwrap_err().code,
            Code::Forbidden
        );
        assert!(peer_capabilities(&web).is_empty());
    }

    #[test]
    fn a_peer_row_advertises_the_read_sessions_capability_only_with_the_grant() {
        let mut row = peer_row(Permission::Read, false);
        assert!(peer_capabilities(&row).is_empty());
        row.read_sessions = true;
        assert_eq!(peer_capabilities(&row), vec!["readSessions"]);
    }

    #[test]
    fn a_device_row_keeps_read_sessions_off_the_file_until_it_is_on_and_old_rows_read_as_off() {
        let off = serde_json::to_value(peer_row(Permission::Read, false)).unwrap();
        assert!(off.get("readSessions").is_none());
        let mut row = peer_row(Permission::Read, false);
        row.read_sessions = true;
        let on = serde_json::to_value(&row).unwrap();
        assert_eq!(on["readSessions"], true);
        let back: Device = serde_json::from_value(on).unwrap();
        assert!(back.read_sessions);
        // A row an older build wrote has no field and reads as off.
        let old: Device = serde_json::from_value(off).unwrap();
        assert!(!old.read_sessions);
    }

    #[test]
    fn the_chief_rules_for_phones_and_browsers_are_unchanged_by_the_peer_kind() {
        for kind in [DeviceKind::Phone, DeviceKind::Web] {
            let all = ctx(kind, Permission::Control);
            assert!(chief_visible(&all));
            let mut narrowed = all.clone();
            narrowed.projects = Some(vec![]);
            assert!(!chief_visible(&narrowed));
            assert_eq!(code(chief_send_allowed(&all, false)), Some(Code::Disabled));
            assert_eq!(code(chief_send_allowed(&all, true)), None);
        }
    }
}
