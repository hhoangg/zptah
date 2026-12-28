//! A paired phone controls the workspace through the app that owns it. The
//! host pairs devices, serves the link and checks every request; the app
//! answers them from its own state. No arbitrary app commands are exposed.
use super::audit::{self, AuditEvent, Outcome, Transport};
use super::catalog::{merged_sessions, recent_mono_sessions, recent_sessions, session_page};
use super::cloud_policy;
use super::folders;
use super::identity_store::{self, IdentityKeychain, SystemKeychain};
use super::peer_access::{self, PeerDenylist};
use super::policy::{self, DeviceContext, DeviceKind, PeerFlags, Permission};
use super::terminal;
use super::web_link::{desktop_api, LinkCommand, PairPoll, PairTicket, PermissionRequest};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use monocode_mobile_link::{now, Address, Failure, Gate, Identity, WatchSink, PORT, VERSION};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::Duration,
};
use terminal::TicketCheck;
use terminal_host::{catalog_project_name, terminal_rights};
use tokio::sync::oneshot;
use zeroize::Zeroizing;

mod peer_host;
mod terminal_host;

pub use peer_host::{PeerCall, PeerStartGrant, PeerStatus, PendingPeer};

/// Methods the host answers itself (the `match` in `call_from`, pairing and
/// the watch). Every one needs a class in `policy::METHODS`; `authorize`
/// refuses a method with none, and a test walks this list.
pub(super) const HOST_METHODS: &[&str] = &[
    "device.enroll",
    "device.leave",
    "workspace.list",
    "sessions.list",
    "device.push",
    "device.selection",
    "device.confirm",
    "device.deny",
    "conversation.watch",
    "terminal.open",
    "terminal.read",
    "terminal.write",
    "terminal.resize",
    "terminal.close",
];

/// Methods the app answers. Pairing, leaving and the catalog are the host's.
pub(super) const APP_METHODS: &[&str] = &[
    "conversation.read",
    "conversation.older",
    "conversation.attachment",
    "models.list",
    "commands.list",
    "commands.run",
    "accounts.usage",
    "host.health",
    "session.configure",
    "project.changes",
    "project.worktrees",
    "project.files",
    "project.file",
    "project.search",
    "project.fileHighlight",
    "chat.mentionedFile",
    "file.prepare",
    "project.git",
    "project.gitAction",
    "session.start",
    "conversation.send",
    "conversation.waitingEdit",
    "conversation.waitingRemove",
    "conversation.waitingSend",
    "session.resumeUsage",
    "session.resumeUsageAtReset",
    "session.answerQuestion",
    "session.keepQuestionOpen",
    "session.cancel",
    "session.rename",
    "session.delete",
    "session.archive",
    "sessions.handoff",
    "folder.create",
    "folder.rename",
    "folder.move",
    "folder.delete",
    "visual.dispatch",
    "mono.document",
    "mono.profile",
    "mono.update",
    "mono.reset",
    "mono.delete",
    "mono.create",
    "mono.file",
    "mono.board",
    "mono.boardUpdate",
    "mono.actionLog",
    "mono.runAction",
    "mono.emoji",
    "mono.saveFile",
    "mono.browserApprovals",
    "mono.answerBrowserApproval",
    "mono.browserSettings",
    "mono.browserUpdate",
    "vault.list",
    "vault.add",
    "vault.update",
    "vault.remove",
    "vault.reveal",
    "chief.profile",
    "chief.proposals",
    "chief.machines",
    "chief.proposal.send",
    "chief.proposal.edit",
    "chief.proposal.cancel",
    "chief.update",
    "session.answerApproval",
    "cloud.instances",
    "cloud.stop",
    "cloud.resume",
    "cloud.startOptions",
    "cloud.retryStart",
    "cloud.keepRunning",
    "cloud.moveToCloud",
    "cloud.moveToLocal",
    "cloud.cancelMove",
    "desktop.updateStatus",
    "desktop.update",
    "cloudSettings.get",
    "cloudSettings.update",
    "cloudSettings.removePlan",
    "cloudSettings.removeAccount",
    "workflows.list",
    "workflows.runs",
];
/// Under the phone's own wait, so it hears why rather than timing out. The web client gives up after 35 s counted from
/// its own send, and the relay and the host's queue take part of that, so the host answers (a result or a clear error)
/// well before.
/// The app's own waits (a slow Git action answering `pending`) must end clearly before this one.
pub const REPLY_WAIT: Duration = Duration::from_secs(20);
/// `file.prepare` hashes the file and uploads it before it answers (the upload alone may take 4 minutes), so it waits longer.
const LONG_REPLY_WAIT: Duration = Duration::from_secs(5 * 60 + 30);
/// `file.prepare` calls one device may have in flight, and all devices together. They are outside [`MAX_PENDING`]: a
/// call that waits minutes for an upload must not take the slots every other method of every device needs.
const MAX_PREPARES_PER_DEVICE: usize = 3;
const MAX_PREPARES_TOTAL: usize = 6;

static PREPARES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, usize>>> =
    std::sync::LazyLock::new(Default::default);

/// The longest a `file.prepare` place may be held. The app's own worst case is about 5.5 minutes (hash, up to 60 seconds
/// waiting for a same-content upload, an upload of at most 4 minutes), which is [`LONG_REPLY_WAIT`]; the place is only
/// taken back after twice that, so no honest work loses it. It exists because the place lives as long as the app's
/// request: an app thread that hangs for good would otherwise keep it until restart, and the 6 places of the whole desktop
/// would block every device.
const PREPARE_WATCHDOG: Duration = Duration::from_secs(2 * (5 * 60 + 30));

/// What a place is: its device, and whether it still counts. Releasing is once only, so the watchdog and the drop of the
/// place never take it back twice (a second release would free the place of a later call).
struct SlotState {
    device: String,
    held: std::sync::atomic::AtomicBool,
}

impl SlotState {
    fn release(&self) -> bool {
        if !self.held.swap(false, Ordering::SeqCst) {
            return false;
        }
        let mut flying = PREPARES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = flying.get_mut(&self.device) {
            *count -= 1;
            if *count == 0 {
                flying.remove(&self.device);
            }
        }
        true
    }
}

/// One in-flight `file.prepare` of a device; released on drop, or by [`PrepareSlot::watch`] when it is held too long.
pub(crate) struct PrepareSlot {
    state: Arc<SlotState>,
    watchdog: Option<tokio::task::JoinHandle<()>>,
}

impl PrepareSlot {
    /// A slot, or `None` when the device (or the desktop) already has the most it may.
    pub(crate) fn take(device: &str) -> Option<Self> {
        let mut flying = PREPARES.lock().unwrap_or_else(|e| e.into_inner());
        let total: usize = flying.values().sum();
        let mine = flying.get(device).copied().unwrap_or(0);
        if mine >= MAX_PREPARES_PER_DEVICE || total >= MAX_PREPARES_TOTAL {
            return None;
        }
        *flying.entry(device.to_owned()).or_default() += 1;
        Some(Self {
            state: Arc::new(SlotState {
                device: device.to_owned(),
                held: std::sync::atomic::AtomicBool::new(true),
            }),
            watchdog: None,
        })
    }

    /// Takes the place back after `after` if it is still held (a hung app thread). A no-op outside a runtime.
    fn watch(mut self, after: Duration) -> Self {
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let state = self.state.clone();
            self.watchdog = Some(runtime.spawn(async move {
                tokio::time::sleep(after).await;
                if state.release() {
                    eprintln!(
                        "mobile host: a file.prepare place of {} was held for {}s and was taken back",
                        state.device,
                        after.as_secs()
                    );
                }
            }));
        }
        self
    }
}

impl Drop for PrepareSlot {
    fn drop(&mut self) {
        self.state.release();
        if let Some(watchdog) = self.watchdog.take() {
            watchdog.abort();
        }
    }
}

/// What a caller hears when the app has not answered in time. A `conversation.send` may still be delivered
/// when the app catches up, so it is told so instead of a bare "did not answer", under the code the web
/// already shows as "try again in a moment".
fn reply_timeout(method: &str) -> Failure {
    if method == "conversation.send" {
        Failure::coded(
            policy::Code::Busy.as_str(),
            "The desktop is busy and has not confirmed this message yet. It may still arrive; check the conversation before sending it again.",
        )
    } else {
        Failure::from("Desktop did not answer")
    }
}

fn reply_wait(method: &str) -> Duration {
    if method == "file.prepare" {
        LONG_REPLY_WAIT
    } else {
        REPLY_WAIT
    }
}
const MAX_PENDING: usize = 16;
/// Reads (every method [`is_write`] refuses) may hold this many of the [`MAX_PENDING`] slots together, so the rest
/// stay free for the user's own actions: a burst of cheap reads must never make `conversation.send` busy.
const MAX_PENDING_READS: usize = 12;
/// Reads one device may have in flight, so a single tab cannot fill [`MAX_PENDING_READS`].
const MAX_READS_PER_DEVICE: usize = 8;
/// Whether a call is a user action: it only counts against [`MAX_PENDING`], never against the read budget.
///
/// Derived from the permission table, so a method added there can never be forgotten here: every app method whose class
/// is not `Read` (or `UnsupportedWeb`) is a write. Two exceptions follow the call, not the table: `accounts.usage` is a
/// poll (a read) until it carries `refresh: true`, the user's own Refresh. `visual.dispatch` is a `Read` in the table
/// (it runs in the device's own sandbox and changes nothing on the desktop), so it is a read here too.
fn is_write(method: &str, params: &Value) -> bool {
    let Some(entry) = policy::entry(method) else {
        return false;
    };
    match entry.class {
        policy::Class::Read | policy::Class::UnsupportedWeb => false,
        policy::Class::Param if method == "accounts.usage" => params["refresh"] == true,
        policy::Class::Param
        | policy::Class::Control
        | policy::Class::Terminal
        | policy::Class::Denied => true,
    }
}

/// One slot of [`MAX_PENDING`], held while a call waits for the app. Released on drop, so a call whose task is aborted
/// (a tab closed, the link dropped) frees it like one that finished.
struct PendingSlot(Arc<AtomicUsize>);

impl PendingSlot {
    fn take(pending: &Arc<AtomicUsize>) -> Option<Self> {
        if pending.fetch_add(1, Ordering::SeqCst) >= MAX_PENDING {
            pending.fetch_sub(1, Ordering::SeqCst);
            return None;
        }
        Some(Self(pending.clone()))
    }
}

impl Drop for PendingSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// One read in flight: counts against the read budget and its device's cap until dropped.
struct ReadSlot {
    total: Arc<AtomicUsize>,
    devices: Arc<Mutex<HashMap<String, usize>>>,
    device: String,
}

impl ReadSlot {
    fn take(
        total: &Arc<AtomicUsize>,
        devices: &Arc<Mutex<HashMap<String, usize>>>,
        device: &str,
    ) -> Option<Self> {
        let mut map = devices.lock().unwrap_or_else(|e| e.into_inner());
        if map.get(device).copied().unwrap_or(0) >= MAX_READS_PER_DEVICE
            || total.load(Ordering::SeqCst) >= MAX_PENDING_READS
        {
            return None;
        }
        *map.entry(device.to_string()).or_insert(0) += 1;
        total.fetch_add(1, Ordering::SeqCst);
        Some(Self {
            total: total.clone(),
            devices: devices.clone(),
            device: device.to_string(),
        })
    }
}

impl Drop for ReadSlot {
    fn drop(&mut self) {
        let mut map = self.devices.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(count) = map.get_mut(&self.device) {
            *count -= 1;
            if *count == 0 {
                map.remove(&self.device);
            }
        }
        self.total.fetch_sub(1, Ordering::SeqCst);
    }
}
const MAX_WATCHES_PER_DEVICE: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub fingerprint: String,
    /// Where the phone is notified while its app is closed, once it asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<PushRegistration>,
    /// A QUIC phone (every row an earlier version wrote) or a web device.
    #[serde(default = "phone_kind", skip_serializing_if = "is_phone_kind")]
    pub kind: DeviceKind,
    #[serde(default = "control_permission", skip_serializing_if = "is_control")]
    pub permission: Permission,
    /// The projects the device may see; `None` means all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects: Option<Vec<String>>,
    /// The Monos the device may see; `None` means all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monos: Option<Vec<String>>,
    /// The relay's id for a web device. Phones have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_device_id: Option<String>,
    /// Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<u64>,
    /// Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<u64>,
    /// A peer desktop with `control` may send commands only while this is on (the executor's
    /// "Accept commands" switch for that row). Off by default; meaningless for other kinds.
    #[serde(default, skip_serializing_if = "is_false")]
    pub accept_commands: bool,
    /// A peer desktop may read the text of recent exchanges of the sessions it can see
    /// (`peer.readSession`) only while this is on. Off by default, written only by the
    /// executor's owner (Settings "Allow session reads"), never by the server or the primary.
    /// A row an older build wrote has no field and reads as off. Meaningless for other kinds.
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_sessions: bool,
    /// A peer desktop with `control` may start new work only while this is on (the executor's
    /// "Accept session starts" switch for that row). Off by default, independent of
    /// `accept_commands`; meaningless for other kinds.
    #[serde(default, skip_serializing_if = "is_false")]
    pub accept_starts: bool,
    /// A peer that may start work may also have a Mono created for it, only while this is on.
    /// Needs `accept_starts`; off by default.
    #[serde(default, skip_serializing_if = "is_false")]
    pub accept_mono_create: bool,
    /// A peer desktop with `control` may deliver a text straight to a session no Mono owns only
    /// while this is on (the executor's "Accept direct sends" switch for that row, phase 6). Off
    /// by default, independent of `accept_commands` and `accept_starts`; cleared on a downgrade to
    /// `read`; meaningless for other kinds.
    #[serde(default, skip_serializing_if = "is_false")]
    pub accept_direct: bool,
    /// Ids of the Monos this executor created for the peer (at most `peer_commands::MONO_CREATE_CAP`
    /// count while they exist). Written only by the executor, never by a peer request.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_monos: Vec<String>,
}

fn phone_kind() -> DeviceKind {
    DeviceKind::Phone
}
fn is_phone_kind(kind: &DeviceKind) -> bool {
    *kind == DeviceKind::Phone
}
fn control_permission() -> Permission {
    Permission::Control
}
fn is_control(permission: &Permission) -> bool {
    *permission == Permission::Control
}

/// The context of a request from the stored device. For a phone row an earlier
/// version wrote, this equals `DeviceContext::phone`. A peer row without both selections
/// (which no confirmation writes) gets empty ones: it sees nothing.
fn device_context(device: &Device) -> DeviceContext {
    if device.kind == DeviceKind::Peer {
        return DeviceContext::peer(
            &device.id,
            device.permission,
            device.projects.clone(),
            device.monos.clone(),
        )
        .unwrap_or_else(|| DeviceContext {
            id: device.id.clone(),
            kind: DeviceKind::Peer,
            permission: Permission::Read,
            projects: Some(Vec::new()),
            monos: Some(Vec::new()),
        });
    }
    DeviceContext {
        id: device.id.clone(),
        kind: device.kind,
        permission: device.permission,
        projects: device.projects.clone(),
        monos: device.monos.clone(),
    }
}

/// A phone's Expo push token and the notification categories it turned off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushRegistration {
    pub token: String,
    #[serde(default)]
    pub disabled: Vec<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    enabled: bool,
    #[serde(default)]
    open_router: bool,
    #[serde(default)]
    remote_address: String,
    #[serde(default)]
    devices: Vec<Device>,
    /// The web link runs independently of QUIC `enabled`. Left out of the file
    /// while off, so a phone-only file is unchanged.
    #[serde(default, skip_serializing_if = "is_false")]
    web_enabled: bool,
    /// Server device ids the user revoked or denied on this desktop. The grant
    /// sync reports each as `revoked` until the server lists it so, even when
    /// the first report was lost offline. Capped at `MAX_REVOKED_IDS` (the
    /// oldest are dropped) and cleared on Unpair and on a new pairing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    web_revoked: Vec<String>,
    /// The fingerprints of peer desktops the owner revoked here. A listed fingerprint is never
    /// served again until "Allow again" removes it; it wins over whatever the server says.
    #[serde(default, skip_serializing_if = "PeerDenylist::is_empty")]
    peer_denylist: PeerDenylist,
    /// The desktop peers toggles (executor opt-in, off by default).
    #[serde(default, skip_serializing_if = "is_default_peer_flags")]
    peers: PeerFlags,
}
fn is_default_peer_flags(flags: &PeerFlags) -> bool {
    *flags == PeerFlags::default()
}
/// How many revoked server ids are remembered.
const MAX_REVOKED_IDS: usize = 256;
/// Remembers `id` as revoked by the user (no duplicates, oldest dropped).
fn note_revoked(config: &mut Config, id: &str) {
    config
        .web_revoked
        .retain(|old| !old.eq_ignore_ascii_case(id));
    config.web_revoked.push(id.to_owned());
    let extra = config.web_revoked.len().saturating_sub(MAX_REVOKED_IDS);
    config.web_revoked.drain(..extra);
}
fn is_false(value: &bool) -> bool {
    !*value
}
impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            open_router: true,
            remote_address: String::new(),
            devices: Vec::new(),
            web_enabled: false,
            web_revoked: Vec::new(),
            peer_denylist: PeerDenylist::default(),
            peers: PeerFlags::default(),
        }
    }
}

/// What Settings shows about mobile access.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub enabled: bool,
    pub listening: bool,
    pub name: String,
    pub fingerprint: Option<String>,
    pub addresses: Vec<Address>,
    pub devices: Vec<Device>,
    pub open_router: bool,
    pub remote_address: String,
    pub router_status: String,
    /// Why the service could not start, when it could not.
    pub error: Option<String>,
}

/// A pairing code: `url` goes in the QR code and expires at `expires` (seconds).
#[derive(Clone, Debug, PartialEq)]
pub struct Invite {
    pub url: String,
    pub expires: u64,
}

/// A phone request for the app to answer with [`Request::reply`].
pub struct Request {
    /// Scoped to the device, stable when the phone retries the same command.
    pub command_id: String,
    pub method: String,
    pub params: Value,
    /// Who asked, for the app to check what it alone can resolve.
    pub device: DeviceContext,
    reply: oneshot::Sender<Result<Value, Failure>>,
    /// The `file.prepare` allowance this request holds. It lives as long as the request, which the app keeps until its
    /// work ended (the host may have stopped waiting by then), so a call that timed out cannot free its place while
    /// its thread still hashes or uploads.
    _prepare_slot: Option<PrepareSlot>,
}
impl Request {
    /// A request and the receiver of its answer, for driving the app's own
    /// request routing in-process (the app's tests, never the transports).
    pub fn with_receiver(
        command_id: &str,
        method: &str,
        params: Value,
        device: DeviceContext,
    ) -> (Self, oneshot::Receiver<Result<Value, Failure>>) {
        let (reply, receive) = oneshot::channel();
        let request = Self {
            command_id: command_id.into(),
            method: method.into(),
            params,
            device,
            reply,
            _prepare_slot: None,
        };
        (request, receive)
    }

    /// Answers the request. A [`Failure`] with a code reaches a web device as
    /// its `code`; a plain `String` error reaches it as text only.
    pub fn reply(self, result: Result<Value, Failure>) {
        let _ = self.reply.send(result);
    }

    /// The host stopped waiting, so nobody will hear the answer.
    pub fn is_abandoned(&self) -> bool {
        self.reply.is_closed()
    }
}

/// A phone starts following a conversation. The app accepts or refuses it
/// with [`WatchStart::accept`], then sends frames with [`MobileHost::push`]
/// until it receives [`Event::WatchStop`] or a push reports [`Push::Gone`].
pub struct WatchStart {
    pub id: String,
    pub conversation_id: String,
    /// How many of the latest turns to open on.
    pub tail: Option<u64>,
    /// The first turn the phone already has, to carry on from instead.
    pub from: Option<String>,
    /// The phone takes field edits and text suffixes.
    pub incremental: bool,
    /// Who asked, for the app to check what it alone can resolve.
    pub device: DeviceContext,
    accept: oneshot::Sender<Result<(), Failure>>,
}
impl WatchStart {
    /// A watch start and the receiver of its answer, as
    /// [`Request::with_receiver`] is for requests.
    pub fn with_receiver(
        conversation_id: &str,
        device: DeviceContext,
    ) -> (Self, oneshot::Receiver<Result<(), Failure>>) {
        let (accept, accepted) = oneshot::channel();
        let start = Self {
            id: "watch".into(),
            conversation_id: conversation_id.into(),
            tail: None,
            from: None,
            incremental: false,
            device,
            accept,
        };
        (start, accepted)
    }

    pub fn accept(self, result: Result<(), Failure>) {
        let _ = self.accept.send(result);
    }
}

pub enum Event {
    /// A call of a confirmed peer desktop (an executor serves it): answer with [`PeerCall::reply`].
    Peer(PeerCall),
    Request(Request),
    Watch(WatchStart),
    WatchStop(String),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Push {
    /// The phone has not taken earlier frames; keep the baseline and retry.
    Busy,
    /// The watch has ended.
    Gone,
}

struct Invitation {
    expires: u64,
}
struct Watcher {
    peer: String,
    /// The transport the watch runs over, so turning one transport off ends
    /// only its own watches.
    via: DeviceKind,
    sink: WatchSink,
}

/// The host's runtime. Dropping a tokio runtime from async code panics, and the
/// last clone of the host can be dropped by a task running on this very
/// runtime, so it is shut down in the background instead of joined.
struct HostRuntime(Option<tokio::runtime::Runtime>);
impl std::ops::Deref for HostRuntime {
    type Target = tokio::runtime::Runtime;
    fn deref(&self) -> &Self::Target {
        self.0.as_ref().expect("runtime is taken only on drop")
    }
}
impl Drop for HostRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}
struct Inner {
    config: Config,
    identity: Option<Identity>,
    endpoint: Option<quinn::Endpoint>,
    invitations: HashMap<String, Invitation>,
    catalog: Value,
    watches: HashMap<String, Watcher>,
    router_address: Option<Address>,
    router_status: String,
    router_started: bool,
    error: Option<String>,
}

#[derive(Clone)]
pub struct MobileHost {
    inner: Arc<Mutex<Inner>>,
    gate: Gate,
    path: PathBuf,
    events: async_channel::Sender<Event>,
    runtime: Arc<OnceLock<HostRuntime>>,
    /// Serializes identity loading without holding `inner`, which the UI reads.
    identity_load: Arc<Mutex<()>>,
    /// Only read to migrate an identity an earlier version saved in the keychain.
    keychain: Arc<dyn IdentityKeychain>,
    pending: Arc<AtomicUsize>,
    /// Reads in flight, all devices, and per device (see [`ReadSlot`]).
    reads: Arc<AtomicUsize>,
    device_reads: Arc<Mutex<HashMap<String, usize>>>,
    shut_down: Arc<AtomicBool>,
    /// The web link's client task, status and pending grants.
    web: super::web_link::WebLink,
    /// What `device.selection` needs of a web device: refs, tickets.
    selection: Arc<SelectionState>,
    /// The web terminal's shells.
    terminals: Arc<terminal::Hub>,
}

/// What `call_from` does once it has looked the device up under the lock.
enum Locked {
    /// `device.selection` of a web device, answered with no lock held.
    Selection,
    /// A method the app answers, for this device.
    Forward(DeviceContext),
    /// A `terminal.*` call of a web device, answered with no lock held. Carries
    /// the device row and the name of the project the call names, if the
    /// published catalog has it.
    Terminal(Box<Device>, Option<String>),
    /// `mono.reset` or `mono.delete` of a web device: forwarded to the app once
    /// the server has accepted its passkey ticket (checked with no lock held).
    MonoReset(Box<Device>),
    /// `device.confirm` or `device.deny` of a web device: answered by the host
    /// once the server has accepted the ticket (checked with no lock held).
    Approve(Box<Device>),
    /// `mono.browserUpdate` (a raise), `session.configure` (Full access on a
    /// Mono's chat) or `vault.reveal` of a web device that carries a passkey ticket:
    /// forwarded once the server accepted it (checked with no lock held), with
    /// [`crate::mono::browser::web_setup::TICKET_VERIFIED`] set.
    MonoBrowser(Box<Device>),
}

/// What a vault ticket (`vault.reveal`, and a `vault.update` or `vault.remove` that re-points,
/// replaces or removes an entry) is bound to in place of a Mono id: the vault is the whole app's,
/// not one Mono's.
pub const VAULT_TICKET_SCOPE: &str = "vault";

/// What a `mono.delete` ticket is bound to: this and the Mono id, in place of the bare Mono id of a
/// `mono.reset` ticket. Both kinds are minted and consumed by the server's `mono-reset-ticket`
/// routes, which compare the binding exactly, so neither is ever accepted for the other. No Mono
/// id holds a colon, and [`mono_ticket_binding`] refuses a reset that names one like this.
pub const MONO_DELETE_TICKET_SCOPE: &str = "delete:";

/// What the ticket of a `mono.reset` or `mono.delete` must be bound to, or `None` when the call
/// names no Mono a ticket could be for.
fn mono_ticket_binding(method: &str, mono_id: &str) -> Option<String> {
    if mono_id.is_empty() || mono_id.starts_with(MONO_DELETE_TICKET_SCOPE) {
        return None;
    }
    match method {
        "mono.reset" => Some(mono_id.to_owned()),
        "mono.delete" => Some(format!("{MONO_DELETE_TICKET_SCOPE}{mono_id}")),
        _ => None,
    }
}

/// The vault calls that may carry a passkey ticket.
fn vault_ticket_method(method: &str) -> bool {
    matches!(method, "vault.reveal" | "vault.update" | "vault.remove")
}

/// What a passkey ticket of `method` is spent on: [`VAULT_TICKET_SCOPE`] for a vault call, else
/// the Mono of [`ticket_mono`].
fn ticket_scope<'a>(method: &str, params: &'a Value) -> &'a str {
    if vault_ticket_method(method) {
        VAULT_TICKET_SCOPE
    } else {
        ticket_mono(method, params)
    }
}

/// The Mono a raise ticket is spent on, which is always the Mono the call changes: the id in
/// `conversationId: mono:<id>` of a Full access `session.configure`, `monoId` of a browser update.
fn ticket_mono<'a>(method: &str, params: &'a Value) -> &'a str {
    if method == "session.configure" {
        chat_mono(params)
    } else {
        params["monoId"].as_str()
    }
    .unwrap_or_default()
}

fn chat_mono(params: &Value) -> Option<&str> {
    params["conversationId"].as_str()?.strip_prefix("mono:")
}

/// Whether the call names two different Monos, so the one shown to the user may not be the one
/// it changes. No ticket is spent on such a call.
fn names_two_monos(params: &Value) -> bool {
    match (params.get("monoId"), chat_mono(params)) {
        (Some(id), Some(chat)) => id.as_str() != Some(chat),
        _ => false,
    }
}

/// Says whether the server accepted a selection ticket: `(server device id,
/// ticket)`. Blocking, so it runs on `spawn_blocking`.
type TicketVerifier = Arc<dyn Fn(String, String) -> bool + Send + Sync>;

/// Says whether the server accepted a terminal ticket: `(server device id,
/// ticket, project id)`. Blocking, so it runs on `spawn_blocking`.
type TerminalTicketVerifier = Arc<dyn Fn(String, String, String) -> TicketCheck + Send + Sync>;

/// Says whether the server accepted a Mono reset ticket: `(server device id,
/// ticket, Mono id)`. Blocking, so it runs on `spawn_blocking`.
type MonoResetTicketVerifier = Arc<dyn Fn(String, String, String) -> TicketCheck + Send + Sync>;

/// Says whether the server accepted an approval ticket: `(approver server
/// device id, ticket, target server device id, decision)`. Blocking, so it
/// runs on `spawn_blocking`.
type ApproveTicketVerifier =
    Arc<dyn Fn(String, String, String, String) -> TicketCheck + Send + Sync>;

struct SelectionState {
    /// Keys the refs of unshared items; random per host, memory only.
    secret: [u8; 32],
    /// Replaces the HTTP call to the web server (tests).
    verifier: Mutex<Option<TicketVerifier>>,
    /// Replaces the HTTP call that checks a terminal ticket (tests).
    terminal_verifier: Mutex<Option<TerminalTicketVerifier>>,
    /// Replaces the HTTP call that checks a Mono reset ticket (tests).
    mono_reset_verifier: Mutex<Option<MonoResetTicketVerifier>>,
    /// Replaces the HTTP call that checks a Mono browser setup ticket (tests).
    mono_browser_verifier: Mutex<Option<MonoResetTicketVerifier>>,
    /// Replaces the HTTP call that checks an approval ticket (tests).
    approve_verifier: Mutex<Option<ApproveTicketVerifier>>,
}

impl SelectionState {
    fn new() -> Self {
        use rand::RngCore;
        let mut secret = [0u8; 32];
        rand::rng().fill_bytes(&mut secret);
        Self {
            secret,
            verifier: Mutex::default(),
            terminal_verifier: Mutex::default(),
            mono_reset_verifier: Mutex::default(),
            mono_browser_verifier: Mutex::default(),
            approve_verifier: Mutex::default(),
        }
    }
}

fn unavailable<T>(_: T) -> String {
    "Mobile service unavailable".into()
}

/// `{"token": "ExponentPushToken[…]", "disabled": [category…]}`, or a null
/// token to stop notifying the phone.
fn push_registration(params: &Value) -> Result<Option<PushRegistration>, String> {
    let token = match &params["token"] {
        Value::Null => return Ok(None),
        Value::String(token) => token,
        _ => return Err("Invalid push token".into()),
    };
    let valid = token.len() <= 256
        && token.ends_with(']')
        && (token.starts_with("ExponentPushToken[") || token.starts_with("ExpoPushToken["));
    if !valid {
        return Err("Invalid push token".into());
    }
    let disabled = params["disabled"]
        .as_array()
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .filter(|value| value.len() <= 64)
                .take(16)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    Ok(Some(PushRegistration {
        token: token.clone(),
        disabled,
    }))
}

impl MobileHost {
    /// Loads `path` (the desktop's `mobile-access.json`) and starts serving
    /// when mobile access is on. The app reads phone requests from the receiver.
    pub fn open(path: PathBuf) -> Result<(Self, async_channel::Receiver<Event>), String> {
        let keychain = Arc::new(SystemKeychain::new(identity_store::account_for(&path)));
        Self::open_with(path, keychain)
    }

    pub(crate) fn open_with(
        path: PathBuf,
        keychain: Arc<dyn IdentityKeychain>,
    ) -> Result<(Self, async_channel::Receiver<Event>), String> {
        let config: Config = if path.exists() {
            serde_json::from_slice(&std::fs::read(&path).map_err(|e| e.to_string())?)
                .map_err(|e| format!("Mobile settings are invalid: {e}"))?
        } else {
            Config::default()
        };
        let gate = Gate::default();
        // The QUIC gate lists phones only: a web device never connects over QUIC.
        for device in config
            .devices
            .iter()
            .filter(|device| device.kind == DeviceKind::Phone)
        {
            gate.allow(device.fingerprint.clone(), None);
        }
        let enabled = config.enabled;
        let (events, receiver) = async_channel::bounded(64);
        let host = Self {
            inner: Arc::new(Mutex::new(Inner {
                config,
                identity: None,
                endpoint: None,
                invitations: HashMap::new(),
                catalog: json!({"projects":[],"monos":[],"sessions":[]}),
                watches: HashMap::new(),
                router_address: None,
                router_status: "Off".into(),
                router_started: false,
                error: None,
            })),
            gate,
            path,
            events,
            runtime: Arc::default(),
            identity_load: Arc::default(),
            keychain,
            pending: Arc::default(),
            reads: Arc::default(),
            device_reads: Arc::default(),
            shut_down: Arc::default(),
            web: super::web_link::WebLink::default(),
            selection: Arc::new(SelectionState::new()),
            terminals: terminal::Hub::with_defaults(),
        };
        host.terminals
            .set_rights(terminal_rights(Arc::downgrade(&host.inner)));
        // Loading the identity reads the database (and, once, the legacy
        // keychain entry, which can wait on an access prompt), and the app opens
        // the host while launching.
        if enabled {
            let starting = host.clone();
            std::thread::Builder::new()
                .name("monocode-mobile-start".into())
                .spawn(move || {
                    if let Err(error) = starting.start() {
                        if let Ok(mut inner) = starting.inner.lock() {
                            inner.error = Some(error);
                        }
                    }
                })
                .map_err(|e| format!("Mobile service could not start: {e}"))?;
        }
        Ok((host, receiver))
    }

    pub fn status(&self) -> Status {
        let Ok(inner) = self.inner.lock() else {
            return Status::default();
        };
        Status {
            enabled: inner.config.enabled,
            listening: inner.endpoint.is_some(),
            name: name(),
            fingerprint: inner.identity.as_ref().and_then(|v| v.fingerprint().ok()),
            addresses: addresses(&inner),
            devices: inner.config.devices.clone(),
            open_router: inner.config.open_router,
            remote_address: inner.config.remote_address.clone(),
            router_status: inner.router_status.clone(),
            error: inner.error.clone(),
        }
    }

    /// Whether the app should keep its catalog published: while phones
    /// (QUIC) or web devices can ask for it. Settings reads
    /// [`Status::enabled`] for the QUIC switch alone.
    pub fn enabled(&self) -> bool {
        self.inner
            .lock()
            .is_ok_and(|inner| inner.config.enabled || inner.config.web_enabled)
    }

    pub fn configure(
        &self,
        enabled: bool,
        open_router: bool,
        remote_address: &str,
    ) -> Result<(), String> {
        let remote_address = remote_address.trim();
        if !remote_address.is_empty() {
            Address::parse(remote_address)?;
        }
        {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            let config = Config {
                enabled,
                open_router,
                remote_address: remote_address.into(),
                ..inner.config.clone()
            };
            self.save(&config)?;
            inner.config = config;
            inner.error = None;
            if !enabled {
                if let Some(endpoint) = inner.endpoint.take() {
                    endpoint.close(1_u32.into(), b"Mobile access disabled");
                }
                for key in inner.invitations.keys() {
                    self.gate.remove(key);
                }
                inner.invitations.clear();
                // Web devices keep their watches: their transport is separate.
                inner
                    .watches
                    .retain(|_, watch| watch.via != DeviceKind::Phone);
            }
        }
        if enabled {
            if let Err(error) = self.start() {
                self.inner.lock().map_err(unavailable)?.error = Some(error.clone());
                return Err(error);
            }
        }
        super::router::restart(self);
        Ok(())
    }

    /// One visible invitation at a time; a new one revokes the last.
    pub fn invite(&self) -> Result<Invite, String> {
        let identity = self.identity()?;
        let mut inner = self.inner.lock().map_err(unavailable)?;
        if !inner.config.enabled || inner.endpoint.is_none() {
            return Err("Enable mobile access first".into());
        }
        for key in inner.invitations.keys() {
            self.gate.remove(key);
        }
        inner.invitations.clear();
        let join = Identity::generate()?;
        let key = join.fingerprint()?;
        let expires = now() + 15 * 60;
        self.gate.allow(key.clone(), Some(expires));
        inner.invitations.insert(key, Invitation { expires });
        let invitation = json!({"version":VERSION,"name":name(),"fingerprint":identity.fingerprint()?,"addresses":addresses(&inner),"identity":join,"expires":expires});
        let code =
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&invitation).map_err(|e| e.to_string())?);
        Ok(Invite {
            url: format!("monocode://pair?i={code}"),
            expires,
        })
    }

    pub fn cancel_invite(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            for key in inner.invitations.keys() {
                self.gate.remove(key);
            }
            inner.invitations.clear();
        }
    }

    pub fn revoke(&self, device_id: &str) -> Result<(), String> {
        // A web row has more to end than a phone: its live channel (BYE) and
        // the durable `revoked` report. Never remove it by the phone path.
        // Ids of different kinds are unrelated: a phone with that id wins.
        let is_web = {
            let inner = self.inner.lock().map_err(unavailable)?;
            let kinds = |kind| {
                inner
                    .config
                    .devices
                    .iter()
                    .any(|device| device.id == device_id && device.kind == kind)
            };
            kinds(DeviceKind::Web) && !kinds(DeviceKind::Phone)
        };
        if is_web {
            return self.web_revoke(device_id);
        }
        let mut inner = self.inner.lock().map_err(unavailable)?;
        let mut config = inner.config.clone();
        let removed_row = config
            .devices
            .iter()
            .find(|v| v.id == device_id && v.kind == DeviceKind::Phone)
            .cloned();
        let removed = removed_row
            .as_ref()
            .map(|device| (device.kind, device.fingerprint.clone()));
        if let Some((kind, peer)) = &removed {
            if *kind == DeviceKind::Phone {
                self.gate.remove(peer);
            }
            close_device_watches(&mut inner, peer);
        }
        // Only the row of the kind found goes: ids of different kinds are
        // unrelated.
        if let Some((kind, _)) = removed {
            config
                .devices
                .retain(|device| !(device.id == device_id && device.kind == kind));
        }
        self.save(&config)?;
        inner.config = config;
        drop(inner);
        if let Some(device) = &removed_row {
            audit_device(audit::Lifecycle::Revoke, device, None);
        }
        Ok(())
    }

    /// The app's workspace: `projects`, `monos` and `sessions` (newest first).
    pub fn publish(&self, catalog: Value) -> Result<(), String> {
        if !catalog["projects"].is_array()
            || !catalog["monos"].is_array()
            || !catalog["sessions"].is_array()
        {
            return Err("Invalid mobile catalog".into());
        }
        self.inner.lock().map_err(unavailable)?.catalog = catalog;
        Ok(())
    }

    /// The push tokens of paired phones that take `category` and whose
    /// selection covers the notice: a phone that narrowed its projects (or
    /// Monos) gets no push about a project (or Mono) it did not select.
    /// `project_id` and `mono_id` are the ones the notice is about, if any.
    pub fn push_tokens(
        &self,
        category: &str,
        project_id: Option<&str>,
        mono_id: Option<&str>,
    ) -> Vec<String> {
        self.push_tokens_for(category, project_id, mono_id, false)
    }

    /// [`Self::push_tokens`], optionally only for phones with Control access.
    pub fn push_tokens_for(
        &self,
        category: &str,
        project_id: Option<&str>,
        mono_id: Option<&str>,
        control_only: bool,
    ) -> Vec<String> {
        let Ok(inner) = self.inner.lock() else {
            return Vec::new();
        };
        if !inner.config.enabled {
            return Vec::new();
        }
        inner
            .config
            .devices
            .iter()
            .filter(|device| device.kind == DeviceKind::Phone)
            .filter(|device| !control_only || device.permission == Permission::Control)
            .filter(|device| {
                let covers =
                    |selection: &Option<Vec<String>>, id: Option<&str>| match (selection, id) {
                        (None, _) | (_, None) => true,
                        (Some(list), Some(id)) => list.iter().any(|item| item == id),
                    };
                covers(&device.projects, project_id) && covers(&device.monos, mono_id)
            })
            .filter_map(|device| device.push.as_ref())
            .filter(|push| !push.disabled.iter().any(|off| off == category))
            .map(|push| push.token.clone())
            .collect()
    }

    /// Drops tokens Expo says no longer reach a phone, as when the app was
    /// removed; the phone registers again the next time it connects.
    pub fn forget_push_tokens(&self, tokens: &[String]) -> Result<(), String> {
        let mut inner = self.inner.lock().map_err(unavailable)?;
        let mut config = inner.config.clone();
        let mut changed = false;
        for device in &mut config.devices {
            // Only phones hold a push registration; a web row is left as it is.
            if device.kind == DeviceKind::Phone
                && device
                    .push
                    .as_ref()
                    .is_some_and(|push| tokens.contains(&push.token))
            {
                device.push = None;
                changed = true;
            }
        }
        if changed {
            self.save(&config)?;
            inner.config = config;
        }
        Ok(())
    }

    /// The watch's next frame.
    pub fn push(&self, id: &str, update: Value) -> Result<(), Push> {
        let mut inner = self.inner.lock().map_err(|_| Push::Gone)?;
        let watch = inner.watches.get(id).ok_or(Push::Gone)?;
        match watch.sink.try_send(update) {
            Ok(()) => Ok(()),
            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => Err(Push::Busy),
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                inner.watches.remove(id);
                Err(Push::Gone)
            }
        }
    }

    /// Stops serving and releases the router mapping; for app shutdown.
    pub fn shutdown(&self) {
        self.shut_down.store(true, Ordering::SeqCst);
        self.terminals.kill_all(terminal::Reason::Desktop);
        self.web.stop();
        if let Ok(mut inner) = self.inner.lock() {
            if let Some(endpoint) = inner.endpoint.take() {
                endpoint.close(0_u32.into(), b"Desktop closed");
            }
            inner.watches.clear();
        }
    }

    pub(super) fn runtime(&self) -> Result<&tokio::runtime::Runtime, String> {
        if let Some(runtime) = self.runtime.get() {
            return Ok(&**runtime);
        }
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("monocode-mobile")
            .enable_all()
            .build()
            .map_err(|e| format!("Mobile service could not start: {e}"))?;
        Ok(&**self.runtime.get_or_init(|| HostRuntime(Some(runtime))))
    }

    fn start(&self) -> Result<(), String> {
        let identity = self.identity()?;
        let runtime = self.runtime()?;
        let mut inner = self.inner.lock().map_err(unavailable)?;
        if !inner.config.enabled
            || self.shut_down.load(Ordering::SeqCst)
            || inner.endpoint.is_some()
        {
            return Ok(());
        }
        let endpoint = {
            let _context = runtime.enter();
            monocode_mobile_link::server_endpoint(
                &identity,
                self.gate.clone(),
                format!("[::]:{PORT}").parse().unwrap(),
            )
            .map_err(|error| {
                // Another copy of the app (or the earlier desktop) holds the
                // port; phones would reach it instead of this one.
                if error.contains("in use") || error.contains("os error 48") {
                    format!("Port {PORT} is already in use by another app (for example Monoptah or another zptah window) that is accepting phone connections. Quit it, then turn Accept connections off and on.")
                } else {
                    error
                }
            })?
        };
        inner.endpoint = Some(endpoint.clone());
        drop(inner);
        let service = self.clone();
        let watching = self.clone();
        let observing = self.clone();
        runtime.spawn(monocode_mobile_link::serve_observed(
            endpoint,
            self.gate.clone(),
            move |peer, request| {
                let host = service.clone();
                async move { host.handle(&peer, request).await }
            },
            move |peer, request, sink| {
                let host = watching.clone();
                async move { host.watch(&peer, request, sink).await }
            },
            move |peer: &str, connected| {
                observing.record_connection(DeviceKind::Phone, peer, connected)
            },
        ));
        super::router::restart(self);
        Ok(())
    }

    /// Writes the audit line of a paired device's link opening or ending: one
    /// per connection, for either transport. A device with no row is not
    /// written (it was never admitted).
    pub(super) fn record_connection(&self, via: DeviceKind, peer: &str, connected: bool) {
        let device = {
            let Ok(inner) = self.inner.lock() else {
                return;
            };
            let Ok(device) = find_device(&inner, via, peer) else {
                return;
            };
            device
        };
        audit::record_lifecycle(
            if connected {
                audit::Lifecycle::Connect
            } else {
                audit::Lifecycle::Disconnect
            },
            &device.id,
            &device.fingerprint,
            via.into(),
            None,
        );
    }

    fn save(&self, config: &Config) -> Result<(), String> {
        let parent = self.path.parent().ok_or("Invalid mobile settings path")?;
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let temporary = parent.join(format!(".mobile-access-{}.json", uuid::Uuid::new_v4()));
        std::fs::write(
            &temporary,
            serde_json::to_vec(config).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        std::fs::rename(&temporary, &self.path).map_err(|e| e.to_string())
    }

    /// The desktop's long-lived identity, sealed in the native store database.
    /// An identity saved in the OS keychain by an earlier version is migrated
    /// once, so paired phones stay paired.
    fn identity(&self) -> Result<Identity, String> {
        let _loading = self.identity_load.lock().map_err(unavailable)?;
        let paired = {
            let inner = self.inner.lock().map_err(unavailable)?;
            if let Some(identity) = &inner.identity {
                return Ok(identity.clone());
            }
            !inner.config.devices.is_empty()
        };
        let database = self.path.parent().and_then(crate::accounts::database_for);
        let identity = identity_store::load(
            database.as_deref(),
            &identity_store::account_for(&self.path),
            paired,
            self.keychain.as_ref(),
        )?;
        self.inner.lock().map_err(unavailable)?.identity = Some(identity.clone());
        Ok(identity)
    }

    fn enroll(&self, inner: &mut Inner, peer: &str, params: &Value) -> Result<Value, String> {
        let invitation = inner
            .invitations
            .get(peer)
            .ok_or("Invitation already used or revoked")?;
        if invitation.expires <= now() {
            return Err("Invitation expired".into());
        }
        let certificate = params["certificate"]
            .as_str()
            .ok_or("Missing device identity")?;
        let proof = params["proof"].as_str().ok_or("Missing device proof")?;
        let fingerprint = monocode_mobile_link::verify_proof(certificate, peer, proof)?;
        let name = params["name"]
            .as_str()
            .unwrap_or("Phone")
            .trim()
            .chars()
            .take(80)
            .collect::<String>();
        let id = uuid::Uuid::new_v4().to_string();
        let mut config = inner.config.clone();
        for old in config
            .devices
            .iter()
            .filter(|device| device.fingerprint == fingerprint)
        {
            audit_device(audit::Lifecycle::Revoke, old, Some("replaced"));
        }
        config
            .devices
            .retain(|device| device.fingerprint != fingerprint);
        config.devices.push(Device {
            id: id.clone(),
            name,
            fingerprint: fingerprint.clone(),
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
        });
        self.save(&config)?;
        audit::record_lifecycle(
            audit::Lifecycle::Enroll,
            &id,
            &fingerprint,
            Transport::Quic,
            None,
        );
        inner.config = config;
        inner.invitations.remove(peer);
        self.gate.remove(peer);
        self.gate.allow(fingerprint, None);
        let desktop = inner
            .identity
            .as_ref()
            .ok_or("Desktop mobile identity is unavailable")?
            .fingerprint()?;
        Ok(
            json!({"deviceId":id,"name":self::name(),"fingerprint":desktop,"addresses":addresses(inner)}),
        )
    }

    /// A QUIC phone's request.
    /// The refusal text only: the phones' wire has no `code`.
    pub(super) async fn handle(&self, peer: &str, request: Value) -> Result<Value, String> {
        self.handle_from(DeviceKind::Phone, peer, request)
            .await
            .map_err(|failure| failure.error)
    }

    /// A web device's request, delivered by the web link. Needs `web_enabled`
    /// and a web row; a phone row is never served here.
    pub(super) async fn handle_web(&self, peer: &str, request: Value) -> Result<Value, Failure> {
        self.handle_from(DeviceKind::Web, peer, request).await
    }

    async fn handle_from(
        &self,
        via: DeviceKind,
        peer: &str,
        request: Value,
    ) -> Result<Value, Failure> {
        let mut audited = None;
        let result = self.call_from(via, peer, &request, &mut audited).await;
        // Recorded with no lock held: the log may write a file.
        if let Some((context, mut event)) = audited {
            // `from_app` was set by `call_from` only when the app really replied.
            event.outcome = outcome_of(event.outcome, &result);
            audit::record(&context, &event);
        }
        result
    }

    /// `handle` without the audit record: it leaves the event of an
    /// identified device in `audited` for `handle` to record once the call
    /// has an outcome.
    #[cfg(test)] // QUIC phone call, kept for the audit tests
    async fn handle_call(
        &self,
        peer: &str,
        request: &Value,
        audited: &mut Option<(DeviceContext, AuditEvent)>,
    ) -> Result<Value, String> {
        self.call_from(DeviceKind::Phone, peer, request, audited)
            .await
            .map_err(|failure| failure.error)
    }

    /// `handle_call` for the transport `via`.
    async fn call_from(
        &self,
        via: DeviceKind,
        peer: &str,
        request: &Value,
        audited: &mut Option<(DeviceContext, AuditEvent)>,
    ) -> Result<Value, Failure> {
        if request["version"] != VERSION {
            return Err("Update zptah on both devices".into());
        }
        let method = request["method"].as_str().ok_or("Invalid mobile method")?;
        let mut params = request["params"].clone();
        if !params.is_object() {
            return Err("Invalid mobile parameters".into());
        }
        // Only the host says a passkey ticket was verified (a browser raise,
        // Full access on a Mono's chat, deleting a Mono, revealing or re-pointing a vault entry): a device's
        // own copy of the flag is dropped before anything reads the call.
        if matches!(
            method,
            "mono.browserUpdate" | "session.configure" | "mono.delete"
        ) || vault_ticket_method(method)
        {
            if let Some(map) = params.as_object_mut() {
                map.remove(crate::mono::browser::web_setup::TICKET_VERIFIED);
            }
        }
        let locked = 'locked: {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            check_enabled(&inner, via)?;
            // Pairing is the QUIC phones' own flow. The web transport pairs
            // through the relay, so a web context must never enrol here.
            if method == "device.enroll" {
                if !enroll_allowed(via) {
                    return Err(unsupported());
                }
                return Ok(self.enroll(&mut inner, peer, &params)?);
            }
            let device = find_device(&inner, via, peer)?;
            let context = device_context(&device);
            *audited = Some((context.clone(), audit_event(&device, method, request)));
            if let Err(denial) = policy::authorize(&context, method, &params) {
                mark_denied(audited, &denial);
                return Err(denial.into());
            }
            // A host arm below must be listed in `HOST_METHODS` (and so be
            // classified); one that is not is unreachable.
            if !HOST_METHODS.contains(&method) && !APP_METHODS.contains(&method) {
                return Err(unsupported());
            }
            match method {
                "device.selection" if via == DeviceKind::Web => {
                    // The ticket check is an HTTP call: it runs after this block,
                    // with no lock held (and no guard alive across the await).
                    break 'locked Locked::Selection;
                }
                "device.selection" => {
                    // A phone sets a selection only with Control (the policy
                    // lets the call through, as a web device may narrow).
                    if (params.get("projects").is_some() || params.get("monos").is_some())
                        && context.permission != Permission::Control
                    {
                        let denial = policy::Denial::new(policy::Code::ReadOnly);
                        mark_denied(audited, &denial);
                        return Err(denial.into());
                    }
                    let answer = policy::device_selection(&context, &params)?;
                    return Ok(self.answer_selection(&mut inner, peer, answer)?);
                }
                "device.leave" => {
                    let mut config = inner.config.clone();
                    config
                        .devices
                        .retain(|v| !(v.id == device.id && v.kind == device.kind));
                    // A web device that leaves is revoked: remembered, so the
                    // next grant sync neither lists it as pending nor reports
                    // `pending` for it.
                    if via == DeviceKind::Web {
                        if let Some(id) = &device.server_device_id {
                            note_revoked(&mut config, id);
                        }
                    }
                    self.save(&config)?;
                    inner.config = config;
                    audit::record_lifecycle(
                        audit::Lifecycle::Revoke,
                        &device.id,
                        peer,
                        via.into(),
                        Some("leave"),
                    );
                    if via == DeviceKind::Phone {
                        self.gate.remove(peer);
                    }
                    cloud_policy::forget_device(&device.id);
                    close_device_watches(&mut inner, peer);
                    drop(inner);
                    // A device that leaves keeps no shell.
                    self.terminal_forget_device(&device);
                    if via == DeviceKind::Web {
                        self.web.drop_request(&device.id);
                        self.web.command(LinkCommand::Revoke {
                            fingerprint: device.fingerprint.clone(),
                        });
                        self.report_async(device.server_device_id.clone(), "revoked", None);
                    }
                    return Ok(Value::Null);
                }
                "workspace.list" => {
                    let mut catalog = inner.catalog.clone();
                    // Before the lists are cut to a recent few, so web-only
                    // sessions never take a phone's place in them.
                    cloud_policy::scope_catalog(&context, &mut catalog);
                    // A web device's folders list their sessions however old
                    // they are, so those are kept with the recent ones.
                    let foldered = folders::foldered_session_ids(&catalog);
                    catalog["sessions"] = json!(recent_sessions(&catalog["sessions"], &foldered));
                    // The desktop's network addresses are for phones; a browser
                    // reaches it through the relay and never needs them.
                    if context.kind != DeviceKind::Web {
                        catalog["addresses"] = json!(addresses(&inner));
                    }
                    policy::filter_reply(&context, method, &mut catalog);
                    // Cut after the selection, so another Mono's never take their place.
                    if let Some(cards) = catalog
                        .get_mut("monoSessions")
                        .and_then(Value::as_array_mut)
                    {
                        recent_mono_sessions(cards);
                    }
                    return Ok(catalog);
                }
                // With `includeMonoSessions` the app answers first, see `mono_session_page`.
                "sessions.list" if params["includeMonoSessions"] != true => {
                    // Scoped before paging: a phone's offsets and `hasMore`
                    // must not count sessions it never sees.
                    let mut scoped = json!({"sessions": inner.catalog["sessions"].clone()});
                    cloud_policy::scope_catalog(&context, &mut scoped);
                    let mut page = session_page(&scoped["sessions"], &params);
                    policy::filter_reply(&context, method, &mut page);
                    return Ok(page);
                }
                // Session folders are for web devices; a phone's catalog has none.
                folder if folders::METHODS.contains(&folder) && via != DeviceKind::Web => {
                    return Err(unsupported());
                }
                // Push tokens are for the phones' Expo path; the web transport
                // answers `unsupported`, before any config write.
                "device.push" if via == DeviceKind::Web => {
                    return Err(unsupported());
                }
                method if method.starts_with("terminal.") && via == DeviceKind::Web => {
                    // Opens a shell: answered after the lock is released.
                    let project = params["projectId"]
                        .as_str()
                        .and_then(|id| catalog_project_name(&inner.catalog, id));
                    break 'locked Locked::Terminal(Box::new(device), project);
                }
                "device.confirm" | "device.deny" if via == DeviceKind::Web => {
                    // The ticket check is an HTTP call: it runs after this
                    // block, with no lock held.
                    break 'locked Locked::Approve(Box::new(device));
                }
                // Answering a pending device is for web devices: a phone is
                // confirmed on the desktop.
                "device.confirm" | "device.deny" => return Err(unsupported()),
                "mono.reset" | "mono.delete" if via == DeviceKind::Web => {
                    // Needs a fresh passkey ticket: checked after this block,
                    // with no lock held.
                    break 'locked Locked::MonoReset(Box::new(device));
                }
                "mono.browserUpdate" | "session.configure" | "vault.reveal" | "vault.update"
                | "vault.remove"
                    if params.get("ticket").is_some() =>
                {
                    // A ticket is only ever spent by a web device: a raise of a
                    // Mono's browser, Full access on a Mono's own chat, or
                    // revealing a vault value.
                    let mono_full_access = method == "session.configure"
                        && policy::classify(method, &params)
                            == Some(policy::Access::MonoFullAccess);
                    if via != DeviceKind::Web
                        || (method == "session.configure" && !mono_full_access)
                    {
                        let denial = policy::Denial::new(policy::Code::Disabled);
                        mark_denied(audited, &denial);
                        return Err(denial.into());
                    }
                    break 'locked Locked::MonoBrowser(Box::new(device));
                }
                "device.push" => {
                    let push = push_registration(&params)?;
                    let mut config = inner.config.clone();
                    if let Some(entry) = config.devices.iter_mut().find(|v| v.id == device.id) {
                        entry.push = push;
                    }
                    self.save(&config)?;
                    inner.config = config;
                    return Ok(Value::Null);
                }
                _ => {}
            }
            if !APP_METHODS.contains(&method) && method != "sessions.list" {
                return Err(unsupported());
            }
            Locked::Forward(context)
        };
        let device = match locked {
            Locked::Selection => return self.web_selection(peer, &params).await,
            Locked::Terminal(device, project) => {
                return self.terminal_call(&device, method, &params, project).await;
            }
            Locked::Approve(device) => {
                return self
                    .web_approve(&device, peer, method, request, &params)
                    .await;
            }
            Locked::MonoReset(device) => {
                // The cheap local checks come first: a ticket the server consumed
                // must not be wasted on a call the host would refuse anyway.
                request["id"]
                    .as_str()
                    .filter(|id| !id.is_empty() && id.len() <= 128)
                    .ok_or("Missing command ID")?;
                if self.pending.load(Ordering::SeqCst) >= MAX_PENDING {
                    return Err(busy());
                }
                let context = self
                    .verify_mono_reset(&device, peer, method, &params)
                    .await?;
                // The app deletes nothing without the host's word that a ticket was spent.
                if method == "mono.delete" {
                    if let Some(map) = params.as_object_mut() {
                        map.remove("ticket");
                        map.insert(policy::TICKET_VERIFIED.into(), json!(true));
                    }
                }
                context
            }
            Locked::MonoBrowser(device) => {
                request["id"]
                    .as_str()
                    .filter(|id| !id.is_empty() && id.len() <= 128)
                    .ok_or("Missing command ID")?;
                if self.pending.load(Ordering::SeqCst) >= MAX_PENDING {
                    return Err(busy());
                }
                let context = self
                    .verify_mono_browser(&device, peer, method, &params)
                    .await?;
                if let Some(map) = params.as_object_mut() {
                    map.remove("ticket");
                    map.insert(
                        crate::mono::browser::web_setup::TICKET_VERIFIED.into(),
                        json!(true),
                    );
                }
                context
            }
            Locked::Forward(context) => context,
        };
        let command_id = request["id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .ok_or("Missing command ID")?;
        // A `file.prepare` has its own small allowance; every other method shares `MAX_PENDING`.
        let prepare_slot = if method == "file.prepare" {
            Some(
                PrepareSlot::take(&device.id)
                    .ok_or_else(busy)?
                    .watch(PREPARE_WATCHDOG),
            )
        } else {
            None
        };
        let counted = prepare_slot.is_none();
        // A read also needs a place in the read budget; released when this call ends, on every path.
        let _read_slot = if counted && !is_write(method, &params) {
            Some(ReadSlot::take(&self.reads, &self.device_reads, &device.id).ok_or_else(busy)?)
        } else {
            None
        };
        // Released when this call ends, on every path, including when its task is aborted while it awaits the reply.
        let pending_slot = if counted {
            Some(PendingSlot::take(&self.pending).ok_or_else(busy)?)
        } else {
            None
        };
        let page = (method == "sessions.list").then(|| params.clone());
        let (reply, receive) = oneshot::channel();
        let sent = self
            .events
            .try_send(Event::Request(Request {
                command_id: format!("{}:{command_id}", device.id),
                method: method.into(),
                params,
                device,
                reply,
                _prepare_slot: prepare_slot,
            }))
            .is_ok();
        let response = if sent {
            tokio::time::timeout(reply_wait(method), receive)
                .await
                .map_err(|_| reply_timeout(method))
                .and_then(|reply| reply.map_err(|_| Failure::from("Desktop is unavailable")))
        } else {
            Err(Failure::from("Desktop is unavailable"))
        };
        drop(pending_slot);
        // The app wrote its own audit line for the calls it audits, and only a reply proves it
        // got this one: a request that was never delivered, or whose reply channel was dropped,
        // leaves the host's line as the only record.
        if response.is_ok() {
            if let Some((_, event)) = audited.as_mut() {
                event.from_app = true;
            }
        }
        let response = response?;
        let admitted = match via {
            DeviceKind::Phone => self.gate.admits(peer),
            DeviceKind::Web | DeviceKind::Peer => self
                .inner
                .lock()
                .is_ok_and(|inner| find_device(&inner, via, peer).is_ok()),
        };
        // A finished delete is told as it ended, also to a device revoked meanwhile: the answer
        // carries no data, and "failed" would be wrong about something that cannot be undone.
        let deleted = method == "mono.delete" && response.is_ok();
        if !admitted && !deleted {
            return Err(revoked("Device revoked"));
        }
        if let Some(params) = page {
            return self.mono_session_page(via, peer, &params, response?);
        }
        response
    }

    /// The page of `sessions.list` with `includeMonoSessions`: the published list and the hidden
    /// sessions the app read for the project, scoped to what the device may see now (it may have
    /// been narrowed while the app answered), then merged and paged.
    fn mono_session_page(
        &self,
        via: DeviceKind,
        peer: &str,
        params: &Value,
        started: Value,
    ) -> Result<Value, Failure> {
        const METHOD: &str = "sessions.list";
        let inner = self.inner.lock().map_err(unavailable)?;
        let context = device_context(&find_device(&inner, via, peer)?);
        policy::authorize(&context, METHOD, params)?;
        let mut scoped = json!({
            "sessions": inner.catalog["sessions"].clone(),
            "monoSessions": started["monoSessions"].clone(),
        });
        drop(inner);
        policy::filter_reply(&context, METHOD, &mut scoped);
        let started = match scoped["monoSessions"].take() {
            Value::Array(cards) => cards,
            _ => Vec::new(),
        };
        let all = merged_sessions(&scoped["sessions"], started);
        Ok(session_page(&all, params))
    }

    /// A phone starts watching a conversation. The app sends its state, then
    /// every change, until the phone goes or the watch is stopped.
    pub(super) async fn watch(
        &self,
        peer: &str,
        request: Value,
        sink: WatchSink,
    ) -> Result<(), String> {
        self.watch_from(DeviceKind::Phone, peer, request, sink)
            .await
            .map_err(|failure| failure.error)
    }

    /// `watch` for a web device, as `handle_web` is to `handle`.
    pub(super) async fn watch_web(
        &self,
        peer: &str,
        request: Value,
        sink: WatchSink,
    ) -> Result<(), Failure> {
        self.watch_from(DeviceKind::Web, peer, request, sink).await
    }

    async fn watch_from(
        &self,
        via: DeviceKind,
        peer: &str,
        request: Value,
        sink: WatchSink,
    ) -> Result<(), Failure> {
        let mut audited = None;
        let result = self
            .watch_call_from(via, peer, &request, sink, &mut audited)
            .await;
        // Recorded with no lock held: the log may write a file.
        if let Some((context, mut event)) = audited {
            // Still Ok here: no core refusal, so the app answered.
            event.from_app = event.outcome == Outcome::Ok;
            event.outcome = outcome_of(event.outcome, &result);
            audit::record(&context, &event);
        }
        result
    }

    /// `watch` without the audit record, as `handle_call` is to `handle`.
    async fn watch_call_from(
        &self,
        via: DeviceKind,
        peer: &str,
        request: &Value,
        sink: WatchSink,
        audited: &mut Option<(DeviceContext, AuditEvent)>,
    ) -> Result<(), Failure> {
        if request["version"] != VERSION {
            return Err("Update zptah on both devices".into());
        }
        if request["method"] != "conversation.watch" {
            return Err(unsupported());
        }
        let params = &request["params"];
        let conversation = params["conversationId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 256)
            .ok_or("Missing workspace item")?
            .to_string();
        let id = uuid::Uuid::new_v4().to_string();
        let context = {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            check_enabled(&inner, via)?;
            let device = find_device(&inner, via, peer)?;
            let context = device_context(&device);
            *audited = Some((
                context.clone(),
                audit_event(&device, "conversation.watch", request),
            ));
            if let Err(denial) = policy::authorize(&context, "conversation.watch", params) {
                mark_denied(audited, &denial);
                return Err(denial.into());
            }
            inner.watches.retain(|_, watch| !watch.sink.is_closed());
            if inner
                .watches
                .values()
                .filter(|watch| watch.peer == peer)
                .count()
                >= MAX_WATCHES_PER_DEVICE
            {
                return Err(busy());
            }
            inner.watches.insert(
                id.clone(),
                Watcher {
                    peer: peer.into(),
                    via,
                    sink: sink.clone(),
                },
            );
            context
        };
        let (accept, accepted) = oneshot::channel();
        let start = Event::Watch(WatchStart {
            id: id.clone(),
            conversation_id: conversation,
            tail: params["tail"].as_u64(),
            from: params["from"]
                .as_str()
                .filter(|from| from.len() <= 256)
                .map(Into::into),
            incremental: params["incremental"] == true,
            device: context,
            accept,
        });
        let accepted = if self.events.try_send(start).is_ok() {
            tokio::time::timeout(REPLY_WAIT, accepted)
                .await
                .map_err(|_| Failure::from("Desktop did not answer"))
                .and_then(|result| result.map_err(|_| Failure::from("Desktop is unavailable")))
                .and_then(|result| result)
        } else {
            Err(Failure::from("Desktop is unavailable"))
        };
        if let Err(error) = accepted {
            if let Ok(mut inner) = self.inner.lock() {
                inner.watches.remove(&id);
            }
            return Err(error);
        }
        // End the watch with the phone or the host, whichever goes first.
        let host = self.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = sink.closed() => break,
                    _ = tokio::time::sleep(Duration::from_secs(5)) => {
                        if !host.inner.lock().is_ok_and(|inner| inner.watches.contains_key(&id)) {
                            break;
                        }
                    }
                }
            }
            if let Ok(mut inner) = host.inner.lock() {
                inner.watches.remove(&id);
            }
            let _ = host.events.send(Event::WatchStop(id)).await;
        });
        Ok(())
    }

    pub(super) fn router_config(&self) -> bool {
        self.inner.lock().is_ok_and(|inner| {
            inner.config.enabled && inner.config.open_router && inner.endpoint.is_some()
        })
    }
    pub(super) fn router_result(&self, address: Option<Address>, status: String) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.router_address = address;
            inner.router_status = status;
        }
    }
    pub(super) fn router_claim(&self) -> bool {
        self.inner
            .lock()
            .is_ok_and(|mut inner| !std::mem::replace(&mut inner.router_started, true))
    }
    pub(super) fn is_shut_down(&self) -> bool {
        self.shut_down.load(Ordering::SeqCst)
    }
}

/// Whether the transport `via` is switched on: QUIC phones need `enabled`, web
/// devices need `web_enabled`, and neither depends on the other.
fn check_enabled(inner: &Inner, via: DeviceKind) -> Result<(), String> {
    match via {
        DeviceKind::Phone if !inner.config.enabled => Err("Mobile access disabled".into()),
        DeviceKind::Web if !inner.config.web_enabled => Err("Web access disabled".into()),
        DeviceKind::Peer if !inner.config.web_enabled || !inner.config.peers.enabled => {
            Err("Desktop peers disabled".into())
        }
        _ => Ok(()),
    }
}

/// The paired device with this fingerprint that belongs to the transport: a
/// QUIC phone is never found through the web path, nor a web device through QUIC.
/// The refusal for a method the transport does not serve, with its code.
fn unsupported() -> Failure {
    policy::Denial::new(policy::Code::Unsupported).into()
}

/// The refusal for a full desktop (too many requests or watches).
fn busy() -> Failure {
    policy::Denial::new(policy::Code::Busy).into()
}

/// A refusal because the device is no longer admitted. Keeps `text`, the
/// words the phones already see.
fn revoked(text: &str) -> Failure {
    Failure::coded(policy::Code::Revoked.as_str(), text)
}

fn find_device(inner: &Inner, via: DeviceKind, peer: &str) -> Result<Device, Failure> {
    inner
        .config
        .devices
        .iter()
        .find(|device| device.fingerprint == peer && device.kind == via)
        .cloned()
        .ok_or_else(|| revoked("Device revoked or not paired"))
}

/// Ends every open watch of the device behind `peer`, as its selection,
/// permission or pairing changed. The phone reopens, and the app checks the
/// new access again.
fn close_device_watches(inner: &mut Inner, peer: &str) {
    inner.watches.retain(|_, watch| watch.peer != peer);
}

/// What the audit log records of a call: who, how and which method, never the
/// parameters.
fn audit_event(device: &Device, method: &str, request: &Value) -> AuditEvent {
    AuditEvent::for_call(
        &device.fingerprint,
        match device.kind {
            DeviceKind::Phone => Transport::Quic,
            DeviceKind::Web => Transport::Web,
            DeviceKind::Peer => Transport::Peer,
        },
        method,
        request,
    )
}

impl MobileHost {
    /// Answers `device.selection`. A narrower selection is written into the
    /// device's row first; the device's watches end only once it is saved. A
    /// save failure leaves the config and the watches as they were.
    fn answer_selection(
        &self,
        inner: &mut Inner,
        peer: &str,
        answer: policy::SelectionAnswer,
    ) -> Result<Value, String> {
        if let Some(selection) = answer.narrowed {
            self.apply_selection(inner, peer, selection)?;
        }
        Ok(answer.reply)
    }

    /// Writes `selection` into the row of `peer` and ends its watches.
    fn apply_selection(
        &self,
        inner: &mut Inner,
        peer: &str,
        selection: policy::Selection,
    ) -> Result<(), String> {
        let mut config = inner.config.clone();
        let device = config
            .devices
            .iter_mut()
            .find(|device| device.fingerprint == peer)
            .ok_or("Device revoked or not paired")?;
        device.projects = selection.projects;
        device.monos = selection.monos;
        let (id, projects) = (device.id.clone(), device.projects.clone());
        self.save(&config)?;
        inner.config = config;
        close_device_watches(inner, peer);
        if let Some(projects) = projects {
            self.terminals.kill_unselected(&id, &projects);
        }
        Ok(())
    }

    /// The published projects and Monos, without the sessions.
    fn selection_catalog(inner: &Inner) -> Value {
        json!({"projects": inner.catalog["projects"].clone(), "monos": inner.catalog["monos"].clone()})
    }

    /// `device.selection` of a web device. A change that only removes is
    /// applied at once, by a read or a control device. A change that adds
    /// needs a control device and a fresh single-use ticket that the web
    /// server confirms; it applies at once and is shown to the owner.
    async fn web_selection(&self, peer: &str, params: &Value) -> Result<Value, Failure> {
        let request = super::selection::parse(params)?;
        let secret = &self.selection.secret;
        let device = {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            check_enabled(&inner, DeviceKind::Web)?;
            let device = find_device(&inner, DeviceKind::Web, peer)?;
            let catalog = Self::selection_catalog(&inner);
            let plan =
                super::selection::plan(&device_context(&device), &request, &catalog, secret)?;
            let can_widen = device.permission == Permission::Control;
            if !plan.widens {
                if plan.changed {
                    self.apply_selection(&mut inner, peer, plan.selection.clone())?;
                    audit_device(
                        audit::Lifecycle::SelectionNarrow,
                        &device,
                        Some(&super::selection::narrow_detail(
                            &device_context(&device),
                            &plan.selection,
                        )),
                    );
                }
                return Ok(super::selection::reply(
                    &plan.selection,
                    can_widen,
                    &catalog,
                    secret,
                ));
            }
            if !can_widen {
                return Err(policy::Code::ReadOnly.failure());
            }
            device
        };
        // Widening. The checks come before the server is asked.
        let refuse = |detail: &str, code: policy::Code| {
            audit_device(
                audit::Lifecycle::SelectionWidenRefused,
                &device,
                Some(detail),
            );
            code.failure()
        };
        let Some(ticket) = request.ticket.clone().filter(|ticket| !ticket.is_empty()) else {
            return Err(refuse("no ticket", policy::Code::FreshRequired));
        };
        let Some(server_id) = device.server_device_id.clone() else {
            return Err(refuse("ticket rejected", policy::Code::FreshRequired));
        };
        if !self.verify_ticket(server_id, ticket).await {
            return Err(refuse("ticket rejected", policy::Code::FreshRequired));
        }
        // The device may have been revoked or lowered, or the selection may
        // have changed, while the server answered: decide again from now.
        let (reply, plan) = {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            check_enabled(&inner, DeviceKind::Web)?;
            let device = find_device(&inner, DeviceKind::Web, peer)?;
            if device.permission != Permission::Control {
                return Err(policy::Code::ReadOnly.failure());
            }
            let catalog = Self::selection_catalog(&inner);
            let plan =
                super::selection::plan(&device_context(&device), &request, &catalog, secret)?;
            if plan.changed {
                self.apply_selection(&mut inner, peer, plan.selection.clone())?;
                // A widening that also removes something gets the narrowing line too: the
                // widening line names only what was added.
                if super::selection::narrows(&device_context(&device), &plan.selection) {
                    audit_device(
                        audit::Lifecycle::SelectionNarrow,
                        &device,
                        Some(&super::selection::narrow_detail(
                            &device_context(&device),
                            &plan.selection,
                        )),
                    );
                }
            }
            (
                super::selection::reply(&plan.selection, true, &catalog, secret),
                plan,
            )
        };
        if plan.widens {
            audit_device(
                audit::Lifecycle::SelectionWiden,
                &device,
                Some(&plan.summary),
            );
            self.web
                .record_access_change(super::web_link::AccessChange {
                    at: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_secs()),
                    device_id: device.id.clone(),
                    device_name: device.name.clone(),
                    text: super::selection::change_text(&device.name, &plan.summary),
                });
            self.web.command(LinkCommand::Resend {
                fingerprint: device.fingerprint.clone(),
            });
        }
        Ok(reply)
    }

    /// Whether the web server accepted (and consumed) `ticket` for the grant
    /// `server_device_id`. Off the async worker, with no lock held.
    async fn verify_ticket(&self, server_device_id: String, ticket: String) -> bool {
        let fake = self
            .selection
            .verifier
            .lock()
            .ok()
            .and_then(|verifier| verifier.clone());
        let host = self.clone();
        tokio::task::spawn_blocking(move || match fake {
            Some(verify) => verify(server_device_id, ticket),
            None => host.verify_ticket_blocking(&server_device_id, &ticket),
        })
        .await
        .unwrap_or(false)
    }

    fn verify_ticket_blocking(&self, server_device_id: &str, ticket: &str) -> bool {
        // Read the store directly, as `report_async` does.
        let Ok(database) = self.web_database() else {
            return false;
        };
        let Ok(Some(identity)) =
            identity_store::load_web(&database, &identity_store::web_account_for(&self.path))
        else {
            return false;
        };
        let Ok(base) = desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions)) else {
            return false;
        };
        desktop_api::verify_selection_ticket(
            &base,
            &identity.desktop_token,
            server_device_id,
            ticket,
        )
    }

    /// Replaces the server call that checks a selection ticket.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_ticket_verifier(
        &self,
        verifier: impl Fn(String, String) -> bool + Send + Sync + 'static,
    ) {
        *self
            .selection
            .verifier
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(verifier));
    }

    /// `device.confirm` and `device.deny` of a web device: the confirmed device
    /// `approver` answers a device that waits on this desktop. The desktop stays
    /// the authority: this only calls [`Self::web_confirm_by`] and
    /// [`Self::web_deny_by`], which write the row, audit it and report the grant
    /// state to the server (so the desktop can revoke it later like any other).
    ///
    /// The cheap local checks come first (a command id, a free slot, a target
    /// that is not the caller and is waiting), so a ticket the server consumed
    /// is never wasted on a call the host would refuse anyway. Both answers
    /// need a ticket bound to the decision. A device confirmed here gets Read
    /// and a copy of the approver's selection: it can never see more than its
    /// approver, and Control stays a decision on the desktop.
    async fn web_approve(
        &self,
        approver: &Device,
        peer: &str,
        method: &str,
        request: &Value,
        params: &Value,
    ) -> Result<Value, Failure> {
        let decision = if method == "device.confirm" {
            "confirm"
        } else {
            "deny"
        };
        request["id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .ok_or("Missing command ID")?;
        if self.pending.load(Ordering::SeqCst) >= MAX_PENDING {
            return Err(busy());
        }
        let target_id = params["deviceId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .ok_or("Invalid mobile parameters")?
            .to_owned();
        if approver
            .server_device_id
            .as_deref()
            .is_some_and(|id| id.eq_ignore_ascii_case(&target_id))
        {
            return Err(Failure::coded(
                policy::Code::Forbidden.as_str(),
                "A device cannot answer for itself",
            ));
        }
        let fingerprint = self
            .web
            .pending()
            .list()
            .into_iter()
            .find(|(_, grant)| grant.server_device_id.eq_ignore_ascii_case(&target_id))
            .map(|(fingerprint, _)| fingerprint)
            .ok_or_else(|| {
                Failure::coded(
                    policy::Code::NotFound.as_str(),
                    "That device is not waiting for confirmation",
                )
            })?;
        let named: String = target_id.chars().take(64).collect();
        let refuse = |detail: &str| {
            audit_device(
                audit::Lifecycle::ApproveTicketRefused,
                approver,
                Some(&format!("{detail} {decision} target={named}")),
            );
            policy::Code::FreshRequired.failure()
        };
        let ticket = params["ticket"]
            .as_str()
            .filter(|ticket| !ticket.is_empty() && ticket.len() <= 4096)
            .ok_or_else(|| refuse("no ticket"))?
            .to_owned();
        let approver_id = approver
            .server_device_id
            .clone()
            .ok_or_else(|| refuse(TicketCheck::NoIdentity.reason()))?;
        let host = self.clone();
        let check = {
            let target_id = target_id.clone();
            tokio::task::spawn_blocking(move || {
                host.verify_approve_ticket_blocking(&approver_id, &ticket, &target_id, decision)
            })
            .await
            .unwrap_or(TicketCheck::Unreachable)
        };
        if !check.accepted() {
            return Err(refuse(check.reason()));
        }
        // Looked up and authorised again: the approver may have been revoked
        // or lowered while the server answered.
        let row = {
            let inner = self.inner.lock().map_err(unavailable)?;
            check_enabled(&inner, DeviceKind::Web)?;
            let row = find_device(&inner, DeviceKind::Web, peer)?;
            policy::authorize(&device_context(&row), method, params).map_err(Failure::from)?;
            row
        };
        if decision == "confirm" {
            self.web_confirm_by(
                &fingerprint,
                Permission::Read,
                row.projects.clone(),
                row.monos.clone(),
                Some(&row),
            )?;
        } else {
            self.web_deny_by(&fingerprint, Some(&row))?;
        }
        Ok(Value::Null)
    }

    /// The passkey gate of a web `mono.reset` or `mono.delete`: the ticket must be
    /// present, bound to this Mono and this action ([`mono_ticket_binding`]) and
    /// accepted by the server (off the lock and off the async worker). Every
    /// refusal is audited with a fixed reason, never the ticket. The device is
    /// then looked up and authorised again, since it may have been revoked,
    /// lowered or narrowed while the server answered.
    async fn verify_mono_reset(
        &self,
        device: &Device,
        peer: &str,
        method: &str,
        params: &Value,
    ) -> Result<DeviceContext, Failure> {
        // Which Mono is in the detail (an id, never the ticket).
        let named: String = params["monoId"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(64)
            .collect();
        let refuse = |detail: &str| {
            audit_device(
                if method == "mono.delete" {
                    audit::Lifecycle::MonoDeleteTicketRefused
                } else {
                    audit::Lifecycle::MonoResetTicketRefused
                },
                device,
                Some(&format!("{detail} mono={named}")),
            );
            policy::Code::FreshRequired.failure()
        };
        let ticket = params["ticket"]
            .as_str()
            .filter(|ticket| !ticket.is_empty() && ticket.len() <= 4096)
            .ok_or_else(|| refuse("no ticket"))?
            .to_owned();
        let binding = mono_ticket_binding(method, params["monoId"].as_str().unwrap_or_default())
            .ok_or_else(|| refuse("no mono"))?;
        let server_id = device
            .server_device_id
            .clone()
            .ok_or_else(|| refuse(TicketCheck::NoIdentity.reason()))?;
        let host = self.clone();
        let check = tokio::task::spawn_blocking(move || {
            host.verify_mono_reset_ticket_blocking(&server_id, &ticket, &binding)
        })
        .await
        .unwrap_or(TicketCheck::Unreachable);
        if !check.accepted() {
            return Err(refuse(check.reason()));
        }
        let inner = self.inner.lock().map_err(unavailable)?;
        check_enabled(&inner, DeviceKind::Web)?;
        let device = find_device(&inner, DeviceKind::Web, peer)?;
        let context = device_context(&device);
        policy::authorize(&context, method, params).map_err(Failure::from)?;
        Ok(context)
    }

    /// The passkey gate of a web `mono.browserUpdate` that raises a Mono's
    /// browser settings, or of a `session.configure` that sets a Mono's chat to
    /// Full access: the same rules as [`Self::verify_mono_reset`], with a
    /// ticket of its own kind bound to the Mono (a reset ticket is never
    /// accepted here). No desktop opt-in is read: the passkey is the gate.
    async fn verify_mono_browser(
        &self,
        device: &Device,
        peer: &str,
        method: &str,
        params: &Value,
    ) -> Result<DeviceContext, Failure> {
        let named: String = ticket_scope(method, params).chars().take(64).collect();
        let refuse = |detail: &str| {
            audit_device(
                audit::Lifecycle::MonoBrowserTicketRefused,
                device,
                Some(&format!("{detail} mono={named}")),
            );
            policy::Code::FreshRequired.failure()
        };
        if names_two_monos(params) {
            refuse("two monos");
            return Err(policy::Code::Forbidden.failure());
        }
        let ticket = params["ticket"]
            .as_str()
            .filter(|ticket| !ticket.is_empty() && ticket.len() <= 4096)
            .ok_or_else(|| refuse("no ticket"))?
            .to_owned();
        let mono_id = ticket_scope(method, params).to_owned();
        let server_id = device
            .server_device_id
            .clone()
            .ok_or_else(|| refuse(TicketCheck::NoIdentity.reason()))?;
        let host = self.clone();
        let check = tokio::task::spawn_blocking(move || {
            host.verify_mono_browser_ticket_blocking(&server_id, &ticket, &mono_id)
        })
        .await
        .unwrap_or(TicketCheck::Unreachable);
        if !check.accepted() {
            return Err(refuse(check.reason()));
        }
        let inner = self.inner.lock().map_err(unavailable)?;
        check_enabled(&inner, DeviceKind::Web)?;
        let device = find_device(&inner, DeviceKind::Web, peer)?;
        let context = device_context(&device);
        policy::authorize(&context, method, params).map_err(Failure::from)?;
        Ok(context)
    }

    /// Whether the web server accepted (and consumed) the passkey `ticket` of
    /// the grant `server_device_id` for raising `mono_id`'s browser settings.
    fn verify_mono_browser_ticket_blocking(
        &self,
        server_device_id: &str,
        ticket: &str,
        mono_id: &str,
    ) -> TicketCheck {
        let fake = self
            .selection
            .mono_browser_verifier
            .lock()
            .ok()
            .and_then(|verifier| verifier.clone());
        if let Some(verify) = fake {
            return verify(
                server_device_id.to_owned(),
                ticket.to_owned(),
                mono_id.to_owned(),
            );
        }
        let Ok(database) = self.web_database() else {
            return TicketCheck::NoIdentity;
        };
        let Ok(Some(identity)) =
            identity_store::load_web(&database, &identity_store::web_account_for(&self.path))
        else {
            return TicketCheck::NoIdentity;
        };
        let Ok(base) = desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions)) else {
            return TicketCheck::NoIdentity;
        };
        desktop_api::verify_mono_browser_ticket(
            &base,
            &identity.desktop_token,
            server_device_id,
            ticket,
            mono_id,
        )
    }

    /// Replaces the server call that checks a Mono browser setup ticket:
    /// `(server device id, ticket, Mono id)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_mono_browser_ticket_verifier(
        &self,
        verifier: impl Fn(String, String, String) -> TicketCheck + Send + Sync + 'static,
    ) {
        *self
            .selection
            .mono_browser_verifier
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(verifier));
    }

    /// Whether the web server accepted (and consumed) the `ticket` of the grant
    /// `server_device_id` for answering the pending device `target` with
    /// `decision`. Blocking: the caller is on a blocking thread with no lock held.
    fn verify_approve_ticket_blocking(
        &self,
        server_device_id: &str,
        ticket: &str,
        target: &str,
        decision: &str,
    ) -> TicketCheck {
        let fake = self
            .selection
            .approve_verifier
            .lock()
            .ok()
            .and_then(|verifier| verifier.clone());
        if let Some(verify) = fake {
            return verify(
                server_device_id.to_owned(),
                ticket.to_owned(),
                target.to_owned(),
                decision.to_owned(),
            );
        }
        let Ok(database) = self.web_database() else {
            return TicketCheck::NoIdentity;
        };
        let Ok(Some(identity)) =
            identity_store::load_web(&database, &identity_store::web_account_for(&self.path))
        else {
            return TicketCheck::NoIdentity;
        };
        let Ok(base) = desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions)) else {
            return TicketCheck::NoIdentity;
        };
        desktop_api::verify_approve_ticket(
            &base,
            &identity.desktop_token,
            server_device_id,
            ticket,
            target,
            decision,
        )
    }

    /// Replaces the server call that checks an approval ticket: `(approver
    /// server device id, ticket, target server device id, decision)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_approve_ticket_verifier(
        &self,
        verifier: impl Fn(String, String, String, String) -> TicketCheck + Send + Sync + 'static,
    ) {
        *self
            .selection
            .approve_verifier
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(verifier));
    }

    /// Whether the web server accepted (and consumed) the passkey `ticket` of
    /// the grant `server_device_id` for resetting `mono_id`. Blocking: the
    /// caller is on a blocking thread with no lock held.
    fn verify_mono_reset_ticket_blocking(
        &self,
        server_device_id: &str,
        ticket: &str,
        mono_id: &str,
    ) -> TicketCheck {
        let fake = self
            .selection
            .mono_reset_verifier
            .lock()
            .ok()
            .and_then(|verifier| verifier.clone());
        if let Some(verify) = fake {
            return verify(
                server_device_id.to_owned(),
                ticket.to_owned(),
                mono_id.to_owned(),
            );
        }
        let Ok(database) = self.web_database() else {
            return TicketCheck::NoIdentity;
        };
        let Ok(Some(identity)) =
            identity_store::load_web(&database, &identity_store::web_account_for(&self.path))
        else {
            return TicketCheck::NoIdentity;
        };
        let Ok(base) = desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions)) else {
            return TicketCheck::NoIdentity;
        };
        desktop_api::verify_mono_reset_ticket(
            &base,
            &identity.desktop_token,
            server_device_id,
            ticket,
            mono_id,
        )
    }

    /// Replaces the server call that checks a Mono reset ticket: `(server
    /// device id, ticket, Mono id)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_mono_reset_ticket_verifier(
        &self,
        verifier: impl Fn(String, String, String) -> TicketCheck + Send + Sync + 'static,
    ) {
        *self
            .selection
            .mono_reset_verifier
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(verifier));
    }

    /// Whether the web server accepted (and consumed) the passkey `ticket` of
    /// the grant `server_device_id` for opening a terminal in `project_id`.
    /// Blocking: the caller is on a blocking thread with no lock held. Any
    /// failure, a missing token included, is `false`.
    pub(super) fn verify_terminal_ticket_blocking(
        &self,
        server_device_id: &str,
        ticket: &str,
        project_id: &str,
    ) -> TicketCheck {
        let fake = self
            .selection
            .terminal_verifier
            .lock()
            .ok()
            .and_then(|verifier| verifier.clone());
        if let Some(verify) = fake {
            return verify(
                server_device_id.to_owned(),
                ticket.to_owned(),
                project_id.to_owned(),
            );
        }
        let Ok(database) = self.web_database() else {
            return TicketCheck::NoIdentity;
        };
        let Ok(Some(identity)) =
            identity_store::load_web(&database, &identity_store::web_account_for(&self.path))
        else {
            return TicketCheck::NoIdentity;
        };
        let Ok(base) = desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions)) else {
            return TicketCheck::NoIdentity;
        };
        desktop_api::verify_terminal_ticket(
            &base,
            &identity.desktop_token,
            server_device_id,
            ticket,
            project_id,
        )
    }

    /// Replaces the server call that checks a terminal ticket: `(server
    /// device id, ticket, project id)`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_terminal_ticket_verifier(
        &self,
        verifier: impl Fn(String, String, String) -> TicketCheck + Send + Sync + 'static,
    ) {
        *self
            .selection
            .terminal_verifier
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(verifier));
    }

    fn web_database(&self) -> Result<PathBuf, String> {
        self.path
            .parent()
            .and_then(crate::accounts::database_for)
            .ok_or_else(|| identity_store::UNAVAILABLE.to_owned())
    }

    /// The web link's sealed identity. `Ok(None)` means none was saved.
    pub(crate) fn load_web_identity(&self) -> Result<Option<identity_store::WebIdentity>, String> {
        let identity = identity_store::load_web(
            &self.web_database()?,
            &identity_store::web_account_for(&self.path),
        )?;
        match &identity {
            Some(identity) => self.web.remember(identity),
            None => self.web.forget_facts(),
        }
        Ok(identity)
    }

    /// Like `load_web_identity`, but leaves the cached facts alone, so a
    /// background reader cannot bring back what Unpair wiped meanwhile.
    pub(crate) fn read_web_identity_quietly(
        &self,
    ) -> Result<Option<identity_store::WebIdentity>, String> {
        identity_store::load_web(
            &self.web_database()?,
            &identity_store::web_account_for(&self.path),
        )
    }

    /// Seals the web identity. Its token never goes to `mobile-access.json`.
    pub(crate) fn save_web_identity(
        &self,
        identity: &identity_store::WebIdentity,
    ) -> Result<(), String> {
        identity_store::save_web(
            &self.web_database()?,
            &identity_store::web_account_for(&self.path),
            identity,
        )?;
        self.web.remember(identity);
        Ok(())
    }

    /// Seals the peer token of the pair `peer_id` (a primary's link to one executor). Never
    /// written to `mobile-access.json` or to `peer-links`.
    pub fn save_peer_token(&self, peer_id: &str, token: &str) -> Result<(), String> {
        identity_store::save_peer_token(
            &self.web_database()?,
            &identity_store::peer_account_for(&self.path, peer_id),
            token,
        )
    }

    /// The sealed peer token of the pair `peer_id`, `Ok(None)` when there is none.
    pub fn load_peer_token(&self, peer_id: &str) -> Result<Option<Zeroizing<String>>, String> {
        identity_store::load_peer_token(
            &self.web_database()?,
            &identity_store::peer_account_for(&self.path, peer_id),
        )
    }

    /// Removes the sealed peer token of the pair `peer_id`.
    pub fn wipe_peer_token(&self, peer_id: &str) -> Result<(), String> {
        identity_store::wipe_peer_token(
            &self.web_database()?,
            &identity_store::peer_account_for(&self.path, peer_id),
        )
    }

    /// What a primary needs to dial an executor: this desktop's own key and ids from the sealed web
    /// identity. `Ok(None)` when the desktop is not paired with the web server.
    pub fn primary_identity(&self) -> Result<Option<super::peer_link::PrimaryIdentity>, String> {
        let Some(identity) = self.read_web_identity_quietly()? else {
            return Ok(None);
        };
        let base = desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions))?;
        Ok(Some(super::peer_link::PrimaryIdentity {
            static_private: Zeroizing::new(identity.static_private),
            static_public: identity.static_public,
            desktop_id: identity.desktop_id.clone(),
            desktop_token: Zeroizing::new(identity.desktop_token.clone()),
            base,
            name: self.web.desktop_name(),
        }))
    }

    /// Reads the sealed web identity once into the facts `web_status` shows.
    /// Blocking (a database read): call it off the UI thread. The app does so
    /// at start through `web_link::start`.
    pub fn web_refresh_identity(&self) -> Result<(), String> {
        self.load_web_identity().map(|_| ())
    }
}

/// The server-side id of the grant behind a row, as reported back.
type Report = (String, &'static str, Option<Permission>);

impl MobileHost {
    /// Starts a pairing with the web server at `host_url`: shows a user code
    /// and a link whose `#fp=` fragment carries this desktop's key fingerprint.
    /// Blocking (an HTTP call). Refused while a web identity exists.
    pub fn web_pair_start(&self, host_url: &str, machine_name: &str) -> Result<PairTicket, String> {
        self.web_pair_start_with(host_url, machine_name, cfg!(debug_assertions))
    }

    pub(super) fn web_pair_start_with(
        &self,
        host_url: &str,
        machine_name: &str,
        allow_insecure_localhost: bool,
    ) -> Result<PairTicket, String> {
        use rand::RngCore;
        use sha2::{Digest, Sha256};
        let base = desktop_api::base_url(host_url, allow_insecure_localhost)?;
        if self.web.is_paired() {
            return Err("Unpair first".into());
        }
        match self.load_web_identity() {
            Ok(Some(_)) => return Err("Unpair first".into()),
            Ok(None) => {}
            // A damaged identity counts as a reinstall: pairing replaces it.
            Err(error) if error == identity_store::WEB_UNREADABLE => {}
            Err(error) => return Err(error),
        }
        let (private, public) = super::web_link::noise::generate_static()?;
        let private = Zeroizing::new(private);
        let mut verifier = Zeroizing::new([0u8; 32]);
        rand::rng().fill_bytes(&mut *verifier);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(*verifier));
        let machine_name = clip_name(machine_name);
        let machine_name = if machine_name.is_empty() {
            clip_name(&name())
        } else {
            machine_name
        };
        let started = desktop_api::pair_start(
            &base,
            &URL_SAFE_NO_PAD.encode(public),
            &machine_name,
            &challenge,
        )?;
        let code_ok = !started.user_code.is_empty()
            && started.user_code.len() <= 16
            && started
                .user_code
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-');
        // The confirmation code is shown to the user: plain short text only.
        let confirmation_ok = !started.confirmation_code.is_empty()
            && started.confirmation_code.len() <= 16
            && started
                .confirmation_code
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !code_ok || !confirmation_ok {
            return Err("The web server sent an invalid pairing code".into());
        }
        let fingerprint = super::web_link::noise::fingerprint(&public);
        let ticket = PairTicket {
            link: format!("{base}/pair/{}#fp={fingerprint}", started.user_code),
            user_code: started.user_code,
            confirmation_code: started.confirmation_code,
            fingerprint,
            expires_at: now().saturating_add(started.expires_in),
            interval: started.interval,
        };
        *self.web.pairing() = Some(super::web_link::Pairing {
            id: self.web.next_pairing_id(),
            device_code: started.device_code,
            verifier,
            private,
            public,
            base,
            machine_name,
            not_before: None,
        });
        Ok(ticket)
    }

    /// Asks the web server whether the pairing was approved. Blocking; call
    /// it every `PairTicket::interval` seconds. On approval the identity is
    /// sealed, the web link is switched on and started.
    pub fn web_pair_poll(&self) -> Result<PairPoll, String> {
        use super::web_link::desktop_api::PollOutcome;
        let (id, base, device_code, verifier) = {
            let guard = self.web.pairing();
            let pairing = guard.as_ref().ok_or("No pairing in progress")?;
            if pairing
                .not_before
                .is_some_and(|until| std::time::Instant::now() < until)
            {
                return Ok(PairPoll::Pending);
            }
            (
                pairing.id,
                pairing.base.clone(),
                pairing.device_code.clone(),
                Zeroizing::new(URL_SAFE_NO_PAD.encode(*pairing.verifier)),
            )
        };
        let outcome = desktop_api::pair_poll(&base, &device_code, &verifier)?;
        let still_current = |pairing: &Option<super::web_link::Pairing>| {
            pairing.as_ref().is_some_and(|p| p.id == id)
        };
        match outcome {
            PollOutcome::Pending => Ok(PairPoll::Pending),
            PollOutcome::SlowDown { retry_after } => {
                if let Some(pairing) = self.web.pairing().as_mut().filter(|p| p.id == id) {
                    let wait = retry_after.unwrap_or(3).clamp(1, 60);
                    pairing.not_before =
                        Some(std::time::Instant::now() + Duration::from_secs(wait));
                }
                Ok(PairPoll::Pending)
            }
            PollOutcome::Denied | PollOutcome::Expired => {
                let mut guard = self.web.pairing();
                if still_current(&guard) {
                    *guard = None;
                }
                Ok(if matches!(outcome, PollOutcome::Denied) {
                    PairPoll::Denied
                } else {
                    PairPoll::Expired
                })
            }
            PollOutcome::Approved(approval) => self.finish_pairing(id, &base, approval),
        }
    }

    fn finish_pairing(
        &self,
        id: u64,
        typed_base: &str,
        approval: super::web_link::desktop_api::Approval,
    ) -> Result<PairPoll, String> {
        let dev = cfg!(debug_assertions);
        let pairing = {
            let mut guard = self.web.pairing();
            if guard.as_ref().is_some_and(|p| p.id == id) {
                guard.take()
            } else {
                None
            }
        };
        // The server made a desktop for this pairing. If it cannot be used
        // (cancelled, or the answer names another host), give it back to the
        // host the user typed instead of leaving it behind.
        let undo = |base: &str| {
            let _ = desktop_api::delete_me(base, &approval.desktop_token, Duration::from_secs(8));
        };
        let Some(pairing) = pairing else {
            // Cancelled while the answer was on its way: give the desktop back
            // to the host the user typed, never to the one the answer names.
            undo(typed_base);
            return Err("The pairing was cancelled".into());
        };
        // The relay must be on the host the user typed, and its path id must be
        // this desktop's id: the server cannot move the token elsewhere.
        let relay_base = pairing.base.clone();
        let same_host = desktop_api::base_url(&approval.relay_url, dev)
            .is_ok_and(|base| base.eq_ignore_ascii_case(&relay_base));
        let same_id = desktop_api::relay_path_id(&approval.relay_url)
            .is_none_or(|id| id.eq_ignore_ascii_case(&approval.desktop_id));
        let valid_id = uuid::Uuid::parse_str(&approval.desktop_id).is_ok();
        if !(same_host && same_id && valid_id) {
            undo(&relay_base);
            return Err("The web server sent an invalid pairing".into());
        }
        // Stored: the canonical address (typed host, lowercase hyphenated id,
        // wss for https). The server's own string is only accepted when it is
        // that exact address; otherwise the canonical one is used anyway.
        let canonical_relay = match uuid::Uuid::parse_str(&approval.desktop_id).map(|id| {
            super::web_link::relay::relay_url(&relay_base, &id.hyphenated().to_string(), dev)
        }) {
            Ok(Ok(url)) => url,
            _ => {
                undo(&relay_base);
                return Err("The web server sent an invalid pairing".into());
            }
        };
        // A new pairing starts every device over: old web rows would skip the
        // re-confirmation a replaced pairing needs.
        if let Err(error) = self.remove_web_rows() {
            undo(&relay_base);
            return Err(error);
        }
        let handle = super::web_link::session::clean_name(&approval.handle);
        let identity = identity_store::WebIdentity {
            static_private: *pairing.private,
            static_public: pairing.public,
            desktop_id: approval.desktop_id.clone(),
            desktop_token: (*approval.desktop_token).clone(),
            // The full canonical address, built from the typed host and id.
            relay_url: canonical_relay,
            account_handle: Some(handle.clone()),
            desktop_name: Some(pairing.machine_name.clone()),
        };
        if let Err(error) = self.save_web_identity(&identity) {
            undo(&relay_base);
            return Err(error);
        }
        self.set_web_enabled(true)?;
        audit::record_lifecycle(
            audit::Lifecycle::Enroll,
            &approval.desktop_id,
            &super::web_link::noise::fingerprint(&identity.static_public),
            Transport::Web,
            Some("pair"),
        );
        Ok(PairPoll::Approved { account: handle })
    }

    /// Drops a pairing in progress. Nothing is sent: the server forgets it.
    pub fn web_pair_cancel(&self) {
        *self.web.pairing() = None;
    }

    /// Removes every web device row and its watches.
    fn remove_web_rows(&self) -> Result<(), String> {
        let mut inner = self.inner.lock().map_err(unavailable)?;
        self.remove_web_rows_locked(&mut inner, "repair")
    }

    /// Drops every web row, one audit line each with `detail` as the reason.
    fn remove_web_rows_locked(&self, inner: &mut Inner, detail: &str) -> Result<(), String> {
        let mut config = inner.config.clone();
        config
            .devices
            .retain(|device| device.kind != DeviceKind::Web);
        config.web_revoked.clear();
        if config.devices.len() != inner.config.devices.len()
            || !inner.config.web_revoked.is_empty()
        {
            self.save(&config)?;
            for row in inner
                .config
                .devices
                .iter()
                .filter(|device| device.kind == DeviceKind::Web)
            {
                audit_device(audit::Lifecycle::Revoke, row, Some(detail));
            }
            inner.config = config;
        }
        inner
            .watches
            .retain(|_, watch| watch.via != DeviceKind::Web);
        Ok(())
    }

    /// Reports a grant state to the server on a background thread, so the
    /// desktop's own action works while the server is offline. A report that
    /// fails is repeated by the next grant sync, which compares the server's
    /// state with the rows (`grants::plan`, `reconfirm`).
    fn report_async(
        &self,
        server_device_id: Option<String>,
        state: &'static str,
        permission: Option<Permission>,
    ) {
        let Some(server_device_id) = server_device_id else {
            return;
        };
        self.report_on_thread(server_device_id, state, permission, None);
    }

    /// Tells the server that the user denied `request`, so the device stops waiting. A report
    /// that fails is repeated by the next grant sync that still lists the request.
    fn report_denied(&self, request: PermissionRequest) {
        self.report_on_thread(
            request.server_device_id.clone(),
            "confirmed",
            Some(request.current),
            Some(request),
        );
    }

    fn report_on_thread(
        &self,
        server_device_id: String,
        state: &'static str,
        permission: Option<Permission>,
        denied: Option<PermissionRequest>,
    ) {
        let host = self.clone();
        let _ = std::thread::Builder::new()
            .name("monocode-web-report".into())
            .spawn(move || {
                // Read the store directly: this must not bring back the cached
                // facts of an identity that Unpair wipes meanwhile.
                let Ok(database) = host.web_database() else {
                    return;
                };
                let Ok(Some(identity)) = identity_store::load_web(
                    &database,
                    &identity_store::web_account_for(&host.path),
                ) else {
                    return;
                };
                let Ok(base) = desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions))
                else {
                    return;
                };
                let answer = desktop_api::report_grant_state(
                    &base,
                    &identity.desktop_token,
                    &server_device_id,
                    state,
                    permission,
                    denied.as_ref(),
                );
                if let (Some(request), Ok(desktop_api::Reported::Accepted)) = (&denied, &answer) {
                    host.web.denial_reported(request);
                }
                // The server revoked or deleted this grant: the next sync
                // drops the row instead of leaving it to report again.
                if answer == Ok(desktop_api::Reported::Gone) {
                    host.web.command(LinkCommand::SyncGrants);
                }
            });
    }

    /// Confirms the pending device with this fingerprint: writes its web row,
    /// moves its live session to ready and tells the server.
    pub fn web_confirm(
        &self,
        fingerprint: &str,
        permission: Permission,
        projects: Option<Vec<String>>,
        monos: Option<Vec<String>>,
    ) -> Result<Device, String> {
        self.web_confirm_by(fingerprint, permission, projects, monos, None)
    }

    /// [`Self::web_confirm`], answered by another web device (`approver`) rather
    /// than by the person at the desktop: the audit line says who.
    fn web_confirm_by(
        &self,
        fingerprint: &str,
        permission: Permission,
        projects: Option<Vec<String>>,
        monos: Option<Vec<String>>,
        approver: Option<&Device>,
    ) -> Result<Device, String> {
        let device = {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            let grant = self
                .web
                .pending()
                .get(fingerprint)
                .ok_or("Unknown device: it is not waiting for confirmation")?;
            if inner
                .config
                .devices
                .iter()
                .any(|device| device.fingerprint == fingerprint)
            {
                return Err("This device is already paired".into());
            }
            // One relay device id belongs to one row.
            let taken = inner.config.devices.iter().any(|device| {
                device.kind == DeviceKind::Web
                    && device
                        .server_device_id
                        .as_deref()
                        .is_some_and(|id| id.eq_ignore_ascii_case(&grant.server_device_id))
            });
            if taken {
                return Err("Another paired device already uses this web device id".into());
            }
            let device = Device {
                id: uuid::Uuid::new_v4().to_string(),
                name: super::web_link::session::clean_name(&grant.name),
                fingerprint: fingerprint.to_owned(),
                push: None,
                kind: DeviceKind::Web,
                permission,
                projects,
                monos,
                server_device_id: Some(grant.server_device_id),
                created_at: Some(now()),
                last_seen: None,
                accept_commands: false,
                read_sessions: false,
                accept_starts: false,
                accept_mono_create: false,
                created_monos: Vec::new(),
                accept_direct: false,
            };
            let mut config = inner.config.clone();
            config.devices.push(device.clone());
            self.save(&config)?;
            inner.config = config;
            self.web.pending().remove(fingerprint);
            device
        };
        let detail = approver.map(|approver| format!("approved_by:{}", approver.id));
        audit_device(audit::Lifecycle::Confirm, &device, detail.as_deref());
        self.web.command(LinkCommand::Confirm {
            fingerprint: fingerprint.to_owned(),
            device: Box::new(device.clone()),
        });
        self.report_async(
            device.server_device_id.clone(),
            "confirmed",
            Some(permission),
        );
        Ok(device)
    }

    /// Refuses the pending device: its live session ends and the server hears
    /// `revoked`.
    pub fn web_deny(&self, fingerprint: &str) -> Result<(), String> {
        self.web_deny_by(fingerprint, None)
    }

    /// [`Self::web_deny`], answered by another web device (`approver`).
    fn web_deny_by(&self, fingerprint: &str, approver: Option<&Device>) -> Result<(), String> {
        let detail = approver.map(|approver| format!("denied_by:{}", approver.id));
        let grant = self
            .web
            .pending()
            .get(fingerprint)
            .ok_or("Unknown device: it is not waiting for confirmation")?;
        {
            // Durable first: a lost report is repeated by the grant sync.
            let mut inner = self.inner.lock().map_err(unavailable)?;
            let mut config = inner.config.clone();
            note_revoked(&mut config, &grant.server_device_id);
            self.save(&config)?;
            inner.config = config;
            self.web.pending().remove(fingerprint);
        }
        audit::record_lifecycle(
            audit::Lifecycle::Deny,
            &grant.server_device_id,
            fingerprint,
            Transport::Web,
            detail.as_deref(),
        );
        self.web.command(LinkCommand::Deny {
            fingerprint: fingerprint.to_owned(),
        });
        self.report_async(Some(grant.server_device_id), "revoked", None);
        Ok(())
    }

    /// Removes a paired web device: its watches and live sessions end, and the
    /// server hears `revoked` (best effort, so it works offline).
    pub fn web_revoke(&self, device_id: &str) -> Result<(), String> {
        let removed = {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            let mut config = inner.config.clone();
            let position = config
                .devices
                .iter()
                .position(|device| device.id == device_id && device.kind == DeviceKind::Web)
                .ok_or("Unknown web device")?;
            let removed = config.devices.remove(position);
            if let Some(id) = &removed.server_device_id {
                note_revoked(&mut config, id);
            }
            self.save(&config)?;
            inner.config = config;
            close_device_watches(&mut inner, &removed.fingerprint);
            removed
        };
        audit_device(audit::Lifecycle::Revoke, &removed, None);
        cloud_policy::forget_device(device_id);
        // The shell dies with the revoke: before the link is told, so a hung
        // link cannot keep it alive.
        self.terminal_forget_device(&removed);
        self.web.drop_request(device_id);
        self.web.command(LinkCommand::Revoke {
            fingerprint: removed.fingerprint,
        });
        self.report_async(removed.server_device_id, "revoked", None);
        Ok(())
    }

    /// Decides a call again right before the app does something that cannot be undone: the request
    /// carries the device as it was when the host forwarded it, and it may have waited in the app's
    /// queue since. The stored device is looked up now and authorised with the same policy. One
    /// that still may, but whose permission or selection is not what it was, must confirm again.
    /// Answers the device as stored, for the audit line and the notice.
    pub fn authorize_again(
        &self,
        seen: &DeviceContext,
        method: &str,
        params: &Value,
    ) -> Result<Device, Failure> {
        let inner = self.inner.lock().map_err(unavailable)?;
        check_enabled(&inner, seen.kind)?;
        let device = inner
            .config
            .devices
            .iter()
            .find(|device| device.id == seen.id && device.kind == seen.kind)
            .cloned()
            .ok_or_else(|| revoked("Device revoked or not paired"))?;
        let now = device_context(&device);
        policy::authorize(&now, method, params).map_err(Failure::from)?;
        if now != *seen {
            return Err(policy::Code::FreshRequired.failure());
        }
        Ok(device)
    }

    /// Adds a Mono the device just created to its Mono selection, so the device
    /// can open and edit it. A device that sees every Mono (`None`) already can.
    /// Its watches are left alone: only an addition changed.
    pub fn grant_mono(
        &self,
        device_id: &str,
        kind: DeviceKind,
        mono_id: &str,
    ) -> Result<(), String> {
        let mut inner = self.inner.lock().map_err(unavailable)?;
        let mut config = inner.config.clone();
        let device = config
            .devices
            .iter_mut()
            .find(|device| device.id == device_id && device.kind == kind)
            .ok_or("Device revoked or not paired")?;
        let Some(monos) = device.monos.as_mut() else {
            return Ok(());
        };
        if monos.iter().any(|id| id == mono_id) {
            return Ok(());
        }
        monos.push(mono_id.to_owned());
        self.save(&config)?;
        inner.config = config;
        Ok(())
    }

    /// Sets what a paired device of `kind` may see and do, for a web device or
    /// a phone ("Your phones": the project selection). Only a row of that kind
    /// is changed: ids of different kinds are unrelated. Its watches end so the
    /// next request is checked against the new access; a web device also gets
    /// a fresh `state` and the server hears the permission.
    pub fn set_device_access(
        &self,
        device_id: &str,
        kind: DeviceKind,
        permission: Permission,
        projects: Option<Vec<String>>,
        monos: Option<Vec<String>>,
    ) -> Result<Device, String> {
        let device = {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            let mut config = inner.config.clone();
            let device = config
                .devices
                .iter_mut()
                .find(|device| device.id == device_id && device.kind == kind)
                .ok_or("Device revoked or not paired")?;
            device.permission = permission;
            device.projects = projects;
            device.monos = monos;
            let device = device.clone();
            self.save(&config)?;
            inner.config = config;
            close_device_watches(&mut inner, &device.fingerprint);
            device
        };
        // A shell needs Control and a project the device still shares.
        if device.permission != Permission::Control {
            self.terminals
                .kill_device(&device.id, terminal::Reason::Revoked);
            self.terminal_clear_toggle(&device.id);
        } else if let Some(projects) = &device.projects {
            self.terminals.kill_unselected(&device.id, projects);
        }
        audit_device(
            audit::Lifecycle::PermissionChange,
            &device,
            Some(super::web_link::desktop_api::permission_name(permission)),
        );
        if device.kind == DeviceKind::Web {
            self.web.drop_request(&device.id);
            self.web.command(LinkCommand::Resend {
                fingerprint: device.fingerprint.clone(),
            });
            self.report_async(
                device.server_device_id.clone(),
                "confirmed",
                Some(permission),
            );
        }
        Ok(device)
    }

    #[cfg(test)]
    pub(crate) fn web_link_for_test(&self) -> &super::web_link::WebLink {
        &self.web
    }

    /// Sends the web device with this row id a fresh `state`.
    fn resend_state(&self, device_id: &str) {
        let fingerprint = self.inner.lock().ok().and_then(|inner| {
            let mut rows = inner.config.devices.iter();
            rows.find(|device| device.id == device_id)
                .map(|device| device.fingerprint.clone())
        });
        if let Some(fingerprint) = fingerprint {
            self.web.command(LinkCommand::Resend { fingerprint });
        }
    }

    /// Answers a confirmed device's request for another permission. Approving
    /// applies it; denying keeps the permission, tells the device and the
    /// server, and hides the request until the server
    /// lists another one.
    pub fn web_answer_request(&self, device_id: &str, approve: bool) -> Result<(), String> {
        let request = self
            .web
            .request_for(device_id)
            .ok_or("There is no such permission request")?;
        if !approve {
            self.web.hide_request(&request);
            self.resend_state(device_id);
            self.report_denied(request);
            return Ok(());
        }
        let (projects, monos) = {
            let inner = self.inner.lock().map_err(unavailable)?;
            let device = inner
                .config
                .devices
                .iter()
                .find(|device| device.id == device_id && device.kind == DeviceKind::Web)
                .ok_or("Unknown web device")?;
            (device.projects.clone(), device.monos.clone())
        };
        self.set_device_access(
            device_id,
            DeviceKind::Web,
            request.requested,
            projects,
            monos,
        )
        .map(|_| ())
    }

    /// Unpairs the web link: tells the server (a few seconds at most), stops
    /// the link, wipes the sealed identity and every web device row. A re-pair
    /// resets the grants on the server to pending, so a stale confirmed row
    /// would otherwise skip the re-confirmation. Blocking. Safe to repeat.
    ///
    /// When the server does not confirm the deletion (unreachable, or it
    /// answered an error), nothing is wiped and this fails: the token is still
    /// valid on the server, so the identity stays sealed for another try, and
    /// the text tells the user the other way to revoke it. A server that says
    /// the token is already unknown or revoked (401, 404, or the 403 "Desktop
    /// token revoked", see `desktop_api::delete_me`) counts as done: the server
    /// side is unpaired, so only the local state is left to wipe. The relay's
    /// "revoked" state is not trusted for this (it also covers a blocked
    /// account, where the token is still live): the server is always asked.
    pub fn web_unpair(&self) -> Result<(), String> {
        self.unpair(true)
    }

    /// [`MobileHost::web_unpair`] without needing the server's answer: the
    /// local identity and rows are wiped even when the token could not be
    /// revoked there. For an explicit "unpair anyway" after the server failed.
    pub fn web_unpair_local(&self) -> Result<(), String> {
        self.unpair(false)
    }

    fn unpair(&self, require_server: bool) -> Result<(), String> {
        let mut unpaired = None;
        if let Ok(Some(identity)) = self.load_web_identity() {
            let deleted = desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions))
                .and_then(|base| {
                    desktop_api::delete_me(
                        &base,
                        &identity.desktop_token,
                        desktop_api::UNPAIR_TIMEOUT,
                    )
                });
            if let Err(error) = deleted {
                if require_server {
                    return Err(format!(
                        "The web server did not confirm the unpairing ({error}), so this desktop's token is still valid there. Try again, use Forget locally to clear this desktop only, or delete this desktop in the web app to revoke it."
                    ));
                }
            }
            unpaired = Some((
                identity.desktop_id.clone(),
                super::web_link::noise::fingerprint(&identity.static_public),
            ));
        }
        self.terminals.kill_all(terminal::Reason::Revoked);
        self.web.stop();
        identity_store::wipe_web(
            &self.web_database()?,
            &identity_store::web_account_for(&self.path),
        )?;
        // Under the same lock the grant sync applies with, so a late sync
        // cannot refill the pending set after the wipe.
        let mut inner = self.inner.lock().map_err(unavailable)?;
        self.web.forget();
        self.remove_web_rows_locked(&mut inner, "unpair")?;
        drop(inner);
        if let Some((desktop_id, fingerprint)) = unpaired {
            audit::record_lifecycle(
                audit::Lifecycle::Revoke,
                &desktop_id,
                &fingerprint,
                Transport::Web,
                Some("unpair"),
            );
        }
        Ok(())
    }

    /// Applies the server's grant list (grant sync): pending devices become
    /// the pending set, revoked ones lose their row, a lowered permission is
    /// applied and a raised one becomes a request. Live sessions are told
    /// through the link. Returns what to report to the server.
    #[cfg(test)]
    pub(super) fn apply_server_grants(
        &self,
        grants: &[desktop_api::ServerGrant],
        generation: u64,
    ) -> Vec<Report> {
        self.apply_server_grants_listed(grants, &[], generation)
    }

    /// `apply_server_grants`, plus the ids of listed entries that could not
    /// be read (their rows are kept).
    pub(super) fn apply_server_grants_listed(
        &self,
        grants: &[desktop_api::ServerGrant],
        unreadable: &[String],
        generation: u64,
    ) -> Vec<Report> {
        let mut reports: Vec<Report> = Vec::new();
        let mut commands: Vec<LinkCommand> = Vec::new();
        // Rows the server revoked and rows it lowered to read-only: their
        // shells end once the lock is released.
        let mut gone: Vec<Device> = Vec::new();
        let mut demoted: Vec<String> = Vec::new();
        let request_changes;
        // `(moment, device id, fingerprint, detail)`, written once the lock is
        // released.
        let mut audits: Vec<(audit::Lifecycle, String, String, &'static str)> = Vec::new();
        {
            let Ok(mut inner) = self.inner.lock() else {
                return reports;
            };
            // Checked under the lock Unpair also takes: a sync of an unpaired
            // link applies nothing.
            if self.web.generation() != generation {
                return reports;
            }
            let plan = super::web_link::grants::plan_listed(
                grants,
                unreadable,
                &inner.config.devices,
                &inner.config.web_revoked,
            );
            let mut config = inner.config.clone();
            config.web_revoked.retain(|id| {
                !plan
                    .settled
                    .iter()
                    .any(|settled| settled.eq_ignore_ascii_case(id))
            });
            let mut closing: Vec<String> = Vec::new();
            for row_id in &plan.revoked_rows {
                if let Some(position) = config.devices.iter().position(|d| &d.id == row_id) {
                    let removed = config.devices.remove(position);
                    audits.push((
                        audit::Lifecycle::Revoke,
                        removed.id.clone(),
                        removed.fingerprint.clone(),
                        "server",
                    ));
                    closing.push(removed.fingerprint.clone());
                    gone.push(removed.clone());
                    commands.push(LinkCommand::Revoke {
                        fingerprint: removed.fingerprint,
                    });
                }
            }
            for (row_id, permission) in &plan.lowered {
                if let Some(row) = config.devices.iter_mut().find(|d| &d.id == row_id) {
                    row.permission = *permission;
                    if *permission != Permission::Control {
                        demoted.push(row.id.clone());
                    }
                    audits.push((
                        audit::Lifecycle::PermissionChange,
                        row.id.clone(),
                        row.fingerprint.clone(),
                        super::web_link::desktop_api::permission_name(*permission),
                    ));
                    closing.push(row.fingerprint.clone());
                    commands.push(LinkCommand::Resend {
                        fingerprint: row.fingerprint.clone(),
                    });
                    if let Some(server_id) = row.server_device_id.clone() {
                        reports.push((server_id, "confirmed", Some(*permission)));
                    }
                }
            }
            if config.devices != inner.config.devices
                || config.web_revoked != inner.config.web_revoked
            {
                if self.save(&config).is_err() {
                    return Vec::new();
                }
                inner.config = config;
                for fingerprint in &closing {
                    close_device_watches(&mut inner, fingerprint);
                }
            }
            let requests = plan
                .raised
                .iter()
                .filter_map(|(row_id, server_id, requested)| {
                    let row = inner.config.devices.iter().find(|d| &d.id == row_id)?;
                    Some(PermissionRequest {
                        device_id: row.id.clone(),
                        server_device_id: server_id.clone(),
                        name: row.name.clone(),
                        current: row.permission,
                        requested: *requested,
                        requested_at: grants
                            .iter()
                            .find(|grant| &grant.device_id == server_id)
                            .and_then(|grant| grant.requested_at),
                    })
                })
                .collect();
            request_changes = self.web.set_requests(requests);
            // The server chooses these ids: only real UUIDs are written, and
            // only a few per sync, so a flood cannot rotate the log away.
            let mut new_pending = 0;
            for (fingerprint, _, server_id) in &plan.pending {
                if new_pending < MAX_PENDING_AUDITS_PER_SYNC
                    && uuid::Uuid::parse_str(server_id).is_ok()
                    && self.web.pending().get(fingerprint).is_none()
                {
                    new_pending += 1;
                    audits.push((
                        audit::Lifecycle::Pending,
                        server_id.clone(),
                        fingerprint.clone(),
                        "server",
                    ));
                }
            }
            // The pending set is replaced under the same lock that `web_confirm`
            // takes, so a device confirmed meanwhile is not listed again.
            self.web.pending().replace(plan.pending);
            for server_id in plan.rerevoke {
                reports.push((server_id, "revoked", None));
            }
            for server_id in plan.orphaned {
                reports.push((server_id, "pending", None));
            }
            for (server_id, permission) in plan.reconfirm {
                if !reports.iter().any(|r| r.0 == server_id) {
                    reports.push((server_id, "confirmed", Some(permission)));
                }
            }
        }
        for (kind, id, fingerprint, detail) in audits {
            audit::record_lifecycle(kind, &id, &fingerprint, Transport::Web, Some(detail));
        }
        for row in &gone {
            self.terminal_forget_device(row);
        }
        for id in &demoted {
            self.terminals.kill_device(id, terminal::Reason::Revoked);
            self.terminal_clear_toggle(id);
        }
        for command in commands {
            self.web.command(command);
        }
        for device_id in &request_changes.asked_again {
            self.resend_state(device_id);
        }
        for request in request_changes.unreported {
            self.report_denied(request);
        }
        reports
    }
}

impl MobileHost {
    /// The desktop peers toggles (executor opt-in). Both are off by default.
    pub fn peer_flags(&self) -> PeerFlags {
        self.inner
            .lock()
            .map(|inner| inner.config.peers)
            .unwrap_or_default()
    }

    /// Turns the desktop peers feature on or off and saves it. Turning it off hides every peer
    /// from the session table at once; the caller runs the revoke sweep and closes the live
    /// peer sessions.
    pub fn set_desktop_peers(&self, enabled: bool) -> Result<(), String> {
        self.update_config(|config| config.peers.enabled = enabled)
    }

    /// The executor's own switch for `peer.command.send`.
    pub fn set_accept_peer_commands(&self, enabled: bool) -> Result<(), String> {
        self.update_config(|config| config.peers.accept_peer_commands = enabled)
    }

    /// The executor's own switch for `peer.start` (starting new work through a Mono). Off by
    /// default and independent of the commands switch. Turning it off must be followed by the
    /// start sweep (the caller's housekeeping), so pending starts stop at once.
    pub fn set_accept_peer_starts(&self, enabled: bool) -> Result<(), String> {
        self.update_config(|config| config.peers.accept_peer_starts = enabled)
    }

    /// The executor's own switch for `peer.direct.send` (a text delivered straight to a session no
    /// Mono owns, phase 6). Off by default and independent of the commands and starts switches.
    /// Turning it off must be followed by the sweep (the caller's housekeeping), so unsent direct
    /// sends stop at once.
    pub fn set_accept_peer_direct(&self, enabled: bool) -> Result<(), String> {
        self.update_config(|config| config.peers.accept_peer_direct = enabled)
    }

    /// The local deny list of revoked peer fingerprints.
    pub fn peer_denylist(&self) -> PeerDenylist {
        self.inner
            .lock()
            .map(|inner| inner.config.peer_denylist.clone())
            .unwrap_or_default()
    }

    /// Adds `fingerprint` to the deny list (a revoke on this desktop), saved at once.
    pub fn deny_peer(&self, fingerprint: &str, revoked_at: u64) -> Result<(), String> {
        self.update_config(|config| config.peer_denylist.add(fingerprint, revoked_at))
    }

    /// "Allow again": removes `fingerprint` from the deny list. True when it was listed.
    pub fn allow_peer_again(&self, fingerprint: &str) -> Result<bool, String> {
        let mut removed = false;
        self.update_config(|config| removed = config.peer_denylist.remove(fingerprint))?;
        Ok(removed)
    }

    fn update_config(&self, change: impl FnOnce(&mut Config)) -> Result<(), String> {
        let mut inner = self.inner.lock().map_err(unavailable)?;
        let mut config = inner.config.clone();
        change(&mut config);
        self.save(&config)?;
        inner.config = config;
        Ok(())
    }

    /// Whether the web link is switched on (independent of QUIC access).
    pub fn web_enabled(&self) -> bool {
        self.inner
            .lock()
            .is_ok_and(|inner| inner.config.web_enabled)
    }

    /// Switches the web link on or off, saves the choice and starts or stops
    /// the relay client. It never binds a socket and never touches the router.
    pub fn set_web_enabled(&self, enabled: bool) -> Result<(), String> {
        self.set_web_enabled_with(enabled, super::web_link::relay::Timing::default())
    }

    pub(super) fn set_web_enabled_with(
        &self,
        enabled: bool,
        timing: super::web_link::relay::Timing,
    ) -> Result<(), String> {
        {
            let mut inner = self.inner.lock().map_err(unavailable)?;
            let mut config = inner.config.clone();
            config.web_enabled = enabled;
            self.save(&config)?;
            inner.config = config;
            if !enabled {
                // Only the web watches end: phones are served over QUIC.
                inner
                    .watches
                    .retain(|_, watch| watch.via != DeviceKind::Web);
            }
        }
        super::web_link::sync_with(self, timing);
        Ok(())
    }

    /// The project id of a session in the last published catalog, for the
    /// web push notice. One lock, no I/O.
    pub(crate) fn catalog_session_project(&self, session_id: &str) -> Option<String> {
        let inner = self.inner.lock().ok()?;
        inner.catalog["sessions"]
            .as_array()?
            .iter()
            .find(|entry| entry["id"].as_str() == Some(session_id))
            .and_then(|entry| entry["projectId"].as_str())
            .map(str::to_owned)
    }

    /// The projects and Monos of the last published catalog as `(id, name)`
    /// pairs in catalog order (the `id` and `name` fields the app writes in
    /// `shell/mobile_host.rs`; the ids are what `Device.projects` and
    /// `Device.monos` hold). Empty before anything was published. One lock.
    #[allow(clippy::type_complexity)] // the pair of (id, name) lists is the API
    pub fn catalog_choices(&self) -> (Vec<(String, String)>, Vec<(String, String)>) {
        let Ok(inner) = self.inner.lock() else {
            return Default::default();
        };
        let pairs = |key: &str| -> Vec<(String, String)> {
            inner.catalog[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| {
                    let id = entry["id"].as_str()?;
                    let name = entry["name"].as_str().unwrap_or(id);
                    Some((id.to_owned(), name.to_owned()))
                })
                .collect()
        };
        (pairs("projects"), pairs("monos"))
    }

    /// Whether a tab of the web device `server_device_id` is showing
    /// `target` right now (fresh, visible and focused report; memory only).
    pub fn web_is_viewing(
        &self,
        server_device_id: &str,
        target: &super::web_link::presence::Target,
    ) -> bool {
        self.web.presence_is_viewing(server_device_id, target)
    }

    /// What Settings shows about the web link.
    pub fn web_status(&self) -> super::web_link::WebStatus {
        let (enabled, devices) = self
            .inner
            .lock()
            .map(|inner| {
                let web = inner
                    .config
                    .devices
                    .iter()
                    .filter(|device| device.kind == DeviceKind::Web)
                    .cloned()
                    .collect();
                (inner.config.web_enabled, web)
            })
            .unwrap_or_default();
        self.web.status(enabled, devices)
    }

    pub(super) fn web_link(&self) -> &super::web_link::WebLink {
        &self.web
    }

    /// What the web link knows of a device fingerprint, for a handshake.
    /// Never blocks: one short lock, no I/O.
    pub(super) fn web_lookup(&self, fingerprint: &str) -> super::web_link::session::Lookup {
        self.lookup(fingerprint, None)
    }

    /// `web_lookup` for a handshake: a pending device must also come in under
    /// the relay device id its grant named.
    pub(super) fn web_lookup_for(
        &self,
        fingerprint: &str,
        relay_id: &str,
    ) -> super::web_link::session::Lookup {
        self.lookup(fingerprint, Some(relay_id))
    }

    fn lookup(
        &self,
        fingerprint: &str,
        relay_id: Option<&str>,
    ) -> super::web_link::session::Lookup {
        use super::web_link::session::Lookup;
        let Ok(inner) = self.inner.lock() else {
            return Lookup::Unknown;
        };
        let mut waiting: Vec<peer_access::PendingRow> = self
            .web
            .pending()
            .get(fingerprint)
            .map(|grant| peer_access::PendingRow {
                fingerprint: fingerprint.to_owned(),
                kind: DeviceKind::Web,
                server_device_id: grant.server_device_id,
            })
            .into_iter()
            .collect();
        waiting.extend(self.web.pending_peers().get(fingerprint).map(|grant| {
            peer_access::PendingRow {
                fingerprint: fingerprint.to_owned(),
                kind: DeviceKind::Peer,
                server_device_id: grant.server_device_id,
            }
        }));
        peer_access::lookup(
            fingerprint,
            relay_id,
            &inner.config.devices,
            &waiting,
            &inner.config.peers,
            &inner.config.peer_denylist,
        )
    }

    /// Whether `peer` is still a paired web device. The shared serve asks
    /// before every request and watch frame; the flag `web_enabled` is checked
    /// by `handle_web` and `watch_web` themselves (and turning it off stops the
    /// whole link), so a refused request keeps its "Web access disabled" text.
    pub(super) fn web_admits(&self, peer: &str) -> bool {
        self.inner
            .lock()
            .is_ok_and(|inner| find_device(&inner, DeviceKind::Web, peer).is_ok())
    }

    #[cfg(test)]
    pub(super) fn router_started(&self) -> bool {
        self.inner.lock().is_ok_and(|inner| inner.router_started)
    }

    /// Sets the saved flags in memory only, so a running client keeps running.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_flags_for_test(&self, enabled: bool, web_enabled: bool) {
        let mut inner = self.inner.lock().unwrap();
        inner.config.enabled = enabled;
        inner.config.web_enabled = web_enabled;
    }

    /// Registers a watch with no link; the receiver gets the frames pushed to it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn watch_for_test(&self, id: &str) -> tokio::sync::mpsc::Receiver<Value> {
        let (sink, frames) = tokio::sync::mpsc::channel(16);
        let watcher = Watcher {
            peer: "web".into(),
            via: DeviceKind::Web,
            sink,
        };
        self.inner
            .lock()
            .unwrap()
            .watches
            .insert(id.into(), watcher);
        frames
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_device_for_test(&self, device: Device) {
        let mut inner = self.inner.lock().unwrap();
        inner.config.devices.push(device);
    }
}

/// The most `pending` audit lines one grant sync writes.
const MAX_PENDING_AUDITS_PER_SYNC: usize = 20;

/// Writes a device's moment to the audit log (WS-D3). Never fails the caller.
fn audit_device(kind: audit::Lifecycle, device: &Device, detail: Option<&str>) {
    audit::record_lifecycle(
        kind,
        &device.id,
        &device.fingerprint,
        device.kind.into(),
        detail,
    );
}

/// The outcome to record once a call ended: a call that was admitted and then
/// failed is an error; a denial stays the denial.
fn final_outcome(recorded: Outcome, failed: bool) -> Outcome {
    match recorded {
        Outcome::Ok if failed => Outcome::Error,
        other => other,
    }
}

/// [`final_outcome`] for a call's result: a failure that carries a code (an
/// app refusal such as `not_selected` or `path_denied`) is a denial with that
/// code, not an error.
fn outcome_of<T>(recorded: Outcome, result: &Result<T, Failure>) -> Outcome {
    match (final_outcome(recorded, result.is_err()), result) {
        (Outcome::Error, Err(failure)) => {
            policy::code_of_failure(failure).map_or(Outcome::Error, Outcome::Denied)
        }
        (outcome, _) => outcome,
    }
}

/// Marks the audited call of the device as denied with `denial`'s code.
fn mark_denied(audited: &mut Option<(DeviceContext, AuditEvent)>, denial: &policy::Denial) {
    if let Some((_, event)) = audited {
        event.outcome = Outcome::Denied(denial.code);
    }
}

/// Whether a device of `kind` may enrol through `handle`. Only QUIC phones do.
fn enroll_allowed(kind: DeviceKind) -> bool {
    kind == DeviceKind::Phone
}

fn addresses(inner: &Inner) -> Vec<Address> {
    let mut result: Vec<Address> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|interface| {
            let ip = interface.ip();
            if ip.is_loopback()
                || ip.is_unspecified()
                || matches!(ip, std::net::IpAddr::V6(v) if v.is_unicast_link_local())
            {
                None
            } else {
                Some(Address {
                    host: ip.to_string(),
                    port: PORT,
                })
            }
        })
        .collect();
    if let Some(address) = &inner.router_address {
        result.insert(0, address.clone());
    }
    if let Ok(address) = Address::parse(&inner.config.remote_address) {
        result.insert(0, address);
    }
    result.dedup();
    result.truncate(16);
    result
}

/// The name of this computer as its user knows it: the macOS Computer Name,
/// else the hostname, else "Desktop". Trimmed and never empty.
pub fn name() -> String {
    // Resolved once: the macOS lookup spawns a process, and callers run on
    // the UI thread and under the host lock.
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| pick_name([user_facing_name(), os_hostname()]))
        .clone()
}

/// The first candidate that is not blank, trimmed; "Desktop" when none is.
fn pick_name(candidates: impl IntoIterator<Item = Option<String>>) -> String {
    candidates
        .into_iter()
        .flatten()
        .map(|candidate| candidate.trim().to_owned())
        .find(|candidate| !candidate.is_empty())
        .unwrap_or_else(|| "Desktop".to_owned())
}

/// Trims `text` and cuts it to the server's limit of 64 UTF-16 units without
/// splitting a character, then trims again.
fn clip_name(text: &str) -> String {
    let mut units = 0;
    let clipped: String = text
        .trim()
        .chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= 64
        })
        .collect();
    clipped.trim().to_owned()
}

fn os_hostname() -> Option<String> {
    hostname::get()
        .ok()
        .map(|name| name.to_string_lossy().into_owned())
}

/// The macOS "Computer Name" (System Settings > General > About), which is
/// what the user chose; the hostname is often a generated `.local` name.
#[cfg(target_os = "macos")]
fn user_facing_name() -> Option<String> {
    let output = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(not(target_os = "macos"))]
fn user_facing_name() -> Option<String> {
    None
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod selection_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_computer_name_is_the_first_non_blank_candidate_trimmed() {
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            pick_name([some("  Hoang's Mac "), some("host.local")]),
            "Hoang's Mac"
        );
        assert_eq!(
            pick_name([None, some("   "), some(" host.local\n")]),
            "host.local"
        );
        assert_eq!(pick_name([some(""), None]), "Desktop");
        assert_eq!(pick_name([]), "Desktop");
    }

    #[test]
    fn a_name_is_cut_to_64_utf16_units_without_splitting_a_character() {
        let emoji = "\u{1F600}".repeat(40);
        let clipped = clip_name(&emoji);
        assert_eq!(clipped.encode_utf16().count(), 64);
        assert_eq!(clipped.chars().count(), 32);
        let odd = format!("a{}", "\u{1F600}".repeat(40));
        assert_eq!(clip_name(&odd).encode_utf16().count(), 63);
        assert_eq!(
            clip_name(&format!("  {}  ", "x".repeat(70))),
            "x".repeat(64)
        );
        assert_eq!(clip_name("   "), "");
    }

    #[test]
    fn the_local_name_is_never_empty() {
        let name = name();
        assert!(!name.is_empty() && name == name.trim());
    }

    fn phone_row() -> Device {
        Device {
            id: "d".into(),
            name: "Phone".into(),
            fingerprint: "abcdef0123456789".into(),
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
        }
    }

    /// `mobile-access.json` exactly as the code before the web link wrote it.
    const OLD_CONFIG: &str = r#"{"enabled":true,"openRouter":false,"remoteAddress":"203.0.113.5:4433","devices":[{"id":"d1","name":"iPhone","fingerprint":"aaaa1111bbbb2222","push":{"token":"ExponentPushToken[abc]","disabled":["agentFinished"]}},{"id":"d2","name":"Pixel","fingerprint":"cccc3333dddd4444"}]}"#;

    fn host_in(dir: &std::path::Path) -> MobileHost {
        MobileHost::open(dir.join("mobile-access.json")).unwrap().0
    }

    #[test]
    fn an_old_config_loads_every_device_as_a_controlling_phone_and_saves_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("mobile-access.json"), OLD_CONFIG).unwrap();
        let host = host_in(dir.path());
        let config = host.inner.lock().unwrap().config.clone();
        assert_eq!(config.devices.len(), 2);
        for device in &config.devices {
            assert_eq!(device.kind, DeviceKind::Phone);
            assert_eq!(device.permission, Permission::Control);
            assert_eq!((&device.projects, &device.monos), (&None, &None));
            assert!(device.server_device_id.is_none());
            assert!(device.created_at.is_none() && device.last_seen.is_none());
            assert_eq!(device_context(device), DeviceContext::phone(device));
        }
        assert_eq!(
            config.devices[0].push.as_ref().unwrap().disabled,
            ["agentFinished"]
        );
        host.save(&config).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("mobile-access.json")).unwrap(),
            OLD_CONFIG
        );
    }

    #[test]
    fn a_created_mono_joins_the_device_mono_selection() {
        let dir = tempfile::tempdir().unwrap();
        let host = host_in(dir.path());
        let mut web = phone_row();
        web.id = "w1".into();
        web.kind = DeviceKind::Web;
        web.projects = Some(vec![]);
        web.monos = Some(vec!["m1".into()]);
        let mut all = phone_row();
        all.id = "w2".into();
        all.fingerprint = "aaaa1111bbbb2222".into();
        all.kind = DeviceKind::Web;
        all.monos = None;
        let mut config = host.inner.lock().unwrap().config.clone();
        config.devices.extend([web, all]);
        host.save(&config).unwrap();
        host.inner.lock().unwrap().config = config;
        host.grant_mono("w1", DeviceKind::Web, "m2").unwrap();
        host.grant_mono("w1", DeviceKind::Web, "m2").unwrap();
        host.grant_mono("w2", DeviceKind::Web, "m2").unwrap();
        let devices = host.inner.lock().unwrap().config.devices.clone();
        let find = |id: &str| devices.iter().find(|d| d.id == id).unwrap().clone();
        assert_eq!(find("w1").monos, Some(vec!["m1".into(), "m2".into()]));
        assert_eq!(find("w1").projects, Some(vec![]));
        assert_eq!(find("w2").monos, None);
        assert!(host.grant_mono("nobody", DeviceKind::Web, "m2").is_err());
        let reopened = host_in(dir.path());
        let saved = reopened.inner.lock().unwrap().config.devices.clone();
        assert_eq!(
            saved.iter().find(|d| d.id == "w1").unwrap().monos,
            Some(vec!["m1".into(), "m2".into()])
        );
    }

    #[test]
    fn a_web_device_row_round_trips_with_every_new_field() {
        let dir = tempfile::tempdir().unwrap();
        let host = host_in(dir.path());
        let web = Device {
            id: "w1".into(),
            name: "Browser".into(),
            fingerprint: "eeee5555ffff6666".into(),
            push: None,
            kind: DeviceKind::Web,
            permission: Permission::Read,
            projects: Some(vec!["p1".into()]),
            monos: Some(vec![]),
            server_device_id: Some("srv-1".into()),
            created_at: Some(1_700_000_000),
            last_seen: Some(1_700_000_500),
            accept_commands: false,
            read_sessions: false,
            accept_starts: false,
            accept_mono_create: false,
            created_monos: Vec::new(),
            accept_direct: false,
        };
        let mut config = host.inner.lock().unwrap().config.clone();
        config.devices.push(web.clone());
        host.save(&config).unwrap();
        let text = std::fs::read_to_string(dir.path().join("mobile-access.json")).unwrap();
        assert!(text.contains("\"serverDeviceId\":\"srv-1\""), "{text}");
        let reopened = host_in(dir.path());
        let loaded = reopened.inner.lock().unwrap().config.devices[0].clone();
        assert_eq!(loaded, web);
        let context = device_context(&loaded);
        assert_eq!(context.kind, DeviceKind::Web);
        assert_eq!(context.permission, Permission::Read);
        assert_eq!(context.projects, Some(vec!["p1".to_owned()]));
        assert_eq!(context.monos, Some(vec![]));
        assert_eq!(
            audit_event(&loaded, "workspace.list", &json!({})).transport,
            Transport::Web
        );
        assert_eq!(
            audit_event(&phone_row(), "workspace.list", &json!({})).transport,
            Transport::Quic
        );
    }

    fn host_with_store() -> (tempfile::TempDir, MobileHost) {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("store.db");
        rusqlite::Connection::open(&database).unwrap();
        crate::accounts::register_database(dir.path(), &database);
        let host = host_in(dir.path());
        (dir, host)
    }

    fn web_identity() -> identity_store::WebIdentity {
        identity_store::WebIdentity {
            static_private: [3; 32],
            static_public: [4; 32],
            desktop_id: "desktop-9".into(),
            desktop_token: "test-token-not-real".into(),
            relay_url: "wss://relay.example.test/ws".into(),
            account_handle: None,
            desktop_name: None,
        }
    }

    #[test]
    fn the_web_token_never_reaches_the_settings_file_and_unpair_wipes_it() {
        let (dir, host) = host_with_store();
        assert_eq!(host.load_web_identity(), Ok(None));
        host.save_web_identity(&web_identity()).unwrap();
        assert_eq!(host.load_web_identity(), Ok(Some(web_identity())));
        let mut config = host.inner.lock().unwrap().config.clone();
        config.enabled = true;
        host.save(&config).unwrap();
        let bytes = std::fs::read(dir.path().join("mobile-access.json")).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("test-token-not-real"));
        assert!(!text.contains("relay.example.test"));
        // The relay is not reachable here, so only the local unpair works and
        // the plain one keeps the identity.
        assert!(host.web_unpair().is_err());
        assert!(host.load_web_identity().unwrap().is_some());
        host.web_unpair_local().unwrap();
        assert_eq!(host.load_web_identity(), Ok(None));
        host.web_unpair().unwrap();
    }

    #[test]
    fn the_web_identity_needs_a_registered_store() {
        let dir = tempfile::tempdir().unwrap();
        let host = host_in(dir.path());
        assert!(host.load_web_identity().is_err());
        assert!(host.save_web_identity(&web_identity()).is_err());
        assert!(host.web_unpair().is_err());
    }

    fn fixture() -> (
        MobileHost,
        async_channel::Receiver<Event>,
        Identity,
        Identity,
    ) {
        let join = Identity::generate().unwrap();
        let phone = Identity::generate().unwrap();
        let key = join.fingerprint().unwrap();
        let dir =
            std::env::temp_dir().join(format!("monocode-mobile-test-{}", uuid::Uuid::new_v4()));
        let (host, events) = MobileHost::open(dir.join("mobile-access.json")).unwrap();
        host.gate.allow(key.clone(), Some(now() + 900));
        {
            let mut inner = host.inner.lock().unwrap();
            inner.config.enabled = true;
            inner.identity = Some(Identity::generate().unwrap());
            inner.invitations.insert(
                key,
                Invitation {
                    expires: now() + 900,
                },
            );
        }
        (host, events, join, phone)
    }

    fn check_pending_start_stays_stopped(shutdown: bool) {
        let (host, _events, _join, _phone) = fixture();
        host.inner.lock().unwrap().config.open_router = false;
        let loading = host.identity_load.lock().unwrap();
        let starting = host.clone();
        let (entered, waiting) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            entered.send(()).unwrap();
            starting.start()
        });
        waiting.recv_timeout(Duration::from_secs(60)).unwrap();
        if shutdown {
            host.shutdown();
        } else {
            host.configure(false, false, "").unwrap();
        }
        drop(loading);
        let result = worker.join().unwrap();
        let listening = host.status().listening;
        host.shutdown();
        if host.path.exists() {
            std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
        }
        result.unwrap();
        assert!(!listening, "listener started after shutdown={shutdown}");
    }

    #[test]
    fn pending_start_does_not_listen_after_disable() {
        check_pending_start_stays_stopped(false);
    }

    #[test]
    fn pending_start_does_not_listen_after_shutdown() {
        check_pending_start_stays_stopped(true);
    }

    #[test]
    fn identity_persists_in_the_store_across_hosts_without_the_keychain() {
        use super::super::identity_store::tests::FakeKeychain;
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("store.db");
        rusqlite::Connection::open(&database).unwrap();
        crate::accounts::register_database(dir.path(), &database);
        let config = dir.path().join("mobile-access.json");
        let first_keychain = Arc::new(FakeKeychain::default());
        let (first, _events) =
            MobileHost::open_with(config.clone(), first_keychain.clone()).unwrap();
        let created = first.identity().unwrap();
        let second_keychain = Arc::new(FakeKeychain::default());
        let (second, _events) = MobileHost::open_with(config, second_keychain.clone()).unwrap();
        let loaded = second.identity().unwrap();
        assert_eq!(
            created.fingerprint().unwrap(),
            loaded.fingerprint().unwrap()
        );
        assert_eq!(second_keychain.gets.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn invitation_is_consumed_once_and_only_public_device_metadata_is_persisted() {
        let (host, _events, join, phone) = fixture();
        let key = join.fingerprint().unwrap();
        let params = json!({"certificate":phone.certificate,"proof":phone.proof(&key).unwrap(),"name":"iPhone"});
        let mut inner = host.inner.lock().unwrap();
        let result = host.enroll(&mut inner, &key, &params).unwrap();
        assert!(result["deviceId"].is_string());
        assert!(!host.gate.admits(&key));
        assert!(host.gate.admits(&phone.fingerprint().unwrap()));
        assert!(host.enroll(&mut inner, &key, &params).is_err());
        let saved = std::fs::read_to_string(&host.path).unwrap();
        assert!(!saved.contains("privateKey") && !saved.contains(&phone.private_key));
        assert_eq!(inner.config.devices.len(), 1);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn invalid_proof_or_expiration_does_not_consume_an_invitation_or_enroll_a_device() {
        let (host, _events, join, phone) = fixture();
        let key = join.fingerprint().unwrap();
        let mut inner = host.inner.lock().unwrap();
        let params = json!({"certificate":phone.certificate,"proof":phone.proof("different-invitation").unwrap()});
        assert!(host.enroll(&mut inner, &key, &params).is_err());
        assert!(inner.config.devices.is_empty() && inner.invitations.contains_key(&key));
        inner.invitations.get_mut(&key).unwrap().expires = now() - 1;
        let params = json!({"certificate":phone.certificate,"proof":phone.proof(&key).unwrap()});
        assert!(host.enroll(&mut inner, &key, &params).is_err());
        assert!(inner.config.devices.is_empty() && !host.path.exists());
    }

    fn paired() -> (MobileHost, async_channel::Receiver<Event>, String) {
        let (host, events, join, phone) = fixture();
        let key = join.fingerprint().unwrap();
        let params = json!({"certificate":phone.certificate,"proof":phone.proof(&key).unwrap()});
        host.enroll(&mut host.inner.lock().unwrap(), &key, &params)
            .unwrap();
        (host, events, phone.fingerprint().unwrap())
    }

    #[tokio::test]
    async fn usage_continuation_commands_reach_the_desktop_with_their_state_tokens() {
        let (host, events, peer) = paired();
        let answering = tokio::spawn(async move {
            for method in ["session.resumeUsage", "session.resumeUsageAtReset"] {
                let Ok(Event::Request(request)) = events.recv().await else {
                    panic!("expected a request");
                };
                assert_eq!(request.method, method);
                assert_eq!(request.params["token"], "paused");
                request.reply(Ok(json!({"sessionId":"s"})));
            }
        });
        for method in ["session.resumeUsage", "session.resumeUsageAtReset"] {
            let result = host.handle(&peer, json!({"version":VERSION,"id":method,"method":method,"params":{"conversationId":"s", "token":"paused", "enabled":true}})).await.unwrap();
            assert_eq!(result["sessionId"], "s");
        }
        answering.await.unwrap();
    }

    /// The web client gives up 35 s after it sends. A `conversation.send` the app has not
    /// answered must get the host's own clear, coded answer well before that, and say the
    /// message may still arrive, instead of the web timing out into "Not sent".
    #[tokio::test(start_paused = true)]
    async fn an_unanswered_conversation_send_gets_a_clear_error_before_the_web_gives_up() {
        const WEB_TIMEOUT: Duration = Duration::from_millis(35_000);
        let (host, _events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("send-owner", "web-send-owner");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        let started = tokio::time::Instant::now();
        let failure = host
            .handle_web("web-send-owner", json!({"version":VERSION,"id":"s1","method":"conversation.send","params":{"conversationId":"s","text":"hi"}}))
            .await
            .unwrap_err();
        assert!(REPLY_WAIT + Duration::from_secs(10) <= WEB_TIMEOUT);
        assert!(started.elapsed() <= REPLY_WAIT, "{:?}", started.elapsed());
        assert_eq!(failure.code.as_deref(), Some("busy"));
        assert!(
            failure.error.contains("may still arrive"),
            "{}",
            failure.error
        );
        // Every other method keeps the plain wording.
        let failure = host
            .handle_web("web-send-owner", json!({"version":VERSION,"id":"c2","method":"session.cancel","params":{"conversationId":"s"}}))
            .await
            .unwrap_err();
        assert_eq!(failure.error, "Desktop did not answer");
    }

    #[tokio::test]
    async fn requests_reach_the_app_scoped_to_the_device_and_return_its_answer() {
        let (host, events, peer) = paired();
        let answering = tokio::spawn(async move {
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            assert!(request.command_id.ends_with(":c1"));
            assert_eq!(request.method, "session.cancel");
            request.reply(Ok(json!({"sessionId":"s"})));
        });
        let result = host
            .handle(&peer, json!({"version":VERSION,"id":"c1","method":"session.cancel","params":{"conversationId":"s"}}))
            .await
            .unwrap();
        assert_eq!(result["sessionId"], "s");
        answering.await.unwrap();
        assert!(host
            .handle(
                &peer,
                json!({"version":VERSION,"id":"c2","method":"shell.exec","params":{}})
            )
            .await
            .is_err());
        assert!(host
            .handle(
                "stranger",
                json!({"version":VERSION,"id":"c3","method":"workspace.list","params":{}})
            )
            .await
            .is_err());
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn requests_carry_the_phone_context_and_new_methods_reach_the_app() {
        let (host, events, peer) = paired();
        let device = host.inner.lock().unwrap().config.devices[0].clone();
        // H-01/H-02/H-08: `session.answerApproval` no longer reaches the app,
        // it is refused in core while remote approvals are off. A new app
        // method a default phone may call (`cloud.instances`) takes its place
        // in the list, so new methods still reach the app with the phone context.
        let reaching = ["cloud.instances", "cloud.stop"];
        let answering = tokio::spawn(async move {
            for method in reaching {
                let Ok(Event::Request(request)) = events.recv().await else {
                    panic!("expected a request");
                };
                assert_eq!(request.method, method);
                assert_eq!(request.device, DeviceContext::phone(&device));
                request.reply(Err("Unsupported mobile operation".into()));
            }
        });
        for method in reaching {
            let error = host
                .handle(
                    &peer,
                    json!({"version":VERSION,"id":method,"method":method,"params":{}}),
                )
                .await
                .unwrap_err();
            assert_eq!(error, "Unsupported mobile operation");
        }
        answering.await.unwrap();
        let error = host
            .handle(
                &peer,
                json!({"version":VERSION,"id":"a","method":"session.answerApproval","params":{}}),
            )
            .await
            .unwrap_err();
        assert_eq!(error, policy::Code::Disabled.message());
        // H-02: device.selection is the host's and reports the device's
        // selection (none set here), instead of the Wave 0 unknown-method answer.
        let answer = host
            .handle(
                &peer,
                json!({"version":VERSION,"id":"s","method":"device.selection","params":{}}),
            )
            .await
            .unwrap();
        assert_eq!(answer, json!({"projects":null,"monos":null}));
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_coded_refusal_is_recorded_as_a_denial() {
        let coded: Result<(), Failure> = Err(policy::Code::NotSelected.failure());
        assert_eq!(
            outcome_of(Outcome::Ok, &coded),
            Outcome::Denied(policy::Code::NotSelected)
        );
        let plain: Result<(), Failure> = Err("Session is no longer available".into());
        assert_eq!(outcome_of(Outcome::Ok, &plain), Outcome::Error);
        let fine: Result<(), Failure> = Ok(());
        assert_eq!(outcome_of(Outcome::Ok, &fine), Outcome::Ok);
        let denied = Outcome::Denied(policy::Code::ReadOnly);
        assert_eq!(outcome_of(denied, &coded), denied);
    }

    #[test]
    fn the_recorded_outcome_follows_the_call() {
        assert_eq!(final_outcome(Outcome::Ok, false), Outcome::Ok);
        assert_eq!(final_outcome(Outcome::Ok, true), Outcome::Error);
        let denied = Outcome::Denied(policy::Code::ReadOnly);
        assert_eq!(final_outcome(denied, true), denied);
        let device = Device {
            id: "d".into(),
            name: "Phone".into(),
            fingerprint: "abcdef0123456789".into(),
            push: None,
            ..phone_row()
        };
        let request = json!({"id": "c", "params": {}});
        let mut audited = Some((
            DeviceContext::phone(&device),
            audit_event(&device, "mono.delete", &request),
        ));
        mark_denied(
            &mut audited,
            &policy::Denial {
                code: policy::Code::Forbidden,
                error: "no".into(),
            },
        );
        assert_eq!(
            audited.unwrap().1.outcome,
            Outcome::Denied(policy::Code::Forbidden)
        );
    }

    fn narrowed(
        projects: Option<Vec<String>>,
        monos: Option<Vec<String>>,
    ) -> policy::SelectionAnswer {
        policy::SelectionAnswer {
            reply: json!({"ok": true}),
            narrowed: Some(policy::Selection { projects, monos }),
        }
    }

    fn watch(inner: &mut Inner, id: &str, peer: &str) {
        let (sink, _receiver) = tokio::sync::mpsc::channel::<Value>(1);
        inner.watches.insert(
            id.into(),
            Watcher {
                peer: peer.into(),
                via: DeviceKind::Phone,
                sink,
            },
        );
    }

    #[test]
    fn a_narrower_selection_is_saved_and_closes_the_devices_watches() {
        let (host, _events, peer) = paired();
        {
            let mut inner = host.inner.lock().unwrap();
            watch(&mut inner, "w", &peer);
            watch(&mut inner, "other", "someone-else");
            let reply = host
                .answer_selection(
                    &mut inner,
                    &peer,
                    narrowed(Some(vec!["p".into()]), Some(vec![])),
                )
                .unwrap();
            assert_eq!(reply, json!({"ok": true}));
            assert_eq!(inner.watches.keys().collect::<Vec<_>>(), ["other"]);
            let device = &inner.config.devices[0];
            assert_eq!(device.projects, Some(vec!["p".to_owned()]));
            assert_eq!(device.monos, Some(vec![]));
        }
        let saved: Config = serde_json::from_slice(&std::fs::read(&host.path).unwrap()).unwrap();
        assert_eq!(saved.devices[0].projects, Some(vec!["p".to_owned()]));
        assert_eq!(saved.devices[0].monos, Some(vec![]));
        // The stored selection is what the next request is scoped to.
        let context = device_context(&saved.devices[0]);
        assert_eq!(context.projects, Some(vec!["p".to_owned()]));
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn an_answer_without_a_narrower_selection_changes_nothing() {
        let (host, _events, peer) = paired();
        let mut inner = host.inner.lock().unwrap();
        watch(&mut inner, "w", &peer);
        let answer = policy::SelectionAnswer {
            reply: json!({"ok": true}),
            narrowed: None,
        };
        assert_eq!(
            host.answer_selection(&mut inner, &peer, answer),
            Ok(json!({"ok": true}))
        );
        assert!(inner.watches.contains_key("w"));
        assert_eq!(inner.config.devices[0].projects, None);
        drop(inner);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_selection_that_cannot_be_saved_is_refused_and_keeps_the_watches() {
        let dir = tempfile::tempdir().unwrap();
        let blocker = dir.path().join("blocker");
        std::fs::write(
            &blocker,
            b"a file, so the settings directory cannot be made",
        )
        .unwrap();
        let (host, _events) = MobileHost::open(blocker.join("mobile-access.json")).unwrap();
        let mut inner = host.inner.lock().unwrap();
        inner.config.devices.push(Device {
            fingerprint: "fp".into(),
            ..phone_row()
        });
        watch(&mut inner, "w", "fp");
        assert!(host
            .answer_selection(&mut inner, "fp", narrowed(Some(vec![]), None))
            .is_err());
        assert!(inner.watches.contains_key("w"));
        assert_eq!(inner.config.devices[0].projects, None);
    }

    #[test]
    fn a_refused_selection_change_leaves_the_watches_open() {
        let (host, _events, peer) = paired();
        {
            let mut inner = host.inner.lock().unwrap();
            watch(&mut inner, "w", &peer);
            // No such device: the change is refused.
            assert!(host
                .answer_selection(&mut inner, "stranger", narrowed(Some(vec![]), None))
                .is_err());
            assert!(inner.watches.contains_key("w"));
            assert_eq!(inner.config.devices[0].projects, None);
        }
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_quic_phones_enrol_through_the_host() {
        assert!(enroll_allowed(DeviceKind::Phone));
        assert!(!enroll_allowed(DeviceKind::Web));
    }

    #[tokio::test]
    async fn the_audit_event_is_left_for_after_the_call_with_its_outcome() {
        let (host, events, peer) = paired();
        drop(events);
        let mut audited = None;
        let request = json!({"version":VERSION,"id":"c","method":"session.cancel","params":{"projectId":"p"}});
        let result = host.handle_call(&peer, &request, &mut audited).await;
        assert!(result.is_err());
        let (context, event) = audited.unwrap();
        assert_eq!(context.kind, DeviceKind::Phone);
        assert_eq!(event.method, "session.cancel");
        assert_eq!(event.project_id.as_deref(), Some("p"));
        assert_eq!(event.command_id.as_deref(), Some("c"));
        // Admitted, so Ok until the call has ended.
        assert_eq!(event.outcome, Outcome::Ok);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn an_undelivered_call_is_not_marked_as_audited_by_the_app() {
        // The receiver is gone: the app never saw the request, so nobody wrote its line.
        let (host, events, peer) = paired();
        drop(events);
        let mut audited = None;
        let request = json!({"version":VERSION,"id":"c","method":"session.cancel","params":{"projectId":"p"}});
        assert!(host
            .handle_call(&peer, &request, &mut audited)
            .await
            .is_err());
        assert!(!audited.unwrap().1.from_app);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
        // The app took the request and dropped its reply channel: still no line from it.
        let (host, events, peer) = paired();
        let dropping = tokio::spawn(async move {
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            drop(request);
        });
        let mut audited = None;
        assert!(host
            .handle_call(&peer, &request, &mut audited)
            .await
            .is_err());
        dropping.await.unwrap();
        assert!(!audited.unwrap().1.from_app);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_call_the_app_answered_is_marked_as_audited_by_the_app() {
        let (host, events, peer) = paired();
        let answering = tokio::spawn(async move {
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            request.reply(Ok(json!({})));
        });
        let mut audited = None;
        let request = json!({"version":VERSION,"id":"c","method":"session.cancel","params":{"projectId":"p"}});
        assert!(host
            .handle_call(&peer, &request, &mut audited)
            .await
            .is_ok());
        answering.await.unwrap();
        assert!(audited.unwrap().1.from_app);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn closing_a_devices_watches_leaves_other_devices_alone() {
        let (host, _events, peer) = paired();
        {
            let mut inner = host.inner.lock().unwrap();
            for (id, owner) in [
                ("w1", peer.as_str()),
                ("w2", peer.as_str()),
                ("w3", "other"),
            ] {
                let (sink, _receiver) = tokio::sync::mpsc::channel::<Value>(1);
                inner.watches.insert(
                    id.into(),
                    Watcher {
                        peer: owner.into(),
                        via: DeviceKind::Phone,
                        sink,
                    },
                );
            }
            close_device_watches(&mut inner, &peer);
            assert_eq!(inner.watches.keys().collect::<Vec<_>>(), ["w3"]);
        }
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn catalog_choices_lists_published_projects_and_monos_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let host = host_in(dir.path());
        assert_eq!(host.catalog_choices(), (vec![], vec![]));
        host.publish(json!({
            "projects":[{"id":"p2","name":"Beta"},{"id":"p1","name":"Alpha"},{"name":"no id"}],
            "monos":[{"id":"m1","name":"Fox"}],
            "sessions":[]
        }))
        .unwrap();
        let (projects, monos) = host.catalog_choices();
        assert_eq!(
            projects,
            [
                ("p2".to_string(), "Beta".to_string()),
                ("p1".to_string(), "Alpha".to_string())
            ]
        );
        assert_eq!(monos, [("m1".to_string(), "Fox".to_string())]);
    }

    #[tokio::test]
    async fn the_catalog_answers_workspace_polls_without_the_app() {
        let (host, _events, peer) = paired();
        host.publish(
            json!({"projects":[{"id":"p"}],"monos":[],"sessions":[{"id":"s","projectId":"p"}]}),
        )
        .unwrap();
        let catalog = host
            .handle(
                &peer,
                json!({"version":VERSION,"id":"c","method":"workspace.list","params":{}}),
            )
            .await
            .unwrap();
        assert_eq!(catalog["sessions"][0]["id"], "s");
        assert!(catalog["addresses"].is_array());
        assert!(host.publish(json!({"projects":[]})).is_err());
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn web_only_sessions_never_displace_a_phones_lists_or_pages() {
        let (host, _events, peer) = paired();
        // 25 newer web-only sessions, then 25 that a phone always saw.
        let sessions: Vec<Value> = (0..50)
            .map(|i| {
                let mut card = json!({"id": format!("s{i}"), "projectId": "p", "title": "t"});
                if i < 25 {
                    card["webOnly"] = json!(true);
                    card["target"] = json!({"kind": "codespace"});
                }
                card
            })
            .collect();
        host.publish(json!({"projects":[{"id":"p"}],"monos":[],"sessions":sessions}))
            .unwrap();
        let ask = |method: &str, params: Value| {
            host.handle(
                &peer,
                json!({"version":VERSION,"id":"c","method":method,"params":params}),
            )
        };
        let poll = ask("workspace.list", json!({})).await.unwrap();
        let ids: Vec<_> = poll["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].clone())
            .collect();
        let expected: Vec<_> = (25..45).map(|i| json!(format!("s{i}"))).collect();
        assert_eq!(ids, expected, "the recent 20 are the phone's own");
        let page = ask(
            "sessions.list",
            json!({"projectId": "p", "offset": 10, "limit": 10}),
        )
        .await
        .unwrap();
        let ids: Vec<_> = page["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["id"].clone())
            .collect();
        let expected: Vec<_> = (35..45).map(|i| json!(format!("s{i}"))).collect();
        assert_eq!(ids, expected);
        assert_eq!(page["hasMore"], true);
        assert!(!page.to_string().contains("webOnly"));
        assert!(!page.to_string().contains("target"));
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn mono_sessions_are_cut_and_paged_for_what_the_device_selected() {
        let (host, events, phone) = paired();
        host.set_flags_for_test(true, true);
        host.add_device_for_test(web_row("wa", "web-all"));
        let mut narrowed = web_row("wn", "web-narrowed");
        narrowed.projects = Some(vec!["p".into()]);
        narrowed.monos = Some(vec!["m1".into()]);
        host.add_device_for_test(narrowed);
        let card = |id: String, mono: &str, at: usize| json!({"id": id, "projectId": "p", "monoId": mono, "title": "t", "model": "x", "branch": "", "updatedAt": at});
        // 30 of another Mono, all newer than the 25 of the selected one, whose oldest runs.
        let mut hidden: Vec<Value> = (0..30)
            .map(|i| card(format!("other{i}"), "m2", 1000 - i))
            .chain((0..25).map(|i| card(format!("own{i}"), "m1", 500 - i)))
            .collect();
        hidden.last_mut().unwrap()["busy"] = json!(true);
        host.publish(json!({
            "projects": [{"id": "p"}],
            "monos": [{"id": "m1"}, {"id": "m2"}],
            "sessions": [
                {"id": "a", "projectId": "p", "title": "t", "model": "x", "branch": "", "updatedAt": 999},
                {"id": "own1", "projectId": "p", "title": "t", "model": "x", "branch": "", "updatedAt": 499},
            ],
            "monoSessions": hidden.clone(),
        }))
        .unwrap();
        let call = |method: &str, params: Value| json!({"version":VERSION,"id":"x","method":method,"params":params});
        let ids = |reply: &Value, key: &str| -> Vec<String> {
            let cards = reply[key].as_array().unwrap();
            cards
                .iter()
                .map(|card| card["id"].as_str().unwrap().to_owned())
                .collect()
        };
        let poll = host
            .handle_web("web-narrowed", call("workspace.list", json!({})))
            .await
            .unwrap();
        let mut expected: Vec<String> = (0..20).map(|i| format!("own{i}")).collect();
        expected.push("own24".into());
        assert_eq!(ids(&poll, "monoSessions"), expected);
        assert_eq!(ids(&poll, "sessions"), ["a", "own1"]);

        // Without the flag the host answers alone, as before, and the app is not asked.
        for params in [
            json!({"projectId": "p"}),
            json!({"projectId": "p", "includeMonoSessions": false}),
        ] {
            let page = host
                .handle_web("web-narrowed", call("sessions.list", params))
                .await
                .unwrap();
            assert_eq!(ids(&page, "sessions"), ["a", "own1"]);
        }
        assert!(events.is_empty());

        let answering = tokio::spawn(async move {
            for _ in 0..3 {
                let Ok(Event::Request(request)) = events.recv().await else {
                    panic!("expected a request");
                };
                assert_eq!(request.method, "sessions.list");
                request.reply(Ok(json!({"monoSessions": hidden.clone()})));
            }
            // A cloud session only web devices see.
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            let mut cloud = hidden[0].clone();
            cloud["webOnly"] = json!(true);
            request.reply(Ok(json!({"monoSessions": [cloud, hidden[1]]})));
            (events, hidden)
        });
        let page = |peer: &'static str, offset: usize, limit: usize| {
            let params = json!({"projectId": "p", "includeMonoSessions": true, "offset": offset, "limit": limit});
            host.handle_web(peer, call("sessions.list", params))
        };
        let first = page("web-narrowed", 0, 3).await.unwrap();
        // One order by time, `own1` once and as the normal list has it, nothing of `m2`.
        assert_eq!(ids(&first, "sessions"), ["a", "own0", "own1"]);
        assert_eq!(first["sessions"][1]["monoId"], "m1");
        assert!(first["sessions"][2].get("monoId").is_none());
        assert_eq!(first["hasMore"], true);
        assert!(first.get("monoSessions").is_none());
        let rest = page("web-narrowed", 3, 100).await.unwrap();
        assert_eq!(rest["sessions"].as_array().unwrap().len(), 23);
        assert_eq!(rest["hasMore"], false);
        assert!(!rest.to_string().contains("other"));
        let all = page("web-all", 0, 100).await.unwrap();
        assert_eq!(all["sessions"].as_array().unwrap().len(), 56);
        let params = json!({"projectId": "p", "includeMonoSessions": true});
        let page = host
            .handle(&phone, call("sessions.list", params))
            .await
            .unwrap();
        assert_eq!(ids(&page, "sessions"), ["a", "other1", "own1"]);
        let (events, hidden) = answering.await.unwrap();

        // What the device may see is read again after the app answered.
        for revoked in [false, true] {
            let params = json!({"projectId": "p", "includeMonoSessions": true});
            let asked = host.handle_web("web-all", call("sessions.list", params));
            let answered = async {
                let Ok(Event::Request(request)) = events.recv().await else {
                    panic!("expected a request");
                };
                {
                    let mut inner = host.inner.lock().unwrap();
                    let devices = &mut inner.config.devices;
                    if revoked {
                        devices.retain(|device| device.id != "wa");
                    } else {
                        let device = devices.iter_mut().find(|device| device.id == "wa");
                        device.unwrap().monos = Some(vec!["m1".into()]);
                    }
                }
                request.reply(Ok(json!({"monoSessions": hidden.clone()})));
            };
            let (page, ()) = tokio::join!(asked, answered);
            if revoked {
                assert!(page.is_err());
            } else {
                assert!(!page.unwrap().to_string().contains("other"));
            }
        }

        // Another project is refused before the app is asked.
        let refused = host
            .handle_web(
                "web-narrowed",
                call(
                    "sessions.list",
                    json!({"projectId": "q", "includeMonoSessions": true}),
                ),
            )
            .await;
        assert_eq!(refused, Err(policy::Code::NotSelected.failure()));
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn folders_reach_web_devices_only_and_only_with_sessions_they_see() {
        let (host, events, phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(web_row("wr", "web-read"));
        host.add_device_for_test(control);
        let mut narrowed = web_row("wn", "web-narrowed");
        narrowed.permission = Permission::Control;
        narrowed.projects = Some(vec!["a".into()]);
        host.add_device_for_test(narrowed);
        // 30 sessions of project "a"; the oldest are in a folder, so a poll
        // must keep them although they are past the recent 20.
        let mut sessions: Vec<Value> = (0..30)
            .map(|i| json!({"id": format!("s{i}"), "projectId": "a", "title": "t"}))
            .collect();
        sessions.push(json!({"id": "b0", "projectId": "b", "title": "t"}));
        host.publish(json!({
            "projects": [{"id":"a"}, {"id":"b"}],
            "monos": [],
            "sessions": sessions,
            "folders": [
                {"id":"f1","projectId":"a","name":"Old","sessionIds":["s29","s28","gone"],"collapsed":true},
                {"id":"f2","projectId":"b","name":"Other","sessionIds":["b0"],"collapsed":false},
                {"id":"f3","projectId":"a","name":"Ghost","sessionIds":["gone"],"collapsed":false},
            ],
        }))
        .unwrap();
        let call = |method: &str, params: Value| json!({"version":VERSION,"id":"x","method":method,"params":params});
        let poll = host
            .handle_web("web-control", call("workspace.list", json!({})))
            .await
            .unwrap();
        let folders = poll["folders"].as_array().unwrap();
        assert_eq!(
            folders
                .iter()
                .map(|f| f["id"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["f1", "f2"],
            "a folder with no visible session is dropped, order kept"
        );
        assert_eq!(folders[0]["sessionIds"], json!(["s29", "s28"]));
        assert_eq!(folders[0]["collapsed"], true);
        let listed = |poll: &Value, id: &str| {
            poll["sessions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["id"] == id)
        };
        assert!(
            listed(&poll, "s29") && listed(&poll, "s28"),
            "foldered sessions are kept"
        );
        assert!(!listed(&poll, "s25"), "other old sessions stay paged");

        // A device narrowed to project "a" never learns of project "b"'s folder.
        let narrow = host
            .handle_web("web-narrowed", call("workspace.list", json!({})))
            .await
            .unwrap();
        assert_eq!(narrow["folders"].as_array().unwrap().len(), 1);
        assert_eq!(narrow["folders"][0]["id"], "f1");
        assert!(!narrow.to_string().contains("Other"));

        // A phone's catalog has no folders and no extra sessions.
        let poll = host
            .handle(&phone, call("workspace.list", json!({})))
            .await
            .unwrap();
        assert!(poll.get("folders").is_none());
        assert!(!listed(&poll, "s29"));

        // Paging never carries folders, and an unshared project's page is refused.
        let failure = host
            .handle_web(
                "web-narrowed",
                call("sessions.list", json!({"projectId":"b"})),
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("not_selected"));
        let page = host
            .handle_web(
                "web-narrowed",
                call("sessions.list", json!({"projectId":"a"})),
            )
            .await
            .unwrap();
        assert!(page.get("folders").is_none());
        assert!(!page.to_string().contains("b0"));

        // A phone may not call the folder methods at all.
        let refused = host
            .handle(
                &phone,
                call("folder.delete", json!({"projectId":"a","folderId":"f1"})),
            )
            .await
            .unwrap_err();
        assert_eq!(refused, "Unsupported mobile operation");
        assert!(events.try_recv().is_err());

        // Control devices reach the app; read-only and unselected ones do not.
        let create = call(
            "folder.create",
            json!({"projectId":"a","conversationIds":["s1"],"name":"New"}),
        );
        let failure = host
            .handle_web("web-read", create.clone())
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("read_only"));
        let failure = host
            .handle_web(
                "web-narrowed",
                call("folder.delete", json!({"projectId":"b","folderId":"f2"})),
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("not_selected"));
        assert!(
            events.try_recv().is_err(),
            "refused calls never reach the app"
        );
        let pending = host.handle_web("web-control", create);
        let reached = tokio::time::timeout(std::time::Duration::from_millis(200), pending).await;
        assert!(
            reached.is_err(),
            "a control device's call waits for the app"
        );
        match events.try_recv() {
            Ok(Event::Request(request)) => assert_eq!(request.method, "folder.create"),
            _ => panic!("the app got the request"),
        }
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_phone_registers_its_push_token_and_turns_categories_off() {
        let (host, _events, peer) = paired();
        let register = |params: Value| {
            host.handle(
                &peer,
                json!({"version":VERSION,"id":"p","method":"device.push","params":params}),
            )
        };
        assert!(register(json!({"token":"https://example.com"}))
            .await
            .is_err());
        register(json!({"token":"ExponentPushToken[abc]","disabled":["agentFinished"]}))
            .await
            .unwrap();
        assert_eq!(
            host.push_tokens("agentInput", None, None),
            ["ExponentPushToken[abc]"]
        );
        assert!(host.push_tokens("agentFinished", None, None).is_empty());
        let saved = std::fs::read_to_string(&host.path).unwrap();
        assert!(saved.contains("ExponentPushToken[abc]"));
        host.forget_push_tokens(&["ExponentPushToken[abc]".into()])
            .unwrap();
        assert!(host.push_tokens("agentInput", None, None).is_empty());
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_push_goes_only_to_phones_whose_selection_covers_it() {
        let (host, _events, _peer) = paired();
        let phone = |id: &str, token: &str, projects, monos| Device {
            id: id.into(),
            fingerprint: format!("fp-{id}"),
            push: Some(PushRegistration {
                token: token.into(),
                disabled: Vec::new(),
            }),
            projects,
            monos,
            ..phone_row()
        };
        host.add_device_for_test(phone("all", "ExponentPushToken[all]", None, None));
        host.add_device_for_test(phone(
            "narrow",
            "ExponentPushToken[narrow]",
            Some(vec!["p1".into()]),
            Some(vec!["m1".into()]),
        ));
        let tokens = |project, mono| host.push_tokens("agentInput", project, mono);
        assert_eq!(
            tokens(Some("p1"), None),
            ["ExponentPushToken[all]", "ExponentPushToken[narrow]"]
        );
        assert_eq!(tokens(Some("p2"), None), ["ExponentPushToken[all]"]);
        assert_eq!(tokens(None, Some("m2")), ["ExponentPushToken[all]"]);
        assert_eq!(
            tokens(None, Some("m1")),
            ["ExponentPushToken[all]", "ExponentPushToken[narrow]"]
        );
        // A habit run names both: each must be selected.
        assert_eq!(tokens(Some("p1"), Some("m2")), ["ExponentPushToken[all]"]);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_phone_connecting_and_going_is_audited() {
        let (host, _events, phone) = paired();
        let log =
            std::env::temp_dir().join(format!("monoptah-connect-audit-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        host.record_connection(DeviceKind::Phone, &phone, true);
        host.record_connection(DeviceKind::Phone, &phone, false);
        // A key with no row was never admitted and writes nothing.
        host.record_connection(DeviceKind::Phone, "unknown-key", true);
        let mut lines = audit::read_recent(&log, 50);
        lines.reverse();
        let ours: Vec<_> = lines
            .iter()
            .filter(|line| line["fingerprint"] == phone[..8] && line["transport"] == "quic")
            .map(|line| line["event"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(ours, ["connect", "disconnect"], "{lines:?}");
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_method_with_no_class_is_unsupported_for_every_device() {
        let (host, _events, phone) = paired();
        host.set_flags_for_test(true, true);
        host.add_device_for_test(web_row("web-1", "web-fingerprint"));
        let unknown = json!({"version":VERSION,"id":"u","method":"device.rename","params":{}});
        let phone_error = host.handle(&phone, unknown.clone()).await.unwrap_err();
        assert_eq!(phone_error, "Unsupported mobile operation");
        let web_error = host
            .handle_web("web-fingerprint", unknown)
            .await
            .unwrap_err();
        assert_eq!(web_error.code.as_deref(), Some("unsupported"));
        assert!(matches!(
            policy::authorize(
                &DeviceContext::phone(&phone_row()),
                "device.rename",
                &json!({})
            ),
            Err(denial) if denial.code == policy::Code::Unsupported
        ));
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_phone_that_leaves_is_audited() {
        let (host, _events, phone) = paired();
        let log =
            std::env::temp_dir().join(format!("monoptah-leave-audit-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        let leave = json!({"version":VERSION,"id":"l","method":"device.leave","params":{}});
        host.handle(&phone, leave).await.unwrap();
        let lines = audit::read_recent(&log, 50);
        assert!(
            lines.iter().any(|line| line["event"] == "revoke"
                && line["detail"] == "leave"
                && line["transport"] == "quic"
                && line["fingerprint"] == phone[..8]),
            "{lines:?}"
        );
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    fn web_row(id: &str, fingerprint: &str) -> Device {
        Device {
            id: id.into(),
            name: "Laptop".into(),
            fingerprint: fingerprint.into(),
            kind: DeviceKind::Web,
            permission: Permission::Read,
            server_device_id: Some("srv-1".into()),
            ..phone_row()
        }
    }

    fn watch_via(inner: &mut Inner, id: &str, peer: &str, via: DeviceKind) {
        let (sink, _receiver) = tokio::sync::mpsc::channel::<Value>(1);
        inner.watches.insert(
            id.into(),
            Watcher {
                peer: peer.into(),
                via,
                sink,
            },
        );
    }

    #[test]
    fn the_catalog_stays_published_while_either_transport_is_on() {
        let (host, _events, _peer) = paired();
        host.set_flags_for_test(false, false);
        assert!(!host.enabled());
        host.set_flags_for_test(true, false);
        assert!(host.enabled());
        // Web only: the app still publishes, but Settings' QUIC switch is off.
        host.set_flags_for_test(false, true);
        assert!(host.enabled());
        assert!(!host.status().enabled);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn the_web_transport_gets_no_push_registration_and_no_push_tokens() {
        let (host, _events, phone) = paired();
        host.set_flags_for_test(true, true);
        host.add_device_for_test(web_row("w", "web-fingerprint"));
        host.save(&host.inner.lock().unwrap().config.clone())
            .unwrap();
        let saved = std::fs::read(&host.path).unwrap();
        let error = host
            .handle_web(
                "web-fingerprint",
                json!({"version":VERSION,"id":"p","method":"device.push","params":{"token":"ExponentPushToken[web]"}}),
            )
            .await
            .unwrap_err();
        assert_eq!(error.error, "Unsupported mobile operation");
        assert_eq!(error.code.as_deref(), Some("unsupported"));
        // Refused before any config write: the saved file is byte for byte the same.
        assert_eq!(std::fs::read(&host.path).unwrap(), saved);
        assert!(host
            .inner
            .lock()
            .unwrap()
            .config
            .devices
            .iter()
            .all(|device| device.kind != DeviceKind::Web || device.push.is_none()));
        // A web row that somehow carries a token is still never notified.
        {
            let mut inner = host.inner.lock().unwrap();
            let web = inner
                .config
                .devices
                .iter_mut()
                .find(|device| device.kind == DeviceKind::Web)
                .unwrap();
            web.push = Some(PushRegistration {
                token: "ExponentPushToken[web]".into(),
                disabled: Vec::new(),
            });
        }
        assert!(host.push_tokens("agentInput", None, None).is_empty());
        // Forgetting a token never touches a web row either.
        host.forget_push_tokens(&["ExponentPushToken[web]".into()])
            .unwrap();
        assert!(host
            .inner
            .lock()
            .unwrap()
            .config
            .devices
            .iter()
            .any(|device| device.kind == DeviceKind::Web && device.push.is_some()));
        host.handle(
            &phone,
            json!({"version":VERSION,"id":"p","method":"device.push","params":{"token":"ExponentPushToken[phone]"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            host.push_tokens("agentInput", None, None),
            ["ExponentPushToken[phone]"]
        );
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    /// A watch request from a device, with a sink that is never read.
    fn watch_request() -> (Value, WatchSink) {
        let (sink, _receiver) = tokio::sync::mpsc::channel::<Value>(1);
        (
            json!({"version":VERSION,"method":"conversation.watch","params":{"conversationId":"c"}}),
            sink,
        )
    }

    /// The host stops waiting for `file.prepare` after [`LONG_REPLY_WAIT`], but the app's thread may still hash or
    /// upload: the slot must stay taken until the app answers, or a stuck upload lets the device start more work than
    /// the allowance.
    #[tokio::test(start_paused = true)]
    async fn a_prepare_slot_stays_taken_after_the_host_stops_waiting_until_the_app_answers() {
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("slot-owner", "web-slot-owner");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        let held = || {
            PREPARES
                .lock()
                .unwrap()
                .get("slot-owner")
                .copied()
                .unwrap_or(0)
        };
        let call = json!({"version":VERSION,"id":"x","method":"file.prepare","params":{"path":"/tmp/a.png"}});
        let failure = host.handle_web("web-slot-owner", call).await.unwrap_err();
        assert_eq!(failure.error, "Desktop did not answer");
        assert_eq!(held(), 1, "the work is still running in the app");
        let Ok(Event::Request(request)) = events.try_recv() else {
            panic!("the app got the request");
        };
        request.reply(Ok(json!({})));
        assert_eq!(held(), 0, "answered: the place is free again");
    }

    /// An app thread that never answers must not keep its place for ever: after [`PREPARE_WATCHDOG`] (twice the host's
    /// own wait) the place is taken back, and when the app finally drops the request it frees nothing a later call holds.
    #[tokio::test(start_paused = true)]
    async fn a_prepare_slot_of_a_hung_app_is_taken_back_by_the_watchdog_once() {
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("hung-owner", "web-hung-owner");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        let held = || {
            PREPARES
                .lock()
                .unwrap()
                .get("hung-owner")
                .copied()
                .unwrap_or(0)
        };
        let call = json!({"version":VERSION,"id":"h","method":"file.prepare","params":{"path":"/tmp/a.png"}});
        let failure = host.handle_web("web-hung-owner", call).await.unwrap_err();
        assert_eq!(failure.error, "Desktop did not answer");
        assert_eq!(
            held(),
            1,
            "the host stopped waiting, the app has not answered"
        );
        // Honest work keeps its place until the watchdog bound.
        tokio::time::advance(PREPARE_WATCHDOG - LONG_REPLY_WAIT - Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
        assert_eq!(held(), 1);
        tokio::time::advance(Duration::from_secs(2)).await;
        tokio::task::yield_now().await;
        assert_eq!(held(), 0, "a hung app does not keep the place for ever");
        // A later call takes a place; the hung request finally dropping must not free that one.
        let later = PrepareSlot::take("hung-owner").unwrap();
        let Ok(Event::Request(request)) = events.try_recv() else {
            panic!("the app got the request");
        };
        drop(request);
        assert_eq!(held(), 1, "the late drop freed only what it still held");
        drop(later);
        assert_eq!(held(), 0);
    }

    fn reset_call(params: Value) -> Value {
        json!({"version":VERSION,"id":"r","method":"mono.reset","params":params})
    }

    #[tokio::test]
    async fn a_web_mono_reset_needs_an_accepted_ticket_and_every_refusal_is_audited() {
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        let log =
            std::env::temp_dir().join(format!("monoptah-reset-audit-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        let seen = Arc::new(Mutex::new(Vec::<(String, String, String)>::new()));
        let verdict = Arc::new(Mutex::new(TicketCheck::Rejected));
        {
            let (seen, verdict) = (seen.clone(), verdict.clone());
            host.set_mono_reset_ticket_verifier(move |device, ticket, mono| {
                seen.lock().unwrap().push((device, ticket, mono));
                *verdict.lock().unwrap()
            });
        }
        // No ticket, an empty one and an oversized one never reach the server.
        for params in [
            json!({"monoId": "m1"}),
            json!({"monoId": "m1", "ticket": ""}),
            json!({"monoId": "m1", "ticket": "x".repeat(4097)}),
        ] {
            let failure = host
                .handle_web("web-control", reset_call(params))
                .await
                .unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("fresh_required"));
        }
        assert!(seen.lock().unwrap().is_empty());
        // A rejected, an unreachable and an unidentified check fail closed.
        for check in [
            TicketCheck::Rejected,
            TicketCheck::Unreachable,
            TicketCheck::NoIdentity,
        ] {
            *verdict.lock().unwrap() = check;
            let failure = host
                .handle_web(
                    "web-control",
                    reset_call(json!({"monoId": "m1", "ticket": "fake-ticket"})),
                )
                .await
                .unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("fresh_required"), "{check:?}");
        }
        assert_eq!(
            seen.lock().unwrap()[0],
            (
                "srv-1".to_owned(),
                "fake-ticket".to_owned(),
                "m1".to_owned()
            )
        );
        assert!(events.try_recv().is_err(), "nothing reached the app");
        let lines = audit::read_recent(&log, 50);
        let refused: Vec<_> = lines
            .iter()
            .filter(|line| line["event"] == "mono_reset_ticket_refused")
            .map(|line| line["detail"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(refused.len(), 6, "{lines:?}");
        for reason in ["no ticket", "rejected", "unreachable", "no_identity"] {
            let want = format!("{reason} mono=m1");
            assert!(refused.contains(&want), "{want}: {refused:?}");
        }
        assert!(
            !format!("{lines:?}").contains("fake-ticket"),
            "the ticket is never audited"
        );
        // An accepted ticket is forwarded to the app, which answers.
        *verdict.lock().unwrap() = TicketCheck::Accepted;
        let answering = tokio::spawn(async move {
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            assert_eq!(request.method, "mono.reset");
            assert_eq!(request.params["monoId"], "m1");
            request.reply(Ok(Value::Null));
        });
        let answer = host
            .handle_web(
                "web-control",
                reset_call(json!({"monoId": "m1", "ticket": "fake-ticket"})),
            )
            .await
            .unwrap();
        assert_eq!(answer, Value::Null);
        answering.await.unwrap();
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    fn approve_call(method: &str, params: Value) -> Value {
        json!({"version":VERSION,"id":"a","method":method,"params":params})
    }

    /// A host with a confirmed web approver (`srv-1`, Read, selection `p1` and `m1`) and one device
    /// waiting for confirmation (`srv-new`), and a ticket verifier that records what it was asked.
    #[allow(clippy::type_complexity)]
    fn approval_world() -> (
        MobileHost,
        Arc<Mutex<Vec<(String, String, String, String)>>>,
        Arc<Mutex<TicketCheck>>,
    ) {
        let (host, _events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut approver = web_row("wa", "web-approver");
        approver.projects = Some(vec!["p1".into()]);
        approver.monos = Some(vec!["m1".into()]);
        host.add_device_for_test(approver);
        host.web.pending().insert("web-new", "Work PC", "srv-new");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let verdict = Arc::new(Mutex::new(TicketCheck::Accepted));
        {
            let (seen, verdict) = (seen.clone(), verdict.clone());
            host.set_approve_ticket_verifier(move |approver, ticket, target, decision| {
                seen.lock()
                    .unwrap()
                    .push((approver, ticket, target, decision));
                *verdict.lock().unwrap()
            });
        }
        (host, seen, verdict)
    }

    fn row_of(host: &MobileHost, server_id: &str) -> Option<Device> {
        host.inner
            .lock()
            .unwrap()
            .config
            .devices
            .iter()
            .find(|device| device.server_device_id.as_deref() == Some(server_id))
            .cloned()
    }

    #[tokio::test]
    async fn a_web_device_confirms_a_pending_device_with_read_and_its_own_selection() {
        let (host, seen, _verdict) = approval_world();
        let log =
            std::env::temp_dir().join(format!("monoptah-approve-audit-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        let answer = host
            .handle_web(
                "web-approver",
                approve_call(
                    "device.confirm",
                    json!({"deviceId": "SRV-NEW", "ticket": "fake-ticket"}),
                ),
            )
            .await
            .unwrap();
        assert_eq!(answer, Value::Null);
        assert_eq!(
            seen.lock().unwrap().as_slice(),
            [(
                "srv-1".to_owned(),
                "fake-ticket".to_owned(),
                "SRV-NEW".to_owned(),
                "confirm".to_owned()
            )]
        );
        // The row is the desktop's own: Read, never Control, and no wider than the approver.
        let row = row_of(&host, "srv-new").expect("the device was confirmed");
        assert_eq!(row.fingerprint, "web-new");
        assert_eq!(row.kind, DeviceKind::Web);
        assert_eq!(row.permission, Permission::Read);
        assert_eq!(row.projects, Some(vec!["p1".to_owned()]));
        assert_eq!(row.monos, Some(vec!["m1".to_owned()]));
        assert!(host.web.pending().is_empty());
        let lines = audit::read_recent(&log, 50);
        let confirm = lines
            .iter()
            .find(|line| line["event"] == "confirm")
            .unwrap_or_else(|| panic!("{lines:?}"));
        assert_eq!(confirm["detail"], "approved_by:wa");
        assert!(
            lines.iter().any(|line| line["event"] == "call"
                && line["method"] == "device.confirm"
                && line["deviceId"] == "wa"
                && line["outcome"] == "ok"),
            "{lines:?}"
        );
        assert!(!format!("{lines:?}").contains("fake-ticket"));
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_web_device_denies_a_pending_device_with_a_deny_ticket() {
        let (host, seen, _verdict) = approval_world();
        let log =
            std::env::temp_dir().join(format!("monoptah-deny-audit-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        let answer = host
            .handle_web(
                "web-approver",
                approve_call(
                    "device.deny",
                    json!({"deviceId": "srv-new", "ticket": "deny-ticket"}),
                ),
            )
            .await
            .unwrap();
        assert_eq!(answer, Value::Null);
        // The ticket is spent for the deny decision, never for a confirm.
        assert_eq!(seen.lock().unwrap()[0].3, "deny");
        assert!(row_of(&host, "srv-new").is_none(), "no row is written");
        assert!(host.web.pending().is_empty());
        // A denied device is remembered as revoked, so a sync neither lists it nor confirms it.
        assert!(host
            .inner
            .lock()
            .unwrap()
            .config
            .web_revoked
            .iter()
            .any(|id| id.eq_ignore_ascii_case("srv-new")));
        let lines = audit::read_recent(&log, 50);
        let deny = lines
            .iter()
            .find(|line| line["event"] == "deny")
            .unwrap_or_else(|| panic!("{lines:?}"));
        assert_eq!(deny["detail"], "denied_by:wa");
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_missing_or_refused_approval_ticket_writes_nothing_and_is_audited() {
        let (host, seen, verdict) = approval_world();
        let log =
            std::env::temp_dir().join(format!("monoptah-approve-refuse-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        for method in ["device.confirm", "device.deny"] {
            // No ticket, an empty one and an oversized one never reach the server.
            for params in [
                json!({"deviceId": "srv-new"}),
                json!({"deviceId": "srv-new", "ticket": ""}),
                json!({"deviceId": "srv-new", "ticket": "x".repeat(4097)}),
            ] {
                let failure = host
                    .handle_web("web-approver", approve_call(method, params))
                    .await
                    .unwrap_err();
                assert_eq!(failure.code.as_deref(), Some("fresh_required"), "{method}");
            }
            // A wrong, expired or unverifiable ticket fails closed.
            for check in [
                TicketCheck::Rejected,
                TicketCheck::Unreachable,
                TicketCheck::NoIdentity,
            ] {
                *verdict.lock().unwrap() = check;
                let failure = host
                    .handle_web(
                        "web-approver",
                        approve_call(method, json!({"deviceId": "srv-new", "ticket": "wrong"})),
                    )
                    .await
                    .unwrap_err();
                assert_eq!(failure.code.as_deref(), Some("fresh_required"), "{check:?}");
            }
        }
        // Only the three checked calls per method reached the server, each for its own decision.
        let asked: Vec<String> = seen.lock().unwrap().iter().map(|a| a.3.clone()).collect();
        assert_eq!(
            asked,
            ["confirm", "confirm", "confirm", "deny", "deny", "deny"]
        );
        assert!(row_of(&host, "srv-new").is_none());
        assert!(host.web.pending().contains("web-new"), "still waiting");
        let lines = audit::read_recent(&log, 100);
        let refused: Vec<String> = lines
            .iter()
            .filter(|line| line["event"] == "approve_ticket_refused")
            .map(|line| line["detail"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(refused.len(), 12, "{lines:?}");
        for want in [
            "no ticket confirm target=srv-new",
            "rejected deny target=srv-new",
            "unreachable confirm target=srv-new",
            "no_identity deny target=srv-new",
        ] {
            assert!(refused.contains(&want.to_owned()), "{want}: {refused:?}");
        }
        assert!(
            !format!("{lines:?}").contains("wrong"),
            "no ticket is logged"
        );
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn an_approval_that_the_host_would_refuse_never_spends_a_ticket() {
        let (host, seen, _verdict) = approval_world();
        let ask = |peer: &'static str, method: &'static str, params: Value| {
            let host = host.clone();
            async move {
                host.handle_web(peer, approve_call(method, params))
                    .await
                    .unwrap_err()
            }
        };
        for method in ["device.confirm", "device.deny"] {
            // A device cannot answer for itself (compared without case).
            let own = ask(
                "web-approver",
                method,
                json!({"deviceId": "SRV-1", "ticket": "t"}),
            )
            .await;
            assert_eq!(own.code.as_deref(), Some("forbidden"), "{method}");
            // An unknown id, an id that is not waiting and a missing id.
            for params in [
                json!({"deviceId": "nobody", "ticket": "t"}),
                json!({"deviceId": "srv-new-2", "ticket": "t"}),
            ] {
                let failure = ask("web-approver", method, params).await;
                assert_eq!(failure.code.as_deref(), Some("not_found"), "{method}");
            }
            let missing = ask("web-approver", method, json!({"ticket": "t"})).await;
            assert_eq!(missing.error, "Invalid mobile parameters", "{method}");
            // A device that is not confirmed here is not admitted at all.
            let stranger = ask(
                "web-stranger",
                method,
                json!({"deviceId": "srv-new", "ticket": "t"}),
            )
            .await;
            assert_eq!(stranger.code.as_deref(), Some("revoked"), "{method}");
        }
        assert!(seen.lock().unwrap().is_empty(), "no ticket was spent");
        assert!(host.web.pending().contains("web-new"));
        assert!(row_of(&host, "srv-new").is_none());
        // A device that was answered (here: denied through the desktop) is no longer waiting.
        host.web_deny("web-new").unwrap();
        let gone = ask(
            "web-approver",
            "device.confirm",
            json!({"deviceId": "srv-new", "ticket": "t"}),
        )
        .await;
        assert_eq!(gone.code.as_deref(), Some("not_found"));
        assert!(seen.lock().unwrap().is_empty());
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_phone_cannot_answer_a_pending_device() {
        let (host, _seen, _verdict) = approval_world();
        let phone = {
            let inner = host.inner.lock().unwrap();
            inner
                .config
                .devices
                .iter()
                .find(|device| device.kind == DeviceKind::Phone)
                .unwrap()
                .fingerprint
                .clone()
        };
        for method in ["device.confirm", "device.deny"] {
            let failure = host
                .handle_from(
                    DeviceKind::Phone,
                    &phone,
                    approve_call(method, json!({"deviceId": "srv-new", "ticket": "t"})),
                )
                .await
                .unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("unsupported"), "{method}");
        }
        assert!(host.web.pending().contains("web-new"));
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn the_desktop_can_still_revoke_a_device_that_a_web_device_confirmed() {
        let (host, _seen, _verdict) = approval_world();
        host.handle_web(
            "web-approver",
            approve_call(
                "device.confirm",
                json!({"deviceId": "srv-new", "ticket": "t"}),
            ),
        )
        .await
        .unwrap();
        let row = row_of(&host, "srv-new").unwrap();
        host.web_revoke(&row.id).unwrap();
        assert!(row_of(&host, "srv-new").is_none());
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    fn browser_call(params: Value) -> Value {
        json!({"version":VERSION,"id":"b","method":"mono.browserUpdate","params":params})
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn a_web_browser_raise_needs_an_accepted_browser_ticket_and_no_desktop_opt_in() {
        let _serial = policy::TEST_SETTINGS_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        host.add_device_for_test(web_row("wr", "web-read"));
        let log =
            std::env::temp_dir().join(format!("monoptah-browser-audit-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        let seen = Arc::new(Mutex::new(Vec::<(String, String, String)>::new()));
        let verdict = Arc::new(Mutex::new(TicketCheck::Rejected));
        {
            let (seen, verdict) = (seen.clone(), verdict.clone());
            host.set_mono_browser_ticket_verifier(move |device, ticket, mono| {
                seen.lock().unwrap().push((device, ticket, mono));
                *verdict.lock().unwrap()
            });
        }
        // A reset ticket check is never asked for a browser change.
        host.set_mono_reset_ticket_verifier(|_, _, _| panic!("not a reset"));
        let raise = json!({"monoId": "m1", "enabled": true, "ticket": "fake-ticket"});

        // A read-only device never gets as far as the ticket.
        let failure = host
            .handle_web("web-read", browser_call(raise.clone()))
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("read_only"));
        assert!(seen.lock().unwrap().is_empty());
        // A wrong or expired ticket (the server's 404), an unreachable server
        // and a missing identity all fail closed, audited without the ticket.
        for check in [
            TicketCheck::Rejected,
            TicketCheck::Unreachable,
            TicketCheck::NoIdentity,
        ] {
            *verdict.lock().unwrap() = check;
            let failure = host
                .handle_web("web-control", browser_call(raise.clone()))
                .await
                .unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("fresh_required"), "{check:?}");
        }
        for params in [
            json!({"monoId": "m1", "ticket": ""}),
            json!({"monoId": "m1", "ticket": 5}),
        ] {
            let failure = host
                .handle_web("web-control", browser_call(params))
                .await
                .unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("fresh_required"));
        }
        assert_eq!(
            seen.lock().unwrap()[0],
            (
                "srv-1".to_owned(),
                "fake-ticket".to_owned(),
                "m1".to_owned()
            )
        );
        assert!(events.try_recv().is_err(), "nothing reached the app");
        let lines = audit::read_recent(&log, 50);
        let refused = lines
            .iter()
            .filter(|line| line["event"] == "mono_browser_ticket_refused")
            .count();
        assert_eq!(refused, 5, "{lines:?}");
        assert!(!format!("{lines:?}").contains("fake-ticket"));

        // An accepted ticket reaches the app as verified, without the ticket.
        *verdict.lock().unwrap() = TicketCheck::Accepted;
        let answering = tokio::spawn(async move {
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            assert_eq!(request.method, "mono.browserUpdate");
            assert_eq!(request.params["ticketVerified"], true);
            assert!(request.params.get("ticket").is_none());
            request.reply(Ok(Value::Null));
            events
        });
        host.handle_web("web-control", browser_call(raise.clone()))
            .await
            .unwrap();
        let events = answering.await.unwrap();

        // A device's own `ticketVerified` is dropped: a lowering without a
        // ticket reaches the app unverified, and no ticket is checked.
        let before = seen.lock().unwrap().len();
        let answering = tokio::spawn(async move {
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            assert!(request.params.get("ticketVerified").is_none());
            request.reply(Ok(Value::Null));
        });
        host.handle_web(
            "web-control",
            browser_call(json!({"monoId": "m1", "enabled": false, "ticketVerified": true})),
        )
        .await
        .unwrap();
        answering.await.unwrap();
        assert_eq!(seen.lock().unwrap().len(), before);
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    fn vault_call(method: &str, params: Value) -> Value {
        json!({"version":VERSION,"id":"v","method":method,"params":params})
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn a_vault_reveal_or_re_point_spends_a_vault_ticket_and_never_a_devices_flag() {
        let _serial = policy::TEST_SETTINGS_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        let log =
            std::env::temp_dir().join(format!("monoptah-vault-audit-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        // The server accepts a ticket only for the scope it was minted for: one ticket for the
        // Mono m1, one for the vault.
        let seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        {
            let seen = seen.clone();
            host.set_mono_browser_ticket_verifier(move |_, ticket, scope| {
                seen.lock().unwrap().push((ticket.clone(), scope.clone()));
                match (ticket.as_str(), scope.as_str()) {
                    ("fake-mono-ticket", "m1") | ("fake-vault-ticket", VAULT_TICKET_SCOPE) => {
                        TicketCheck::Accepted
                    }
                    _ => TicketCheck::Rejected,
                }
            });
        }
        // A ticket minted for a Mono never reveals or re-points a vault entry, and a vault
        // ticket never raises a Mono's browser.
        for (method, params) in [
            (
                "vault.reveal",
                json!({"name": "Shop", "ticket": "fake-mono-ticket"}),
            ),
            (
                "vault.update",
                json!({"name": "Shop", "origin": "https://attacker.example", "ticket": "fake-mono-ticket"}),
            ),
            (
                "vault.remove",
                json!({"name": "Shop", "ticket": "fake-mono-ticket"}),
            ),
            (
                "mono.browserUpdate",
                json!({"monoId": "m1", "enabled": true, "ticket": "fake-vault-ticket"}),
            ),
        ] {
            let failure = host
                .handle_web("web-control", vault_call(method, params))
                .await
                .unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("fresh_required"), "{method}");
        }
        let scopes: Vec<String> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|(_, s)| s.clone())
            .collect();
        assert_eq!(scopes, ["vault", "vault", "vault", "m1"]);
        assert!(events.try_recv().is_err(), "nothing reached the app");

        // A device's own `ticketVerified` is dropped: a reveal without a ticket reaches the app
        // unverified (where it is refused), and no ticket is checked.
        let before = seen.lock().unwrap().len();
        let answering = tokio::spawn(async move {
            for method in ["vault.reveal", "vault.remove"] {
                let Ok(Event::Request(request)) = events.recv().await else {
                    panic!("expected a request");
                };
                assert_eq!(request.method, method);
                assert!(request.params.get("ticketVerified").is_none(), "{method}");
                request.reply(Err(policy::Code::FreshRequired.failure()));
            }
            events
        });
        for method in ["vault.reveal", "vault.remove"] {
            let failure = host
                .handle_web(
                    "web-control",
                    vault_call(method, json!({"name": "Shop", "ticketVerified": true})),
                )
                .await
                .unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("fresh_required"), "{method}");
        }
        let events = answering.await.unwrap();
        assert_eq!(seen.lock().unwrap().len(), before);

        // The vault's own ticket reaches the app as verified, without the ticket.
        let answering = tokio::spawn(async move {
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            assert_eq!(request.method, "vault.reveal");
            assert_eq!(request.params["ticketVerified"], true);
            assert!(request.params.get("ticket").is_none());
            request.reply(Ok(json!({"value": "fake-vault-value-123"})));
        });
        host.handle_web(
            "web-control",
            vault_call(
                "vault.reveal",
                json!({"name": "Shop", "ticket": "fake-vault-ticket"}),
            ),
        )
        .await
        .unwrap();
        answering.await.unwrap();
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn full_access_on_a_mono_chat_needs_a_web_passkey_ticket_for_that_mono() {
        let _serial = policy::TEST_SETTINGS_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        {
            let seen = seen.clone();
            host.set_mono_browser_ticket_verifier(move |_, _, mono| {
                seen.lock().unwrap().push(mono);
                TicketCheck::Accepted
            });
        }
        let configure = |params: Value| json!({"version":VERSION,"id":"c","method":"session.configure","params":params});
        // Full access on a session (not a Mono's chat): refused, the ticket is not spent.
        let failure = host
            .handle_web(
                "web-control",
                configure(json!({"conversationId": "s1", "runtimeMode": "full-access",
                    "confirmFullAccess": true, "ticket": "t"})),
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("forbidden"));
        // A device's own `ticketVerified` is dropped: no ticket, no Full access.
        let failure = host
            .handle_web(
                "web-control",
                configure(
                    json!({"conversationId": "mono:m1", "runtimeMode": "full-access",
                    "confirmFullAccess": true, "ticketVerified": true}),
                ),
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("fresh_required"));
        assert!(seen.lock().unwrap().is_empty());
        assert!(events.try_recv().is_err(), "nothing reached the app");
        // The ticket is checked for the Mono the chat belongs to, and the app gets the call
        // verified, without the ticket.
        let answering = tokio::spawn(async move {
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            assert_eq!(request.method, "session.configure");
            assert_eq!(request.params["ticketVerified"], true);
            assert!(request.params.get("ticket").is_none());
            request.reply(Ok(Value::Null));
        });
        host.handle_web(
            "web-control",
            configure(
                json!({"conversationId": "mono:m1", "runtimeMode": "full-access",
                "confirmFullAccess": true, "ticket": "t"}),
            ),
        )
        .await
        .unwrap();
        answering.await.unwrap();
        assert_eq!(*seen.lock().unwrap(), ["m1"]);
        // A call that names one Mono and changes another is refused before its ticket is spent.
        for (method, params) in [
            (
                "session.configure",
                json!({"monoId": "m1", "conversationId": "mono:m2", "runtimeMode": "full-access",
                    "confirmFullAccess": true, "ticket": "t"}),
            ),
            (
                "mono.browserUpdate",
                json!({"monoId": "m2", "conversationId": "mono:m1", "enabled": true,
                    "ticket": "t"}),
            ),
        ] {
            let call = json!({"version":VERSION,"id":"c2","method":method,"params":params});
            let failure = host.handle_web("web-control", call).await.unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("forbidden"), "{method}");
        }
        assert_eq!(*seen.lock().unwrap(), ["m1"], "no ticket was spent");
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_web_mono_reset_with_no_command_id_never_spends_a_ticket() {
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        let asked = Arc::new(Mutex::new(0u32));
        let counter = asked.clone();
        host.set_mono_reset_ticket_verifier(move |_, _, _| {
            *counter.lock().unwrap() += 1;
            TicketCheck::Accepted
        });
        let call = json!({"version":VERSION,"method":"mono.reset","params":{"monoId":"m1","ticket":"fake-ticket"}});
        let failure = host.handle_web("web-control", call).await.unwrap_err();
        assert_eq!(failure.error, "Missing command ID");
        assert_eq!(*asked.lock().unwrap(), 0, "the verifier was never called");
        assert!(events.try_recv().is_err());
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_web_mono_reset_is_decided_again_after_the_ticket_check() {
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        // While the server answers, the device is lowered to read-only.
        let lowered = host.clone();
        host.set_mono_reset_ticket_verifier(move |_, _, _| {
            let mut inner = lowered.inner.lock().unwrap();
            if let Some(device) = inner
                .config
                .devices
                .iter_mut()
                .find(|device| device.id == "wc")
            {
                device.permission = Permission::Read;
            }
            TicketCheck::Accepted
        });
        let failure = host
            .handle_web(
                "web-control",
                reset_call(json!({"monoId": "m1", "ticket": "fake-ticket"})),
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("read_only"));
        assert!(events.try_recv().is_err(), "nothing reached the app");
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    fn delete_call(params: Value) -> Value {
        json!({"version":VERSION,"id":"d","method":"mono.delete","params":params})
    }

    #[tokio::test]
    async fn a_web_mono_delete_spends_a_ticket_of_its_own_for_that_mono_once() {
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        host.add_device_for_test(web_row("wr", "web-read"));
        let log =
            std::env::temp_dir().join(format!("monoptah-delete-audit-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        // The server: each ticket is bound to one string and is accepted once for exactly that.
        let tickets = Arc::new(Mutex::new(HashMap::from([
            ("fake-reset-m1".to_owned(), "m1".to_owned()),
            ("fake-delete-m1".to_owned(), "delete:m1".to_owned()),
            ("fake-delete-m2".to_owned(), "delete:m2".to_owned()),
        ])));
        let asked = Arc::new(Mutex::new(0u32));
        {
            let (tickets, asked) = (tickets.clone(), asked.clone());
            host.set_mono_reset_ticket_verifier(move |_, ticket, binding| {
                *asked.lock().unwrap() += 1;
                let mut tickets = tickets.lock().unwrap();
                if tickets.get(&ticket) == Some(&binding) {
                    tickets.remove(&ticket);
                    TicketCheck::Accepted
                } else {
                    TicketCheck::Rejected
                }
            });
        }
        let code = |answer: Result<Value, Failure>| answer.unwrap_err().code;
        let fresh = Some("fresh_required".to_owned());
        // Refused before any ticket is spent: a read-only device, no ticket, a flag the device
        // set itself, no Mono, and a command with no id.
        let answer = host
            .handle_web(
                "web-read",
                delete_call(json!({"monoId": "m1", "ticket": "fake-delete-m1"})),
            )
            .await;
        assert_eq!(code(answer).as_deref(), Some("read_only"));
        for params in [
            json!({"monoId": "m1"}),
            json!({"monoId": "m1", "ticket": ""}),
            json!({"monoId": "m1", "ticket": 5}),
            json!({"monoId": "m1", "ticketVerified": true}),
            json!({"ticket": "fake-delete-m1"}),
            json!({"monoId": "delete:m1", "ticket": "fake-delete-m1"}),
        ] {
            let answer = host.handle_web("web-control", delete_call(params)).await;
            assert_eq!(code(answer), fresh);
        }
        let nameless = json!({"version":VERSION,"method":"mono.delete","params":{"monoId":"m1","ticket":"fake-delete-m1"}});
        assert_eq!(
            host.handle_web("web-control", nameless)
                .await
                .unwrap_err()
                .error,
            "Missing command ID"
        );
        // A delete ticket never resets, not even through a made-up Mono id.
        let answer = host
            .handle_web(
                "web-control",
                reset_call(json!({"monoId": "delete:m1", "ticket": "fake-delete-m1"})),
            )
            .await;
        assert_eq!(code(answer), fresh);
        assert_eq!(*asked.lock().unwrap(), 0, "no ticket reached the server");
        // The wrong action or the wrong Mono.
        for call in [
            delete_call(json!({"monoId": "m1", "ticket": "fake-reset-m1"})),
            delete_call(json!({"monoId": "m1", "ticket": "fake-delete-m2"})),
            reset_call(json!({"monoId": "m1", "ticket": "fake-delete-m1"})),
        ] {
            assert_eq!(code(host.handle_web("web-control", call).await), fresh);
        }
        assert_eq!(tickets.lock().unwrap().len(), 3, "none was accepted");
        assert!(events.try_recv().is_err(), "nothing reached the app");
        // The right one reaches the app as verified, without the ticket.
        let app = events.clone();
        let answering = tokio::spawn(async move {
            let Ok(Event::Request(request)) = app.recv().await else {
                panic!("expected a request");
            };
            assert_eq!(request.method, "mono.delete");
            assert_eq!(
                request.params,
                json!({"monoId": "m1", "ticketVerified": true})
            );
            request.reply(Ok(Value::Null));
        });
        let good = delete_call(json!({"monoId": "m1", "ticket": "fake-delete-m1"}));
        assert_eq!(
            host.handle_web("web-control", good.clone()).await.unwrap(),
            Value::Null
        );
        answering.await.unwrap();
        // And never twice.
        assert_eq!(code(host.handle_web("web-control", good).await), fresh);
        assert!(events.try_recv().is_err());
        let lines = audit::read_recent(&log, 100);
        let refused = |event: &str, detail: &str| {
            lines
                .iter()
                .any(|line| line["event"] == event && line["detail"] == detail)
        };
        for detail in ["no ticket mono=m1", "no mono mono=", "rejected mono=m1"] {
            assert!(
                refused("mono_delete_ticket_refused", detail),
                "{detail}: {lines:?}"
            );
        }
        assert!(refused("mono_reset_ticket_refused", "rejected mono=m1"));
        assert!(
            lines.iter().any(|line| line["method"] == "mono.delete"
                && line["monoId"] == "m1"
                && line["outcome"] == "ok"),
            "a delete is recorded: {lines:?}"
        );
        assert!(!format!("{lines:?}").contains("fake-"), "no ticket is kept");
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_web_mono_delete_fails_closed_and_is_decided_again_after_the_ticket_check() {
        let (host, events, phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(control);
        let call = || delete_call(json!({"monoId": "m1", "ticket": "fake-ticket"}));
        // An unreachable server or a desktop with no identity deletes nothing.
        for check in [TicketCheck::Unreachable, TicketCheck::NoIdentity] {
            host.set_mono_reset_ticket_verifier(move |_, _, _| check);
            let failure = host.handle_web("web-control", call()).await.unwrap_err();
            assert_eq!(failure.code.as_deref(), Some("fresh_required"), "{check:?}");
        }
        // Changed while the server answers: narrowed to other Monos, lowered to read-only, revoked.
        type Change = fn(&mut Vec<Device>);
        let changes: [(Change, &str); 3] = [
            (
                |devices| {
                    let row = devices.iter_mut().find(|d| d.id == "wc").unwrap();
                    row.monos = Some(vec!["m2".into()]);
                },
                "not_selected",
            ),
            (
                |devices| {
                    let row = devices.iter_mut().find(|d| d.id == "wc").unwrap();
                    row.monos = None;
                    row.permission = Permission::Read;
                },
                "read_only",
            ),
            (|devices| devices.retain(|d| d.id != "wc"), "revoked"),
        ];
        for (change, code) in changes {
            for device in &mut host.inner.lock().unwrap().config.devices {
                if device.id == "wc" {
                    device.permission = Permission::Control;
                    device.monos = None;
                }
            }
            let changed = host.clone();
            host.set_mono_reset_ticket_verifier(move |_, _, _| {
                change(&mut changed.inner.lock().unwrap().config.devices);
                TicketCheck::Accepted
            });
            let failure = host.handle_web("web-control", call()).await.unwrap_err();
            assert_eq!(failure.code.as_deref(), Some(code));
        }
        // A phone has no passkey: it is refused with or without a ticket.
        host.set_mono_reset_ticket_verifier(|_, _, _| panic!("a phone spends no ticket"));
        for params in [
            json!({"monoId": "m1"}),
            json!({"monoId": "m1", "ticket": "fake-ticket", "ticketVerified": true}),
        ] {
            let error = host.handle(&phone, delete_call(params)).await.unwrap_err();
            assert_eq!(error, policy::Code::Forbidden.message());
        }
        assert!(events.try_recv().is_err(), "nothing reached the app");
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    /// The device is revoked after the app deleted the Mono and before it answered: the caller and
    /// the audit log hear what happened. Every other outcome still ends as `revoked`.
    #[tokio::test]
    async fn a_finished_mono_delete_is_told_even_to_a_device_revoked_meanwhile() {
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let log =
            std::env::temp_dir().join(format!("monoptah-delete-late-{}", uuid::Uuid::new_v4()));
        let _turn = audit::test_log(&log);
        host.set_mono_reset_ticket_verifier(|_, _, _| TicketCheck::Accepted);
        for (call, answer, expected) in [
            (
                delete_call(json!({"monoId": "m1", "ticket": "fake-ticket"})),
                Ok(Value::Null),
                None,
            ),
            (
                delete_call(json!({"monoId": "m1", "ticket": "fake-ticket"})),
                Err(Failure::from("Mono is no longer available")),
                Some("revoked"),
            ),
            (
                reset_call(json!({"monoId": "m1", "ticket": "fake-ticket"})),
                Ok(Value::Null),
                Some("revoked"),
            ),
        ] {
            let mut control = web_row("wc", "web-control");
            control.permission = Permission::Control;
            host.add_device_for_test(control);
            let (app, revoker) = (events.clone(), host.clone());
            let answering = tokio::spawn(async move {
                let Ok(Event::Request(request)) = app.recv().await else {
                    panic!("expected a request");
                };
                revoker
                    .inner
                    .lock()
                    .unwrap()
                    .config
                    .devices
                    .retain(|device| device.id != "wc");
                request.reply(answer);
            });
            let told = host.handle_web("web-control", call).await;
            answering.await.unwrap();
            assert_eq!(
                told.err().map(|failure| failure.code.unwrap_or_default()),
                expected.map(str::to_owned)
            );
        }
        let outcomes: Vec<_> = audit::read_recent(&log, 100)
            .into_iter()
            .filter(|line| line["method"] == "mono.delete")
            .map(|line| line["outcome"].clone())
            .collect();
        assert_eq!(outcomes, ["denied:revoked", "ok"], "newest first");
        drop(_turn);
        let _ = std::fs::remove_dir_all(&log);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_phone_mono_reset_needs_no_ticket() {
        let (host, events, phone) = paired();
        let answering = tokio::spawn(async move {
            let Ok(Event::Request(request)) = events.recv().await else {
                panic!("expected a request");
            };
            assert_eq!(request.method, "mono.reset");
            request.reply(Ok(Value::Null));
        });
        host.handle(&phone, reset_call(json!({"monoId": "m1"})))
            .await
            .unwrap();
        answering.await.unwrap();
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    /// Pairs a host with two web devices that may control, and answers every request the app would get.
    fn read_budget_host() -> MobileHost {
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        for (id, fingerprint) in [("wa", "web-a"), ("wb", "web-b")] {
            let mut row = web_row(id, fingerprint);
            row.permission = Permission::Control;
            host.add_device_for_test(row);
        }
        tokio::spawn(async move {
            while let Ok(Event::Request(request)) = events.recv().await {
                request.reply(Ok(Value::Null));
            }
        });
        host
    }

    fn web_call(method: &str) -> Value {
        json!({"version":VERSION,"id":"x","method":method,"params":{}})
    }

    #[tokio::test]
    async fn a_full_read_budget_still_admits_a_write() {
        let host = read_budget_host();
        let held: Vec<ReadSlot> = (0..MAX_PENDING_READS)
            .map(|i| ReadSlot::take(&host.reads, &host.device_reads, &format!("d{i}")).unwrap())
            .collect();
        host.pending.store(MAX_PENDING_READS, Ordering::SeqCst);
        let failure = host
            .handle_web("web-a", web_call("models.list"))
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("busy"));
        for method in [
            "conversation.send",
            "session.answerQuestion",
            "session.cancel",
            "session.resumeUsage",
            "session.rename",
        ] {
            assert!(
                host.handle_web("web-a", web_call(method)).await.is_ok(),
                "{method}"
            );
        }
        assert_eq!(host.pending.load(Ordering::SeqCst), MAX_PENDING_READS);
        drop(held);
        assert_eq!(host.reads.load(Ordering::SeqCst), 0);
        assert!(host.device_reads.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn one_device_cannot_fill_the_read_budget() {
        let host = read_budget_host();
        let held: Vec<ReadSlot> = (0..MAX_READS_PER_DEVICE)
            .map(|_| ReadSlot::take(&host.reads, &host.device_reads, "wa").unwrap())
            .collect();
        let failure = host
            .handle_web("web-a", web_call("mono.emoji"))
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("busy"));
        assert!(host
            .handle_web("web-b", web_call("mono.emoji"))
            .await
            .is_ok());
        assert!(host
            .handle_web("web-a", web_call("conversation.send"))
            .await
            .is_ok());
        drop(held);
        assert!(host
            .handle_web("web-a", web_call("mono.emoji"))
            .await
            .is_ok());
        assert_eq!(host.reads.load(Ordering::SeqCst), 0);
        assert_eq!(host.pending.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn the_total_cap_refuses_a_write_too() {
        let host = read_budget_host();
        host.pending.store(MAX_PENDING, Ordering::SeqCst);
        let failure = host
            .handle_web("web-a", web_call("conversation.send"))
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("busy"));
        assert_eq!(host.pending.load(Ordering::SeqCst), MAX_PENDING);
        assert_eq!(host.reads.load(Ordering::SeqCst), 0);
    }

    /// The write set follows the permission table: every app method that is not a read is a user action.
    #[test]
    fn every_non_read_app_method_is_a_write() {
        for method in APP_METHODS {
            let entry = policy::entry(method).expect("every app method has a class");
            let table_write = !matches!(
                entry.class,
                policy::Class::Read | policy::Class::UnsupportedWeb | policy::Class::Param
            );
            assert_eq!(
                is_write(method, &json!({})),
                table_write || matches!(*method, "session.start" | "project.gitAction"),
                "{method}"
            );
        }
        for method in [
            "folder.create",
            "folder.rename",
            "folder.move",
            "folder.delete",
            "chief.proposal.edit",
            "chief.update",
            "cloud.moveToCloud",
            "cloud.moveToLocal",
            "cloud.cancelMove",
            "desktop.update",
            "cloudSettings.update",
            "cloudSettings.removePlan",
            "cloudSettings.removeAccount",
            "mono.browserSettings",
            "mono.answerBrowserApproval",
        ] {
            assert!(is_write(method, &json!({})), "{method}");
        }
        // Reads, `visual.dispatch` included: it runs in the device's own sandbox and changes nothing on the desktop.
        for method in [
            "visual.dispatch",
            "conversation.read",
            "mono.emoji",
            "mono.browserApprovals",
            "accounts.usage",
        ] {
            assert!(!is_write(method, &json!({})), "{method}");
        }
        // A usage poll is a read; the user's Refresh is not.
        assert!(is_write("accounts.usage", &json!({"refresh": true})));
        assert!(!is_write("accounts.usage", &json!({"refresh": false})));
    }

    #[tokio::test]
    async fn a_full_read_budget_still_admits_the_other_user_actions() {
        let host = read_budget_host();
        let held: Vec<ReadSlot> = (0..MAX_PENDING_READS)
            .map(|i| ReadSlot::take(&host.reads, &host.device_reads, &format!("d{i}")).unwrap())
            .collect();
        for method in [
            "folder.create",
            "folder.rename",
            "folder.move",
            "folder.delete",
            "chief.proposal.edit",
            "chief.update",
        ] {
            assert!(
                host.handle_web("web-a", web_call(method)).await.is_ok(),
                "{method}"
            );
        }
        drop(held);
    }

    /// A tab that closes, or a link that drops, aborts the task awaiting the app. The slot it held must come back.
    #[tokio::test]
    async fn an_aborted_call_frees_its_pending_slot() {
        let (host, events, _phone) = paired();
        host.set_flags_for_test(true, true);
        let mut row = web_row("wa", "web-a");
        row.permission = Permission::Control;
        host.add_device_for_test(row);
        for method in ["conversation.send", "models.list"] {
            for _ in 0..MAX_PENDING * 2 {
                let mut call = Box::pin(host.handle_web("web-a", web_call(method)));
                let waiting = std::future::poll_fn(|cx| {
                    std::task::Poll::Ready(
                        std::future::Future::poll(call.as_mut(), cx).is_pending(),
                    )
                })
                .await;
                assert!(waiting, "{method} should be waiting for the app");
                assert_eq!(host.pending.load(Ordering::SeqCst), 1);
                // The request reached the app, which never answers; keep it so the reply channel stays open.
                let Ok(Event::Request(request)) = events.recv().await else {
                    panic!("expected a request");
                };
                assert_eq!(request.method, method);
                drop(call);
                assert_eq!(host.pending.load(Ordering::SeqCst), 0, "{method}");
                assert_eq!(host.reads.load(Ordering::SeqCst), 0, "{method}");
                drop(request);
            }
        }
        // The desktop still answers: nothing leaked.
        let answering = tokio::spawn(async move {
            while let Ok(Event::Request(request)) = events.recv().await {
                request.reply(Ok(Value::Null));
            }
        });
        assert!(host
            .handle_web("web-a", web_call("models.list"))
            .await
            .is_ok());
        answering.abort();
    }

    /// Every refusal the host words reaches a web device with its stable code,
    /// and the same refusal on QUIC is the text alone (no `code` on the wire).
    #[tokio::test]
    async fn web_refusals_carry_real_codes_and_quic_keeps_plain_text() {
        let (host, _events, phone) = paired();
        host.set_flags_for_test(true, true);
        let mut control = web_row("wc", "web-control");
        control.permission = Permission::Control;
        host.add_device_for_test(web_row("wr", "web-read"));
        host.add_device_for_test(control);
        let mut narrowed = web_row("wn", "web-narrowed");
        narrowed.permission = Permission::Control;
        narrowed.projects = Some(vec!["a".into()]);
        host.add_device_for_test(narrowed);
        let call = |method: &str, params: Value| json!({"version":VERSION,"id":"x","method":method,"params":params});
        let cases = [
            ("web-read", "session.cancel", json!({}), "read_only"),
            (
                "web-control",
                "mono.reset",
                json!({"monoId": "m1"}),
                "fresh_required",
            ),
            (
                "web-control",
                "session.answerApproval",
                json!({}),
                "disabled",
            ),
            ("web-control", "device.push", json!({}), "unsupported"),
            ("web-control", "no.such.method", json!({}), "unsupported"),
            (
                "web-narrowed",
                "conversation.read",
                json!({"projectId":"b"}),
                "not_selected",
            ),
            ("unknown-web-device", "workspace.list", json!({}), "revoked"),
            (
                "unknown-web-device",
                "conversation.attachment",
                json!({}),
                "revoked",
            ),
        ];
        for (peer, method, params, code) in cases {
            let failure = host
                .handle_web(peer, call(method, params))
                .await
                .unwrap_err();
            assert_eq!(failure.code.as_deref(), Some(code), "{method} for {peer}");
            // A code always has its own text; QUIC never sees the code.
            if let Some(known) = policy::code_of_failure(&failure) {
                if code != "revoked" {
                    assert_eq!(failure.error, known.message(), "{method}");
                }
            }
        }

        // The phone's refusal of the same kind is the plain text alone.
        let mut reader = phone_row();
        reader.id = "pr".into();
        reader.fingerprint = "phone-reader".into();
        reader.permission = Permission::Read;
        host.add_device_for_test(reader);
        host.gate.allow("phone-reader".into(), None);
        let text = host
            .handle("phone-reader", call("session.cancel", json!({})))
            .await
            .unwrap_err();
        assert_eq!(text, policy::Code::ReadOnly.message());
        let text = host
            .handle(&phone, call("no.such.method", json!({})))
            .await
            .unwrap_err();
        assert_eq!(text, "Unsupported mobile operation");
        let text = host
            .handle("gone", call("workspace.list", json!({})))
            .await
            .unwrap_err();
        assert_eq!(text, "Device revoked or not paired");

        // Too many requests waiting: busy on web, the same text on QUIC.
        host.pending.store(MAX_PENDING, Ordering::SeqCst);
        let request = call("models.list", json!({}));
        let failure = host
            .handle_web("web-control", request.clone())
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("busy"));
        assert_eq!(failure.error, "Desktop is busy; try again");
        assert_eq!(
            host.handle(&phone, request).await.unwrap_err(),
            "Desktop is busy; try again"
        );
        host.pending.store(0, Ordering::SeqCst);

        // `file.prepare` has its own allowance: a device with all of it in flight gets busy for one more, while the
        // shared slots stay free and every other method of every device still answers.
        let held: Vec<PrepareSlot> = (0..MAX_PREPARES_PER_DEVICE)
            .map(|_| PrepareSlot::take("wc").unwrap())
            .collect();
        assert!(PrepareSlot::take("wc").is_none());
        let failure = host
            .handle_web(
                "web-control",
                call("file.prepare", json!({"path": "/tmp/a.txt"})),
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("busy"));
        assert_eq!(host.pending.load(Ordering::SeqCst), 0);
        assert!(host
            .handle_web("web-control", call("sessions.list", json!({})))
            .await
            .is_ok());
        // Together the desktop admits a few more, then no device gets one; a released slot frees its place.
        let others: Vec<PrepareSlot> = (0..MAX_PREPARES_TOTAL - MAX_PREPARES_PER_DEVICE)
            .map(|i| PrepareSlot::take(&format!("other-{i}")).unwrap())
            .collect();
        assert!(PrepareSlot::take("one-more").is_none());
        drop(others);
        drop(held);
        assert!(PrepareSlot::take("wc").is_some());

        // The per-device watch cap: busy on web, plain text on QUIC. The
        // receivers stay alive, or the host drops the watches as closed.
        let mut held = Vec::new();
        {
            let mut inner = host.inner.lock().unwrap();
            for (peer, via, tag) in [
                ("web-control", DeviceKind::Web, "w"),
                (phone.as_str(), DeviceKind::Phone, "p"),
            ] {
                for number in 0..MAX_WATCHES_PER_DEVICE {
                    let (sink, receiver) = tokio::sync::mpsc::channel::<Value>(1);
                    held.push(receiver);
                    inner.watches.insert(
                        format!("{tag}{number}"),
                        Watcher {
                            peer: peer.into(),
                            via,
                            sink,
                        },
                    );
                }
            }
        }
        let (request, sink) = watch_request();
        let failure = host
            .watch_web("web-control", request.clone(), sink)
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("busy"));
        let (_, sink) = watch_request();
        assert_eq!(
            host.watch(&phone, request.clone(), sink).await.unwrap_err(),
            "Desktop is busy; try again"
        );
        // A watch on a method the host does not serve, and a denied watch.
        let (_, sink) = watch_request();
        let failure = host
            .watch_web(
                "web-control",
                json!({"version":VERSION,"method":"workspace.list","params":{}}),
                sink,
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("unsupported"));
        let (_, sink) = watch_request();
        let failure = host
            .watch_web(
                "web-narrowed",
                json!({"version":VERSION,"method":"conversation.watch","params":{"conversationId":"mono:zz","projectId":"b"}}),
                sink,
            )
            .await
            .unwrap_err();
        assert_eq!(failure.code.as_deref(), Some("not_selected"));
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn workspace_list_gives_a_web_device_no_addresses_and_a_phone_its_addresses() {
        let (host, _events, phone) = paired();
        host.set_flags_for_test(true, true);
        host.add_device_for_test(web_row("w", "web-fingerprint"));
        let list = json!({"version":VERSION,"id":"c","method":"workspace.list","params":{}});
        let web = host
            .handle_web("web-fingerprint", list.clone())
            .await
            .unwrap();
        assert!(web.get("addresses").is_none(), "{web}");
        assert!(web["projects"].is_array());
        let phone = host.handle(&phone, list).await.unwrap();
        assert!(phone["addresses"].is_array());
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn turning_one_transport_off_ends_only_its_own_watches() {
        let (host, _events, phone) = paired();
        host.set_flags_for_test(true, true);
        host.add_device_for_test(web_row("w", "web-fingerprint"));
        let open = |host: &MobileHost| {
            let mut inner = host.inner.lock().unwrap();
            inner.watches.clear();
            watch_via(&mut inner, "phone", &phone, DeviceKind::Phone);
            watch_via(&mut inner, "web", "web-fingerprint", DeviceKind::Web);
        };
        let keys = |host: &MobileHost| {
            let mut keys: Vec<String> =
                host.inner.lock().unwrap().watches.keys().cloned().collect();
            keys.sort();
            keys
        };
        open(&host);
        host.configure(false, false, "").unwrap();
        assert_eq!(keys(&host), ["web"]);
        open(&host);
        host.set_web_enabled(false).unwrap();
        assert_eq!(keys(&host), ["phone"]);
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    #[test]
    fn only_phone_rows_reach_the_quic_gate_when_the_host_opens() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("mobile-access.json"),
            r#"{"enabled":false,"devices":[{"id":"p","name":"Phone","fingerprint":"phone-fingerprint"},{"id":"w","name":"Laptop","fingerprint":"web-fingerprint","kind":"web","serverDeviceId":"srv-1"}]}"#,
        )
        .unwrap();
        let host = host_in(dir.path());
        assert!(host.gate.admits("phone-fingerprint"));
        assert!(!host.gate.admits("web-fingerprint"));
    }

    #[tokio::test]
    async fn revoking_and_leaving_remove_only_the_row_of_their_own_kind() {
        let (host, _events, phone) = paired();
        host.set_flags_for_test(true, true);
        let phone_id = host.inner.lock().unwrap().config.devices[0].id.clone();
        // A web row with the same id as the phone's.
        host.add_device_for_test(web_row(&phone_id, "web-fingerprint"));
        let leave = json!({"version":VERSION,"id":"l","method":"device.leave","params":{}});
        host.handle_web("web-fingerprint", leave).await.unwrap();
        {
            let inner = host.inner.lock().unwrap();
            let kinds: Vec<_> = inner.config.devices.iter().map(|d| d.kind).collect();
            assert_eq!(kinds, [DeviceKind::Phone]);
        }
        assert!(host.gate.admits(&phone), "the phone stays admitted");
        // And the other way: revoking by the shared id removes one row, and
        // never touches the QUIC gate for a web row.
        host.add_device_for_test(web_row(&phone_id, "web-fingerprint"));
        host.revoke(&phone_id).unwrap();
        {
            let inner = host.inner.lock().unwrap();
            let kinds: Vec<_> = inner.config.devices.iter().map(|d| d.kind).collect();
            assert_eq!(kinds, [DeviceKind::Web]);
        }
        assert!(!host.gate.admits(&phone));
        std::fs::remove_dir_all(host.path.parent().unwrap()).unwrap();
    }

    // ---- Desktop peers ----

    const PEER_UUID: &str = "22222222-2222-2222-2222-222222222222";
    const WEB_UUID: &str = "11111111-1111-1111-1111-111111111111";

    fn peer_row(fingerprint: &str) -> Device {
        Device {
            id: "peer-row".into(),
            name: "Studio".into(),
            fingerprint: fingerprint.into(),
            kind: DeviceKind::Peer,
            permission: Permission::Control,
            projects: Some(vec!["p1".into()]),
            monos: Some(vec!["m1".into()]),
            server_device_id: Some(PEER_UUID.into()),
            accept_commands: true,
            read_sessions: false,
            accept_starts: false,
            accept_mono_create: false,
            created_monos: Vec::new(),
            accept_direct: false,
            ..phone_row()
        }
    }

    #[test]
    fn peer_settings_and_the_deny_list_persist_in_the_access_file_and_default_to_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mobile-access.json");
        let host = host_in(dir.path());
        assert_eq!(host.peer_flags(), PeerFlags::default());
        assert!(host.peer_denylist().is_empty());
        host.set_desktop_peers(true).unwrap();
        host.set_accept_peer_commands(true).unwrap();
        host.deny_peer("ab12", 100).unwrap();
        host.deny_peer("cd34", 200).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("peerDenylist") && text.contains(r#""fingerprint":"ab12""#));
        assert!(text.contains(r#""revokedAt":100"#));
        // A restart reads the same.
        let again = host_in(dir.path());
        assert_eq!(
            again.peer_flags(),
            PeerFlags {
                enabled: true,
                accept_peer_commands: true,
                accept_peer_starts: false,
                accept_peer_direct: false
            }
        );
        assert!(again.peer_denylist().contains("ab12") && again.peer_denylist().contains("cd34"));
        // Other settings that rewrite the config keep them.
        again.configure(false, true, "").unwrap();
        assert!(again.peer_denylist().contains("ab12"));
        assert!(again.peer_flags().enabled);
        // "Allow again" removes one, and only that one.
        assert_eq!(again.allow_peer_again("ab12"), Ok(true));
        assert_eq!(again.allow_peer_again("ab12"), Ok(false));
        assert!(!again.peer_denylist().contains("ab12") && again.peer_denylist().contains("cd34"));
        // Everything off again leaves no trace in the file.
        again.set_desktop_peers(false).unwrap();
        again.set_accept_peer_commands(false).unwrap();
        assert_eq!(again.allow_peer_again("cd34"), Ok(true));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            !text.contains("peerDenylist") && !text.contains("peers"),
            "{text}"
        );
    }

    #[test]
    fn a_peer_row_without_selections_gets_a_context_that_sees_nothing() {
        let mut row = peer_row("ab12");
        let context = device_context(&row);
        assert_eq!(context.kind, DeviceKind::Peer);
        assert_eq!(context.projects, Some(vec!["p1".to_owned()]));
        row.projects = None;
        let context = device_context(&row);
        assert_eq!(context.projects, Some(vec![]));
        assert_eq!(context.monos, Some(vec![]));
        assert_eq!(context.permission, Permission::Read);
        assert!(!policy::chief_visible(&context));
    }

    #[test]
    fn the_directory_serves_a_peer_row_only_with_the_feature_on_and_off_the_deny_list() {
        use super::super::web_link::session::Lookup;
        let dir = tempfile::tempdir().unwrap();
        let host = host_in(dir.path());
        host.add_device_for_test(peer_row("ab12"));
        let confirmed = |host: &MobileHost| {
            matches!(
                host.web_lookup_for("ab12", PEER_UUID),
                Lookup::Confirmed { .. }
            )
        };
        assert!(!confirmed(&host), "the feature is off by default");
        host.set_desktop_peers(true).unwrap();
        assert!(confirmed(&host));
        // Under a browser's id the peer row does not match.
        assert_eq!(host.web_lookup_for("ab12", WEB_UUID), Lookup::Unknown);
        host.deny_peer("ab12", 1).unwrap();
        assert_eq!(host.web_lookup_for("ab12", PEER_UUID), Lookup::Unknown);
        assert_eq!(host.allow_peer_again("ab12"), Ok(true));
        assert!(confirmed(&host));
    }

    #[test]
    fn a_pending_peer_and_a_pending_browser_are_looked_up_in_their_own_tables() {
        use super::super::web_link::session::Lookup;
        let dir = tempfile::tempdir().unwrap();
        let host = host_in(dir.path());
        host.web.pending().insert("web-fp", "Laptop", WEB_UUID);
        host.web
            .pending_peers()
            .insert("peer-fp", "Studio", PEER_UUID);
        assert_eq!(
            host.web_lookup_for("web-fp", WEB_UUID),
            Lookup::Pending {
                kind: DeviceKind::Web,
                relay_id: WEB_UUID.into()
            }
        );
        // A browser's id never opens a peer's pending row, nor the other way round.
        assert_eq!(host.web_lookup_for("web-fp", PEER_UUID), Lookup::Unknown);
        assert_eq!(host.web_lookup_for("peer-fp", WEB_UUID), Lookup::Unknown);
        // The peer waits only while the feature is on.
        assert_eq!(host.web_lookup_for("peer-fp", PEER_UUID), Lookup::Unknown);
        host.set_desktop_peers(true).unwrap();
        assert_eq!(
            host.web_lookup_for("peer-fp", PEER_UUID),
            Lookup::Pending {
                kind: DeviceKind::Peer,
                relay_id: PEER_UUID.into()
            }
        );
        host.deny_peer("peer-fp", 1).unwrap();
        assert_eq!(host.web_lookup_for("peer-fp", PEER_UUID), Lookup::Unknown);
    }

    #[test]
    fn a_peer_token_is_sealed_per_pair_and_never_reaches_the_settings_file() {
        let (dir, host) = host_with_store();
        host.save_web_identity(&web_identity()).unwrap();
        assert!(host.load_peer_token("peer-a").unwrap().is_none());
        host.save_peer_token("peer-a", "peer-token-not-real-a")
            .unwrap();
        host.save_peer_token("peer-b", "peer-token-not-real-b")
            .unwrap();
        assert_eq!(
            host.load_peer_token("peer-a").unwrap().unwrap().as_str(),
            "peer-token-not-real-a"
        );
        assert_eq!(
            host.load_peer_token("peer-b").unwrap().unwrap().as_str(),
            "peer-token-not-real-b"
        );
        // Replacing one pair's token leaves the other and the web identity alone.
        host.save_peer_token("peer-a", "peer-token-not-real-a2")
            .unwrap();
        assert_eq!(
            host.load_peer_token("peer-a").unwrap().unwrap().as_str(),
            "peer-token-not-real-a2"
        );
        assert_eq!(host.load_web_identity(), Ok(Some(web_identity())));
        let mut config = host.inner.lock().unwrap().config.clone();
        config.enabled = true;
        host.save(&config).unwrap();
        let text = std::fs::read_to_string(dir.path().join("mobile-access.json")).unwrap();
        assert!(!text.contains("peer-token-not-real"));
        host.wipe_peer_token("peer-a").unwrap();
        assert!(host.load_peer_token("peer-a").unwrap().is_none());
        assert!(host.load_peer_token("peer-b").unwrap().is_some());
        host.wipe_peer_token("peer-a").unwrap();
        // The token row cannot be read as a web identity, nor the web identity as a token.
        assert_eq!(host.load_web_identity(), Ok(Some(web_identity())));
    }

    #[test]
    fn the_primary_identity_comes_from_the_sealed_web_identity() {
        let (_dir, host) = host_with_store();
        assert!(host.primary_identity().unwrap().is_none());
        let mut identity = web_identity();
        identity.relay_url = "https://relay.example.test".into();
        host.save_web_identity(&identity).unwrap();
        let primary = host.primary_identity().unwrap().unwrap();
        assert_eq!(primary.desktop_id, "desktop-9");
        assert_eq!(primary.base, "https://relay.example.test");
        assert_eq!(primary.static_public, [4; 32]);
        assert_eq!(*primary.static_private, [3; 32]);
        let shown = format!("{primary:?}");
        assert!(!shown.contains("test-token-not-real"));
    }
    // ---- Desktop peers, the executor side ----

    fn waiting_peer(host: &MobileHost, fingerprint: &str) {
        host.web
            .pending_peers()
            .insert(fingerprint, "Studio", PEER_UUID);
    }

    fn server_peer(
        peer_id: &str,
        state: &str,
        key: [u8; 32],
        executor: &str,
    ) -> desktop_api::ServerPeer {
        desktop_api::ServerPeer {
            peer_id: peer_id.into(),
            primary_desktop_id: "desktop-primary".into(),
            executor_desktop_id: executor.into(),
            state: state.into(),
            requested: None,
            permission: None,
            public_key: URL_SAFE_NO_PAD.encode(key),
            fingerprint: super::super::web_link::noise::fingerprint(&key),
            name: "Studio".into(),
            executor_public_key: None,
            executor_name: String::new(),
            claimable: false,
        }
    }

    #[test]
    fn a_peer_is_confirmed_only_with_the_feature_on_a_selection_and_a_waiting_row() {
        let dir = tempfile::tempdir().unwrap();
        let host = host_in(dir.path());
        let confirm = |host: &MobileHost, projects: &[&str], monos: &[&str], accept: bool| {
            host.peer_confirm(
                "peer-fp",
                Permission::Read,
                projects.iter().map(|p| p.to_string()).collect(),
                monos.iter().map(|m| m.to_string()).collect(),
                accept,
            )
        };
        assert!(
            confirm(&host, &["p1"], &["m1"], false).is_err(),
            "not waiting"
        );
        waiting_peer(&host, "peer-fp");
        assert!(confirm(&host, &["p1"], &["m1"], false)
            .unwrap_err()
            .contains("off"));
        host.set_desktop_peers(true).unwrap();
        // The selection is required: both lists need something.
        assert!(confirm(&host, &[], &["m1"], false).is_err());
        assert!(confirm(&host, &["p1"], &[], false).is_err());
        assert!(host.peer_status().rows.is_empty());
        // Read-only keeps "accept commands" off whatever was asked.
        let row = confirm(&host, &["p1"], &["m1"], true).unwrap();
        assert_eq!(row.kind, DeviceKind::Peer);
        assert!(!row.accept_commands);
        assert_eq!(row.projects, Some(vec!["p1".to_owned()]));
        assert_eq!(row.monos, Some(vec!["m1".to_owned()]));
        assert_eq!(row.server_device_id.as_deref(), Some(PEER_UUID));
        let status = host.peer_status();
        assert_eq!(status.rows, vec![row.clone()]);
        assert!(status.pending.is_empty(), "the waiting row was used");
        assert!(host.peer_row(PEER_UUID).is_some());
        // Saved, and a second confirm of the same desktop is refused.
        waiting_peer(&host, "peer-fp");
        assert!(confirm(&host, &["p1"], &["m1"], false)
            .unwrap_err()
            .contains("already"));
        // Change: control with the switch on counts, an empty selection does not.
        let changed = host
            .peer_set_access(
                &row.id,
                Permission::Control,
                vec!["p2".into()],
                vec!["m2".into()],
                true,
                false,
            )
            .unwrap();
        assert!(changed.accept_commands && changed.permission == Permission::Control);
        assert!(!changed.read_sessions, "session reads are off by default");
        // The owner's "Allow session reads" is set here only, for read and control alike.
        let reads = host
            .peer_set_access(
                &row.id,
                Permission::Read,
                vec!["p2".into()],
                vec!["m2".into()],
                true,
                true,
            )
            .unwrap();
        assert!(reads.read_sessions && !reads.accept_commands);
        assert!(host.peer_status().rows[0].read_sessions);
        let back = host
            .peer_set_access(
                &row.id,
                Permission::Control,
                vec!["p2".into()],
                vec!["m2".into()],
                true,
                false,
            )
            .unwrap();
        assert!(!back.read_sessions && back.accept_commands);
        assert!(host
            .peer_set_access(
                &row.id,
                Permission::Control,
                vec![],
                vec!["m2".into()],
                true,
                false
            )
            .is_err());
        assert!(host
            .peer_set_access(
                "nobody",
                Permission::Read,
                vec!["p".into()],
                vec!["m".into()],
                false,
                false
            )
            .is_err());
        let again = host_in(dir.path());
        assert!(again.peer_status().rows[0].accept_commands);
    }

    #[test]
    fn revoking_a_peer_removes_the_row_and_denies_its_fingerprint() {
        let dir = tempfile::tempdir().unwrap();
        let host = host_in(dir.path());
        host.set_desktop_peers(true).unwrap();
        host.add_device_for_test(peer_row("ab12"));
        let row = host.peer_status().rows[0].clone();
        assert!(host.peer_revoke("nobody").is_err());
        let removed = host.peer_revoke(&row.id).unwrap();
        assert_eq!(removed.fingerprint, "ab12");
        let status = host.peer_status();
        assert!(status.rows.is_empty());
        assert_eq!(status.denied.len(), 1);
        assert_eq!(status.denied[0].fingerprint, "ab12");
        // The directory no longer serves it, and only "Allow again" brings it back.
        assert_eq!(
            host.web_lookup_for("ab12", PEER_UUID),
            super::super::web_link::session::Lookup::Unknown
        );
        assert_eq!(host.allow_peer_again("ab12"), Ok(true));
        // A denied waiting desktop is never listed again.
        waiting_peer(&host, "cd34");
        host.peer_deny_pending("cd34").unwrap();
        assert!(host.peer_status().pending.is_empty());
        assert!(host.peer_denylist().contains("cd34"));
        assert!(host.peer_deny_pending("cd34").is_err());
    }

    #[test]
    fn the_server_peers_become_pending_rows_with_a_fingerprint_computed_here() {
        let (_dir, host) = host_with_store();
        host.save_web_identity(&web_identity()).unwrap();
        host.web_refresh_identity().unwrap();
        host.set_desktop_peers(true).unwrap();
        let generation = host.web_link().generation();
        let mine = |id: &str, state: &str, key: u8| server_peer(id, state, [key; 32], "desktop-9");
        // Another executor's row is not ours; a row whose claimed fingerprint is wrong is not
        // trusted; a pending row of this executor waits for the owner.
        let mut lying = mine("peer-lie", "pending", 7);
        lying.fingerprint = "00".repeat(32);
        let rows = [
            mine("peer-a", "pending", 5),
            lying,
            server_peer("peer-other", "pending", [6; 32], "desktop-elsewhere"),
        ];
        let reports = host.apply_server_peers(&rows, &[], generation);
        assert!(reports.is_empty());
        let status = host.peer_status();
        assert_eq!(status.pending.len(), 1);
        assert_eq!(status.pending[0].server_device_id, "peer-a");
        assert_eq!(
            status.pending[0].fingerprint,
            super::super::web_link::noise::fingerprint(&[5; 32])
        );
        // A stale generation (unpaired meanwhile) applies nothing.
        assert!(host.apply_server_peers(&[], &[], generation + 1).is_empty());
        assert_eq!(host.peer_status().pending.len(), 1);
        // A user-denied fingerprint is never listed and the server hears `revoked` again.
        host.deny_peer(&super::super::web_link::noise::fingerprint(&[5; 32]), 1)
            .unwrap();
        let reports = host.apply_server_peers(&[mine("peer-a", "pending", 5)], &[], generation);
        assert_eq!(reports, vec![("peer-a".to_owned(), "revoked", None)]);
        assert!(host.peer_status().pending.is_empty());
    }

    #[test]
    fn a_server_revoke_or_a_deleted_row_removes_the_confirmed_peer_and_a_new_key_waits() {
        let (_dir, host) = host_with_store();
        host.save_web_identity(&web_identity()).unwrap();
        host.web_refresh_identity().unwrap();
        host.set_desktop_peers(true).unwrap();
        let generation = host.web_link().generation();
        let key = [5u8; 32];
        let fingerprint = super::super::web_link::noise::fingerprint(&key);
        let confirmed = |host: &MobileHost, peer_id: &str| {
            let mut row = peer_row(&fingerprint);
            row.id = format!("row-{peer_id}");
            row.server_device_id = Some(peer_id.into());
            host.add_device_for_test(row);
        };
        // Revoked on the server: the row goes, without a deny entry (a new pairing may follow).
        confirmed(&host, "peer-a");
        let revoked = server_peer("peer-a", "revoked", key, "desktop-9");
        host.apply_server_peers(&[revoked], &[], generation);
        assert!(host.peer_row("peer-a").is_none());
        assert!(host.peer_denylist().is_empty());
        // Not listed at all: deleted there, so it goes too; an unreadable entry keeps it.
        confirmed(&host, "peer-b");
        host.apply_server_peers(&[], &["peer-b".to_owned()], generation);
        assert!(host.peer_row("peer-b").is_some());
        host.apply_server_peers(&[], &[], generation);
        assert!(host.peer_row("peer-b").is_none());
        // The same peer id with another key: the old row goes and the new key waits.
        confirmed(&host, "peer-c");
        let reset = server_peer("peer-c", "pending", [9; 32], "desktop-9");
        host.apply_server_peers(&[reset], &[], generation);
        assert!(host.peer_row("peer-c").is_none());
        let status = host.peer_status();
        assert_eq!(status.pending.len(), 1);
        assert_eq!(
            status.pending[0].fingerprint,
            super::super::web_link::noise::fingerprint(&[9; 32])
        );
        // A confirmed server row this desktop has no row for is reported `pending` again.
        let orphan = server_peer("peer-d", "confirmed", [8; 32], "desktop-9");
        let reports = host.apply_server_peers(&[orphan], &[], generation);
        assert_eq!(reports, vec![("peer-d".to_owned(), "pending", None)]);
    }

    #[test]
    fn a_peer_call_reaches_the_app_only_when_the_host_still_admits_the_peer() {
        use policy::Code;
        let dir = tempfile::tempdir().unwrap();
        let (host, events) = MobileHost::open(dir.path().join("mobile-access.json")).unwrap();
        host.set_flags_for_test(false, true);
        host.add_device_for_test(peer_row("ab12"));
        let session = host.peer_status().rows.first().cloned().unwrap_or_else(|| {
            let mut row = peer_row("ab12");
            row.id = "peer-row".into();
            row
        });
        let call = |host: &MobileHost, method: &str, params: Value| {
            let envelope = json!({"version": VERSION, "method": method, "params": params});
            let host = host.clone();
            let session = session.clone();
            async move { host.peer_call(&session, envelope).await }
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            // The feature is off: refused before the app hears of it.
            assert_eq!(
                call(&host, "peer.roster", json!({}))
                    .await
                    .unwrap_err()
                    .code,
                Code::Disabled
            );
            host.set_desktop_peers(true).unwrap();
            // A method of the browser table is not a peer method.
            assert_eq!(
                call(&host, "workspace.list", json!({}))
                    .await
                    .unwrap_err()
                    .code,
                Code::Forbidden
            );
            // Outside the selection.
            assert_eq!(
                call(&host, "peer.status", json!({"monoId": "other"}))
                    .await
                    .unwrap_err()
                    .code,
                Code::NotSelected
            );
            // Admitted: the app gets the call with the current row and answers it.
            let answer = async {
                let Ok(Event::Peer(call)) = events.recv().await else {
                    panic!("a peer call");
                };
                assert_eq!(call.method, "peer.roster");
                assert_eq!(call.device.fingerprint, "ab12");
                assert!(call.flags.enabled);
                call.reply(Ok(json!({"monos": []})));
            };
            let (result, ()) = tokio::join!(call(&host, "peer.roster", json!({})), answer);
            assert_eq!(result.unwrap(), json!({"monos": []}));
            // Denied: the row is on the deny list, so the same session is revoked.
            host.deny_peer("ab12", 1).unwrap();
            assert_eq!(
                call(&host, "peer.roster", json!({}))
                    .await
                    .unwrap_err()
                    .code,
                Code::Revoked
            );
            // A request of another protocol version is not served.
            let stale = host.peer_call(
                &session,
                json!({"version": 0, "method": "peer.roster", "params": {}}),
            );
            assert_eq!(stale.await.unwrap_err().code, Code::Unsupported);
        });
    }

    /// The executor's side of "move the link to another primary": the web revokes the old link
    /// and creates a new pending one (new peer id, other key). Nothing carries over.
    #[test]
    fn a_link_moved_to_another_primary_drops_the_old_row_and_offers_a_bare_pending_one() {
        use super::super::web_link::{noise::fingerprint, session::Lookup};
        let (_dir, host) = host_with_store();
        host.save_web_identity(&web_identity()).unwrap();
        host.web_refresh_identity().unwrap();
        host.set_desktop_peers(true).unwrap();
        let generation = host.web_link().generation();
        let (key_a, key_b) = ([5u8; 32], [6u8; 32]);
        let (print_a, print_b) = (fingerprint(&key_a), fingerprint(&key_b));
        let mut old = peer_row(&print_a);
        old.server_device_id = Some("peer-a".into());
        host.add_device_for_test(old);
        // Moved from A to B: the old row is revoked, the new one is pending.
        let reports = host.apply_server_peers(
            &[
                server_peer("peer-a", "revoked", key_a, "desktop-9"),
                server_peer("peer-b", "pending", key_b, "desktop-9"),
            ],
            &[],
            generation,
        );
        assert!(reports.is_empty());
        let status = host.peer_status();
        assert!(status.rows.is_empty(), "the old link has no row left");
        assert!(host.peer_row("peer-a").is_none());
        assert_eq!(status.pending.len(), 1);
        assert_eq!(status.pending[0].fingerprint, print_b);
        assert_eq!(status.pending[0].server_device_id, "peer-b");
        // The old key is not served on the old peer id any more.
        assert!(
            !matches!(
                host.web_lookup_for(&print_a, "peer-a"),
                Lookup::Confirmed { .. }
            ),
            "the revoked row must not be confirmed"
        );
        // Nothing is inherited: Confirm needs a selection, whatever the old row held.
        assert!(host
            .peer_confirm(&print_b, Permission::Control, Vec::new(), Vec::new(), true)
            .is_err());
        assert!(host.peer_status().rows.is_empty());
        // Moved back to A: a server revoke alone is not an executor revoke, so A waits as a
        // fresh pending peer with its new peer id and needs its own confirmation.
        host.apply_server_peers(
            &[
                server_peer("peer-b", "revoked", key_b, "desktop-9"),
                server_peer("peer-a2", "pending", key_a, "desktop-9"),
            ],
            &[],
            generation,
        );
        let status = host.peer_status();
        assert!(status.rows.is_empty());
        assert_eq!(status.pending.len(), 1);
        assert_eq!(status.pending[0].fingerprint, print_a);
        assert_eq!(status.pending[0].server_device_id, "peer-a2");
    }

    /// A -> B -> A where A was revoked here by the executor: the deny list keeps A out until
    /// "Allow again", even though the server lists a new pending row for the same key.
    #[test]
    fn moving_the_link_back_to_a_desktop_revoked_here_stays_blocked_until_allow_again() {
        use super::super::web_link::{noise::fingerprint, session::Lookup};
        let (_dir, host) = host_with_store();
        host.save_web_identity(&web_identity()).unwrap();
        host.web_refresh_identity().unwrap();
        host.set_desktop_peers(true).unwrap();
        let generation = host.web_link().generation();
        let key_a = [5u8; 32];
        let print_a = fingerprint(&key_a);
        // The executor revoked A (its fingerprint is denied), then the link moved to B and back.
        host.deny_peer(&print_a, 1).unwrap();
        let back = server_peer("peer-a2", "pending", key_a, "desktop-9");
        let reports = host.apply_server_peers(std::slice::from_ref(&back), &[], generation);
        assert_eq!(reports, vec![("peer-a2".to_owned(), "revoked", None)]);
        assert!(host.peer_status().pending.is_empty());
        assert_eq!(host.web_lookup_for(&print_a, "peer-a2"), Lookup::Unknown);
        assert!(host
            .peer_confirm(
                &print_a,
                Permission::Read,
                vec!["p".into()],
                vec!["m".into()],
                false
            )
            .is_err());
        // Only the explicit action brings it back, and then it waits for confirmation.
        assert_eq!(host.allow_peer_again(&print_a), Ok(true));
        let reports = host.apply_server_peers(&[back], &[], generation);
        assert!(reports.is_empty());
        assert_eq!(host.peer_status().pending.len(), 1);
        assert_eq!(host.peer_status().pending[0].fingerprint, print_a);
    }

    #[test]
    fn no_peer_method_changes_a_row_a_flag_or_a_selection() {
        // A peer may ask for anything, naming ids and options the way a hostile primary would;
        // whatever the app answers, the host's rows, flags and file are byte-for-byte the same.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("mobile-access.json");
        let (host, events) = MobileHost::open(file.clone()).unwrap();
        host.set_flags_for_test(false, true);
        let mut row = peer_row("ab12");
        row.read_sessions = true;
        row.accept_starts = true;
        row.accept_mono_create = true;
        row.accept_direct = true;
        host.add_device_for_test(row);
        host.set_desktop_peers(true).unwrap();
        host.set_accept_peer_commands(true).unwrap();
        host.set_accept_peer_starts(true).unwrap();
        host.set_accept_peer_direct(true).unwrap();
        let session = host.peer_status().rows[0].clone();
        let before = (
            host.peer_status().rows,
            host.peer_flags(),
            host.peer_denylist(),
            std::fs::read(&file).unwrap(),
        );
        let hostile = json!({
            "monoId": "m1",
            "project": "p1",
            "projectId": "p1",
            "instruction": "x",
            "proposalId": "p_hostile1",
            "mono": "m9",
            "monos": ["m9", "*new"],
            "projects": ["p9"],
            "permission": "control",
            "acceptStarts": true,
            "acceptMonoCreate": true,
            "acceptCommands": true,
            "acceptDirect": true,
            "acceptPeerDirect": true,
            "sessionId": 7,
            "createdMonos": ["m9"],
            "createMono": {"name": "x"},
            "createdAt": 1,
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            for entry in policy::PEER_METHODS {
                let envelope =
                    json!({"version": VERSION, "method": entry.name, "params": hostile.clone()});
                let call = host.peer_call(&session, envelope);
                let answer = async {
                    let Ok(Event::Peer(call)) = events.recv().await else {
                        panic!("a peer call for {}", entry.name);
                    };
                    assert_eq!(call.method, entry.name);
                    call.reply(Ok(json!({"state": "queuedAtMono", "monoId": "m9"})));
                };
                let (result, ()) = tokio::join!(call, answer);
                // `monoId` and `project` name ids inside the selection, so the call reaches the app.
                assert!(result.is_ok(), "{}", entry.name);
            }
        });
        let after = (
            host.peer_status().rows,
            host.peer_flags(),
            host.peer_denylist(),
            std::fs::read(&file).unwrap(),
        );
        assert_eq!(before, after);
    }

    #[test]
    fn the_start_flags_are_kept_only_with_control_and_creating_needs_starting() {
        let (_dir, host) = host_with_store();
        host.set_desktop_peers(true).unwrap();
        host.add_device_for_test(peer_row("ab12"));
        let id = host.peer_status().rows[0].id.clone();
        let (projects, monos) = (vec!["p1".to_owned()], vec!["m1".to_owned()]);
        let both = PeerStartGrant {
            accept_starts: true,
            accept_mono_create: true,
            accept_direct: false,
        };
        let set = |permission: Permission, commands: bool, starts: Option<PeerStartGrant>| {
            host.peer_set_access_with(
                &id,
                permission,
                projects.clone(),
                monos.clone(),
                commands,
                false,
                starts,
            )
            .unwrap()
        };
        // Control keeps both; creating without starting is dropped; a Read row keeps neither.
        let row = set(Permission::Control, false, Some(both));
        assert!(row.accept_starts && row.accept_mono_create);
        let row = set(
            Permission::Control,
            false,
            Some(PeerStartGrant {
                accept_starts: false,
                accept_mono_create: true,
                accept_direct: false,
            }),
        );
        assert!(!row.accept_starts && !row.accept_mono_create);
        set(Permission::Control, false, Some(both));
        // Downgrading with `None` (the old call) still clears them.
        let row = set(Permission::Read, true, None);
        assert!(!row.accept_starts && !row.accept_mono_create && !row.accept_commands);
        // The old call keeps what a Control row had.
        set(Permission::Control, false, Some(both));
        let row = host
            .peer_set_access(
                &id,
                Permission::Control,
                projects.clone(),
                monos.clone(),
                true,
                false,
            )
            .unwrap();
        assert!(row.accept_starts && row.accept_mono_create && row.accept_commands);
        // The default master switch is off and independent of the commands switch.
        assert!(!host.peer_flags().accept_peer_starts);
        host.set_accept_peer_starts(true).unwrap();
        assert!(host.peer_flags().accept_peer_starts && !host.peer_flags().accept_peer_commands);
    }

    #[test]
    fn the_direct_flag_is_kept_only_with_control_and_is_independent_of_starts() {
        let (_dir, host) = host_with_store();
        host.set_desktop_peers(true).unwrap();
        host.add_device_for_test(peer_row("ab12"));
        let id = host.peer_status().rows[0].id.clone();
        let (projects, monos) = (vec!["p1".to_owned()], vec!["m1".to_owned()]);
        let direct = PeerStartGrant {
            accept_starts: false,
            accept_mono_create: false,
            accept_direct: true,
        };
        let set = |permission: Permission, starts: Option<PeerStartGrant>| {
            host.peer_set_access_with(
                &id,
                permission,
                projects.clone(),
                monos.clone(),
                false,
                false,
                starts,
            )
            .unwrap()
        };
        // Direct without starts is kept (they are independent); the row starts off.
        assert!(!host.peer_status().rows[0].accept_direct);
        let row = set(Permission::Control, Some(direct));
        assert!(row.accept_direct && !row.accept_starts);
        // The old call (None) keeps what a Control row had; a downgrade clears it.
        let row = set(Permission::Control, None);
        assert!(row.accept_direct);
        let row = set(Permission::Read, None);
        assert!(!row.accept_direct);
        // It stays off after going back to Control without asking for it.
        assert!(!set(Permission::Control, None).accept_direct);
        // Turning it back on with Read is dropped.
        assert!(!set(Permission::Read, Some(direct)).accept_direct);
        // The master switch is off by default and independent of the other two.
        assert!(!host.peer_flags().accept_peer_direct);
        host.set_accept_peer_direct(true).unwrap();
        let flags = host.peer_flags();
        assert!(
            flags.accept_peer_direct && !flags.accept_peer_commands && !flags.accept_peer_starts
        );
    }

    #[test]
    fn the_host_adds_a_created_mono_to_the_selection_only_for_a_row_that_may_have_one() {
        let (_dir, host) = host_with_store();
        host.set_desktop_peers(true).unwrap();
        let mut row = peer_row("ab12");
        row.accept_starts = true;
        row.accept_mono_create = true;
        host.add_device_for_test(row);
        let alive = |ids: &[&str]| ids.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        // The executor's starts switch is off: refused, the selection is unchanged.
        assert!(host
            .peer_grant_created_mono(PEER_UUID, "n1", &alive(&["n1"]), 3)
            .is_err());
        assert_eq!(
            host.peer_status().rows[0].monos,
            Some(vec!["m1".to_owned()])
        );
        host.set_accept_peer_starts(true).unwrap();
        let row = host
            .peer_grant_created_mono(PEER_UUID, "n1", &alive(&["n1"]), 3)
            .unwrap();
        assert_eq!(row.monos, Some(vec!["m1".to_owned(), "n1".to_owned()]));
        assert_eq!(row.created_monos, vec!["n1".to_owned()]);
        assert_eq!(
            host.peer_status().rows[0].created_monos,
            vec!["n1".to_owned()]
        );
        // An unknown peer, or a revoked one, gets nothing.
        assert!(host
            .peer_grant_created_mono(
                "33333333-3333-3333-3333-333333333333",
                "n2",
                &alive(&["n2"]),
                3
            )
            .is_err());
        host.deny_peer("ab12", 1).unwrap();
        assert!(host
            .peer_grant_created_mono(PEER_UUID, "n2", &alive(&["n1", "n2"]), 3)
            .is_err());
    }
}
