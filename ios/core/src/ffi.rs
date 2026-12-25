//! What Swift sees (UniFFI proc macros). JSON crosses the boundary as strings: the Swift side decodes the
//! shapes it renders, and unknown fields survive like the PWA's loose schemas.

use crate::client::{self, Command, Config, Listener, Status};
use crate::session::RequestFailure;
use serde_json::Value;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .thread_name("zptah-link")
            .build()
            .expect("tokio runtime")
    })
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum LinkError {
    /// The desktop answered `{ok: false}`. `code` is the stable key (`read_only`, `busy`, `forbidden`, ...).
    #[error("{message}")]
    Desktop {
        message: String,
        code: Option<String>,
        retry_after: Option<u64>,
    },
    #[error("This device is not confirmed on the desktop yet")]
    NotReady,
    #[error("The connection to the desktop ended")]
    SessionEnded,
    #[error("The request is too large")]
    TooLarge,
    #[error("The desktop sent something this app cannot read")]
    InvalidFrame,
    #[error("This app does not send that request")]
    MethodNotAllowed,
    #[error("Invalid input: {detail}")]
    Invalid { detail: String },
}

impl From<RequestFailure> for LinkError {
    fn from(failure: RequestFailure) -> Self {
        match failure {
            RequestFailure::Desktop {
                message,
                code,
                retry_after,
            } => Self::Desktop {
                message,
                code,
                retry_after,
            },
            RequestFailure::NotReady => Self::NotReady,
            RequestFailure::SessionEnded => Self::SessionEnded,
            RequestFailure::TooLarge => Self::TooLarge,
            RequestFailure::InvalidFrame => Self::InvalidFrame,
            RequestFailure::MethodNotAllowed => Self::MethodNotAllowed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LinkStatus {
    Connecting,
    Pending,
    Confirmed { permission: String },
    Offline,
    Reconnecting { in_seconds: u32 },
    NeedsLogin,
    Stopped { reason: String, message: String },
}

impl From<Status> for LinkStatus {
    fn from(status: Status) -> Self {
        match status {
            Status::Connecting => Self::Connecting,
            Status::Pending => Self::Pending,
            Status::Confirmed { permission } => Self::Confirmed { permission },
            Status::Offline => Self::Offline,
            Status::Reconnecting { in_seconds } => Self::Reconnecting { in_seconds },
            Status::NeedsLogin => Self::NeedsLogin,
            Status::Stopped { reason, message } => Self::Stopped { reason, message },
        }
    }
}

/// Implemented in Swift. Called on a Rust thread: hop to the main actor before touching UI state.
#[uniffi::export(with_foreign)]
pub trait LinkListener: Send + Sync {
    fn on_status(&self, status: LinkStatus);
    fn on_state(&self, state_json: String);
    fn on_watch_frame(&self, rid: u32, frame_json: String);
    /// The watch ended (desktop error, silence, or the session ended). Open a new one to keep watching.
    fn on_watch_closed(&self, rid: u32, error: Option<String>);
    fn on_presence(&self, online: bool);
}

struct Bridge(Arc<dyn LinkListener>);

impl Listener for Bridge {
    fn on_status(&self, status: Status) {
        self.0.on_status(status.into());
    }
    fn on_state(&self, state: Value) {
        self.0.on_state(state.to_string());
    }
    fn on_watch_frame(&self, rid: u32, frame: Value) {
        self.0.on_watch_frame(rid, frame.to_string());
    }
    fn on_watch_closed(&self, rid: u32, error: Option<RequestFailure>) {
        self.0
            .on_watch_closed(rid, error.map(|e| LinkError::from(e).to_string()));
    }
    fn on_presence(&self, online: bool) {
        self.0.on_presence(online);
    }
}

#[derive(uniffi::Record)]
pub struct LinkConfig {
    pub base_url: String,
    pub desktop_id: String,
    pub device_id: String,
    /// Pinned desktop X25519 public key (32 bytes).
    pub desktop_public_key: Vec<u8>,
    /// The device X25519 private key from the Keychain (32 bytes). Zeroed in Rust after use.
    pub device_private_key: Vec<u8>,
    pub device_name: String,
    pub user_agent: String,
    pub session_cookie: String,
}

/// One live link to one desktop. Reconnects on its own until `close()` or a terminal status.
#[derive(uniffi::Object)]
pub struct LinkClient {
    commands: mpsc::UnboundedSender<Command>,
}

impl LinkClient {
    /// What `connect` does with a checked `Config`. Not exported to Swift.
    pub fn start(config: Config, listener: Arc<dyn LinkListener>) -> Arc<Self> {
        let (tx, rx) = mpsc::unbounded_channel();
        let bridge = Arc::new(Bridge(listener));
        let link = runtime().spawn(client::run(config, bridge.clone(), rx));
        // A panic ends the link's task without a word, and the app would show "Connecting" for good.
        runtime().spawn(async move {
            if link.await.is_err_and(|e| e.is_panic()) {
                client::Listener::on_status(
                    &*bridge,
                    client::Status::Stopped {
                        reason: "crashed".into(),
                        message: "The connection stopped working. Close the app and open it again."
                            .into(),
                    },
                );
            }
        });
        Arc::new(Self { commands: tx })
    }
}

#[uniffi::export]
impl LinkClient {
    #[uniffi::constructor]
    pub fn connect(
        config: LinkConfig,
        listener: Arc<dyn LinkListener>,
    ) -> Result<Arc<Self>, LinkError> {
        Self::connect_on(config, listener, APP_CHANNEL)
    }

    /// A link beside the app's: the share extension, and each notification button. It takes a channel of
    /// its own, as each browser tab of the web app does.
    #[uniffi::constructor]
    pub fn connect_beside(
        config: LinkConfig,
        listener: Arc<dyn LinkListener>,
    ) -> Result<Arc<Self>, LinkError> {
        Self::connect_on(config, listener, beside_channel(rand::random()))
    }
}

/// The channel of the app itself.
const APP_CHANNEL: u16 = 1;

/// Never the app's, and below 0x8000, which the relay keeps for linked computers.
fn beside_channel(random: u16) -> u16 {
    (random % 0x7ffe) + 2
}

impl LinkClient {
    fn connect_on(
        config: LinkConfig,
        listener: Arc<dyn LinkListener>,
        channel: u16,
    ) -> Result<Arc<Self>, LinkError> {
        client::relay_url(&config.base_url, &config.desktop_id, &config.device_id)
            .map_err(|detail| LinkError::Invalid { detail })?;
        if config.desktop_public_key.len() != 32 || config.device_private_key.len() != 32 {
            return Err(LinkError::Invalid {
                detail: "keys are 32 bytes".into(),
            });
        }
        let config = Config {
            base_url: config.base_url,
            desktop_id: config.desktop_id.to_lowercase(),
            device_id: config.device_id.to_lowercase(),
            channel,
            desktop_public_key: config.desktop_public_key,
            device_private_key: Zeroizing::new(config.device_private_key),
            device_name: config.device_name,
            user_agent: config.user_agent,
            session_cookie: Zeroizing::new(config.session_cookie),
            rekey_after_messages: crate::channel::REKEY_AFTER_MESSAGES,
        };
        Ok(Self::start(config, listener))
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl LinkClient {
    /// Sends one request; resolves with the `result` JSON. `command_id` repeats an earlier try whose answer was lost.
    pub async fn request(
        &self,
        method: String,
        params_json: String,
        command_id: Option<String>,
    ) -> Result<String, LinkError> {
        let params: Value = serde_json::from_str(&params_json).map_err(|e| LinkError::Invalid {
            detail: e.to_string(),
        })?;
        let (reply, answer) = oneshot::channel();
        self.commands
            .send(Command::Request {
                id: command_id,
                method,
                params,
                reply,
            })
            .map_err(|_| LinkError::SessionEnded)?;
        let result = answer.await.map_err(|_| LinkError::SessionEnded)??;
        Ok(result.to_string())
    }

    /// Opens a watch (`conversation.watch`); frames arrive on `on_watch_frame` with the returned rid.
    pub async fn watch(&self, method: String, params_json: String) -> Result<u32, LinkError> {
        let params: Value = serde_json::from_str(&params_json).map_err(|e| LinkError::Invalid {
            detail: e.to_string(),
        })?;
        let (reply, answer) = oneshot::channel();
        self.commands
            .send(Command::Watch {
                method,
                params,
                reply,
            })
            .map_err(|_| LinkError::SessionEnded)?;
        Ok(answer.await.map_err(|_| LinkError::SessionEnded)??)
    }

    pub fn stop_watch(&self, rid: u32) {
        let _ = self.commands.send(Command::StopWatch(rid));
    }

    /// What the app shows (`kind` = "session" or "mono"), or nothing. The desktop skips a push for it.
    pub fn send_presence(&self, kind: Option<String>, id: Option<String>) {
        let _ = self.commands.send(Command::Presence(kind.zip(id)));
    }

    /// The app came to the foreground or the network changed: probe now, reconnect now if waiting.
    pub fn wake(&self) {
        let _ = self.commands.send(Command::Wake);
    }

    pub fn close(&self) {
        let _ = self.commands.send(Command::Close);
    }
}

// --- Keys and pins ---

#[derive(uniffi::Record)]
pub struct DeviceKey {
    pub private_key: Vec<u8>,
    pub public_key: Vec<u8>,
    pub fingerprint: String,
}

/// True when a call of `method` that failed must be repeated with the same command id.
#[uniffi::export]
pub fn keeps_command_id(method: String) -> bool {
    crate::methods::keeps_command_id(&method)
}

/// A new X25519 device key. Swift stores `private_key` in the Keychain (this device only) and never logs it.
#[uniffi::export]
pub fn generate_device_key() -> DeviceKey {
    let (private, public) = crate::noise::generate_keypair();
    let fingerprint = crate::noise::fingerprint(&public);
    DeviceKey {
        private_key: private.to_vec(),
        public_key: public,
        fingerprint,
    }
}

/// The public half of a stored private key.
#[uniffi::export]
pub fn device_public_key(private_key: Vec<u8>) -> Result<Vec<u8>, LinkError> {
    let private = Zeroizing::new(private_key);
    crate::noise::public_key(&private).map_err(|e| LinkError::Invalid {
        detail: e.to_string(),
    })
}

/// Lowercase hex SHA-256 of a public key.
#[uniffi::export]
pub fn key_fingerprint(public_key: Vec<u8>) -> String {
    crate::noise::fingerprint(&public_key)
}

#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PinCheck {
    /// No pin yet: pin this key.
    New,
    Match,
    /// The directory now has a different key than the pinned one: refuse to connect (pins.ts).
    Changed,
    /// The directory fingerprint does not match the key it sent.
    Invalid,
}

/// Checks the desktop directory entry (`GET /api/desktops/:id`) against the pinned key (TOFU, pins.ts).
#[uniffi::export]
pub fn check_desktop_pin(
    directory_public_key: Vec<u8>,
    directory_fingerprint: String,
    pinned_public_key: Option<Vec<u8>>,
) -> PinCheck {
    if directory_public_key.len() != 32
        || crate::noise::fingerprint(&directory_public_key) != directory_fingerprint.to_lowercase()
    {
        return PinCheck::Invalid;
    }
    match pinned_public_key {
        None => PinCheck::New,
        Some(pinned) if pinned == directory_public_key => PinCheck::Match,
        Some(_) => PinCheck::Changed,
    }
}

// --- Deep links ---

#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DeepLink {
    Session { id: String },
    Mono { id: String },
}

/// `zptah://session/<id>` and `zptah://mono/<id>` (the PWA's Web Push click hands off to the app with these).
#[uniffi::export]
pub fn parse_deep_link(url: String) -> Option<DeepLink> {
    let parsed = url::Url::parse(&url).ok()?;
    if parsed.scheme() != "zptah" {
        return None;
    }
    let kind = parsed.host_str()?;
    let mut segments = parsed.path_segments()?.filter(|s| !s.is_empty());
    let id = segments.next()?;
    if segments.next().is_some() {
        return None;
    }
    let id = percent_decode(id)?;
    let valid = !id.is_empty()
        && id.len() <= 256
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c));
    if !valid {
        return None;
    }
    match kind {
        "session" => Some(DeepLink::Session { id }),
        "mono" => Some(DeepLink::Mono { id }),
        _ => None,
    }
}

fn percent_decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

// --- Transcript ---

#[derive(uniffi::Record)]
pub struct TranscriptUpdate {
    /// The full turn list after the frames, as JSON.
    pub turns_json: String,
    pub busy: Option<bool>,
    pub older: Option<bool>,
    /// The latest question prompt (`"null"` clears it), or None when unchanged.
    pub question_json: Option<String>,
    /// The latest approvals array, or None when unchanged.
    pub approvals_json: Option<String>,
    /// The latest usage limit (`"null"` clears it), or None when unchanged.
    pub usage_limit_json: Option<String>,
    /// The latest cloud instance state (`"null"` clears it), or None when unchanged.
    pub cloud_json: Option<String>,
    pub error: Option<String>,
}

/// The turns of one watched conversation. `apply` returns None when the watch must be reopened fresh.
#[derive(uniffi::Object, Default)]
pub struct Transcript {
    turns: Mutex<Vec<Value>>,
}

#[uniffi::export]
impl Transcript {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn apply(&self, frame_json: String) -> Option<TranscriptUpdate> {
        let frame: Value = serde_json::from_str(&frame_json).ok()?;
        let mut turns = self.turns.lock().ok()?;
        let applied = crate::transcript::apply_frames(&turns, std::slice::from_ref(&frame))?;
        *turns = applied.turns;
        Some(TranscriptUpdate {
            turns_json: Value::Array(turns.clone()).to_string(),
            busy: applied.busy,
            older: applied.older,
            question_json: applied.questions.last().map(Value::to_string),
            approvals_json: applied.approvals.map(|v| v.to_string()),
            usage_limit_json: applied.usage_limit.map(|v| v.to_string()),
            cloud_json: applied.cloud.map(|v| v.to_string()),
            error: applied.error,
        })
    }

    pub fn reset(&self) {
        if let Ok(mut turns) = self.turns.lock() {
            turns.clear();
        }
    }
}

/// The readable text of a turn item (`text` and similar fields), or None.
#[uniffi::export]
pub fn transcript_item_text(item_json: String) -> Option<String> {
    crate::transcript::item_text(&serde_json::from_str(&item_json).ok()?)
}

// --- Local notifications without APNs ---

#[derive(Debug, PartialEq, Eq, uniffi::Enum)]
pub enum AlertKind {
    Approval,
    Question,
    Finished,
}

#[derive(Debug, PartialEq, Eq, uniffi::Record)]
pub struct Alert {
    pub kind: AlertKind,
    /// `session` or `mono` (deep link kind).
    pub target: String,
    pub id: String,
    pub title: String,
}

/// Compares two `workspace.list` results and returns what to notify: a session or Mono that started waiting
/// for an approval or a question, or stopped being busy. Session cards carry `waiting` and `busy`.
#[uniffi::export]
pub fn workspace_alerts(previous_json: String, next_json: String) -> Vec<Alert> {
    let (Ok(previous), Ok(next)) = (
        serde_json::from_str::<Value>(&previous_json),
        serde_json::from_str::<Value>(&next_json),
    ) else {
        return Vec::new();
    };
    let cards = |v: &Value| -> Vec<(String, Value)> {
        v.get("sessions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|c| Some((c.get("id")?.as_str()?.to_owned(), c.clone())))
            .collect()
    };
    let before: std::collections::HashMap<String, Value> = cards(&previous).into_iter().collect();
    let mut alerts = Vec::new();
    for (id, card) in cards(&next) {
        let Some(old) = before.get(&id) else { continue };
        let title = card
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("Session")
            .to_owned();
        let (target, target_id) = match card.get("monoId").and_then(Value::as_str) {
            Some(mono) => ("mono".to_owned(), mono.to_owned()),
            None => ("session".to_owned(), id.clone()),
        };
        let waiting = card.get("waiting").and_then(Value::as_str);
        if waiting.is_some() && waiting != old.get("waiting").and_then(Value::as_str) {
            let kind = if waiting == Some("approval") {
                AlertKind::Approval
            } else {
                AlertKind::Question
            };
            alerts.push(Alert {
                kind,
                target,
                id: target_id,
                title,
            });
            continue;
        }
        let busy = |c: &Value| c.get("busy").and_then(Value::as_bool).unwrap_or(false);
        if busy(old) && !busy(&card) {
            alerts.push(Alert {
                kind: AlertKind::Finished,
                target,
                id: target_id,
                title,
            });
        }
    }
    alerts
}

// --- Approvals ---

/// The title the desktop gives its browser payment card (`ApprovalRequest::title` in
/// crates/monocode-core/src/mono/browser/gate.rs; a test keeps the two equal).
pub(crate) const PAYMENT_APPROVAL_TITLE: &str = "Allow the browser to make a payment?";

/// Whether the in-app card may offer "Allow once" for one entry of `approvals`. It only follows what the
/// desktop sends and never rates risk itself: no for a request it cut (`truncated`, which the desktop refuses
/// too) or marks `answerable: false`, and no for its payment card, since a payment is never approved from a
/// phone and the desktop sends that card without a marker of its own.
#[uniffi::export]
pub fn approval_can_allow(approval_json: String) -> bool {
    let Ok(approval) = serde_json::from_str::<Value>(&approval_json) else {
        return false;
    };
    approval.get("requestId").is_some_and(Value::is_string)
        && approval.get("truncated") != Some(&Value::Bool(true))
        && approval.get("answerable") != Some(&Value::Bool(false))
        && approval.get("label").and_then(Value::as_str) != Some(PAYMENT_APPROVAL_TITLE)
}

/// Methods the app may send (for diagnostics in Settings).
#[uniffi::export]
pub fn allowed_methods() -> Vec<String> {
    crate::methods::APP_METHODS
        .iter()
        .filter(|m| crate::methods::is_allowed(m))
        .map(|m| (*m).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_beside_the_app_never_takes_its_channel_or_a_peer_one() {
        for random in [0, 1, 2, 0x7ffd, 0x7ffe, 0x7fff, 0x8000, u16::MAX] {
            let channel = beside_channel(random);
            assert!((2..=0x7fff).contains(&channel), "{random} -> {channel}");
            assert_ne!(channel, APP_CHANNEL);
        }
    }

    /// Panics at the first status, inside the link's task, and passes on what comes after.
    struct PanicsOnConnecting(std::sync::mpsc::Sender<LinkStatus>);

    impl LinkListener for PanicsOnConnecting {
        fn on_status(&self, status: LinkStatus) {
            assert_ne!(status, LinkStatus::Connecting, "the panic of this test");
            let _ = self.0.send(status);
        }
        fn on_state(&self, _: String) {}
        fn on_watch_frame(&self, _: u32, _: String) {}
        fn on_watch_closed(&self, _: u32, _: Option<String>) {}
        fn on_presence(&self, _: bool) {}
    }

    #[test]
    fn a_link_that_panics_is_reported_as_stopped() {
        let (statuses, seen) = std::sync::mpsc::channel();
        let config = Config {
            base_url: "http://127.0.0.1:9".into(),
            desktop_id: String::new(),
            device_id: String::new(),
            channel: APP_CHANNEL,
            desktop_public_key: Vec::new(),
            device_private_key: Zeroizing::new(Vec::new()),
            device_name: String::new(),
            user_agent: String::new(),
            session_cookie: Zeroizing::new(String::new()),
            rekey_after_messages: crate::channel::REKEY_AFTER_MESSAGES,
        };
        let _link = LinkClient::start(config, Arc::new(PanicsOnConnecting(statuses)));
        let status = seen.recv_timeout(std::time::Duration::from_secs(20));
        assert!(
            matches!(&status, Ok(LinkStatus::Stopped { reason, .. }) if reason == "crashed"),
            "{status:?}"
        );
    }
}
