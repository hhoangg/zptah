//! The primary's link to one executor: a poll-driven state machine over an injectable
//! [`PeerTransport`]. It owns no socket and no timer. The app layer implements the transport on
//! the real relay (`GET /relay/peer/:executorId` with the peer token) and calls
//! [`PeerLink::poll`] with the current time in milliseconds; tests implement it over in-memory
//! queues with an injected clock.
//!
//! The handshake is the browser's: Noise IK with the production
//! [`Initiator`](crate::mobile::web_link::noise::Initiator), prologue
//! `"monoptah-web/1" || desktopId || peerId || channel`, the channel in the peer range. The
//! reconnect schedule is `web_link::relay`'s: exponential backoff with full jitter, one-shot
//! retries for 1001 and 4009, a penalty for 4008 and 4010, and no retry after a revoke.
//!
//! Nothing here logs frame bytes, plaintext or key material.
use super::LinkState;
use crate::mobile::peer_wire::{CommandStatus, Push, Refusal, SendReply, StartReply};
use crate::mobile::policy::Permission;
use crate::mobile::web_link::frame::{
    split_message, Frame, FrameType, Plaintext, Pushed, Reassembler, MAX_REQUEST_BYTES,
    PEER_CHANNEL_MIN,
};
use crate::mobile::web_link::noise::{Initiator, Transport};
use crate::mobile::web_link::relay::{backoff_ceiling, react, Budget, End, Step, Timing};
use crate::mobile::web_link::session::{PROTO, REKEY_AFTER_MESSAGES, REKEY_AFTER_MS};
use crate::mobile::web_link::WebState;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

/// How long the primary waits for the answer to one call. The executor gives the app a shorter
/// time (`PEER_REPLY_WAIT`), so its "busy" answer always arrives before this timeout fires.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(20);
use zeroize::Zeroizing;

/// How a connection of the transport ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The relay closed with this code (`None`: a close frame with no code).
    Closed(Option<u16>),
    /// The socket failed or ended without a close frame, or could not be dialed.
    Lost,
    /// The upgrade was refused with HTTP 401 (the peer token is unknown or revoked).
    Unauthorized,
}

impl From<Ended> for End {
    fn from(ended: Ended) -> Self {
        match ended {
            Ended::Closed(code) => End::Closed(code),
            Ended::Lost => End::Lost,
            Ended::Unauthorized => End::Unauthorized,
        }
    }
}

/// What the transport reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inbound {
    /// The dial started by [`PeerTransport::begin_connect`] succeeded.
    Connected,
    /// A relay frame for this link.
    Frame(Frame),
    /// The connection ended (or the dial failed).
    Closed(Ended),
}

/// The relay socket as the link sees it. Nothing here may block for long.
pub trait PeerTransport {
    /// Starts dialing the executor's room. The answer arrives through [`PeerTransport::poll`] as
    /// `Connected` or `Closed`.
    fn begin_connect(&mut self);
    /// Writes one frame. An error means the connection is gone.
    fn send(&mut self, frame: Frame) -> Result<(), Ended>;
    /// The next thing that happened, if anything.
    fn poll(&mut self) -> Option<Inbound>;
    /// Drops the connection (no answer expected).
    fn close(&mut self);
}

/// Every duration of the link, injectable so tests need not wait.
#[derive(Clone, Copy, Debug)]
pub struct LinkTiming {
    /// First backoff ceiling.
    pub base: Duration,
    /// Backoff cap.
    pub cap: Duration,
    /// Wait after a rate-limit or room-quota close.
    pub penalty: Duration,
    /// A connection this old resets the backoff and the one-shot retries.
    pub stable: Duration,
    /// The relay dial and then the handshake may each take this long.
    pub connect: Duration,
    /// An answer to a call is waited for this long; then the call is `Timeout`.
    pub call: Duration,
}

impl Default for LinkTiming {
    fn default() -> Self {
        Self {
            base: Duration::from_secs(1),
            cap: Duration::from_secs(60),
            penalty: Duration::from_secs(60),
            stable: Duration::from_secs(30),
            connect: Duration::from_secs(15),
            call: CALL_TIMEOUT,
        }
    }
}

impl LinkTiming {
    fn relay(&self) -> Timing {
        Timing {
            base: self.base,
            cap: self.cap,
            penalty: self.penalty,
            stable: self.stable,
            ..Timing::default()
        }
    }
}

/// How the link is set up. The key and the ids never appear in a `Debug` output.
pub struct LinkConfig {
    /// This desktop's static private key.
    pub primary_private: Zeroizing<[u8; 32]>,
    /// The executor's public key, already vetted against the pin (`PeerLinks::observe_key`).
    pub executor_public: [u8; 32],
    /// The executor's server desktop id (the relay room), as 16 bytes.
    pub desktop_id: [u8; 16],
    /// The peer row id (the relay device id), as 16 bytes.
    pub peer_id: [u8; 16],
    /// A channel in the peer range (`0x8000` and above): the relay refuses a peer socket on any other.
    pub channel: u16,
    /// This desktop's name, sent in HS1 for the executor's prompt.
    pub primary_name: String,
    pub timing: LinkTiming,
}

/// Why [`PeerLink::new`] refused a configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// The channel is below the peer range.
    ChannelOutsidePeerRange,
}

/// The id of a call, to match its answer.
pub type CallId = u64;

/// How a call ended.
#[derive(Clone, Debug, PartialEq)]
pub enum CallResult {
    /// The executor answered `ok` with this result.
    Ok(Value),
    /// The executor answered with an error (`code` is its stable key, when it sent one).
    Failed { error: String, code: Option<String> },
    /// No answer in [`LinkTiming::call`]. The request was written; whether it was acted on is unknown.
    Timeout,
    /// The connection ended after the request was written and before an answer.
    Lost,
}

/// Why a call could not be sent. Nothing was written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallError {
    /// The link is not `Connected` (or its write failed first): the primary says `refused("offline")`.
    Offline(LinkState),
    /// The request does not fit the frame limits.
    TooLarge,
}

/// What the link reports to the app layer.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkEvent {
    /// The state changed. `Some(reason)` is the text for Settings.
    State(LinkState, Option<String>),
    /// The executor confirmed this primary with this permission (also after a change).
    Permission(Permission),
    /// A call ended.
    Answer { id: CallId, result: CallResult },
    /// The capabilities the executor granted this primary, from its `state: confirmed` envelope
    /// (sent right after [`LinkEvent::Permission`], and again whenever the owner changes them).
    /// `["readSessions"]` means `peer.readSession` is allowed. Unknown names are kept as sent.
    Capabilities(Vec<String>),
    /// An unsolicited push of the executor (`type: "push"`). Best effort: nothing depends on it.
    /// A push that is unknown or malformed never reaches here.
    Push(Push),
}

/// The capability name that allows `peer.readSession`.
pub const CAP_READ_SESSIONS: &str = "readSessions";

enum Phase {
    /// Nothing running (never started, or stopped by the owner).
    Stopped,
    /// Waiting for the next attempt.
    Waiting { until: u64 },
    /// The dial is under way.
    Dialing { since: u64 },
    /// HS1 is sent; HS2 is awaited.
    Handshake {
        initiator: Box<Initiator>,
        since: u64,
    },
    /// The transport is up.
    Up { session: Box<Up> },
    /// The pairing is over for good.
    Dead,
}

struct Up {
    transport: Transport,
    reassembler: Reassembler,
    since: u64,
    last_rekey: u64,
    next_msg_id: u32,
}

struct Call {
    sent_at: u64,
}

/// The link of one primary to one executor.
pub struct PeerLink<T: PeerTransport> {
    cfg: LinkConfig,
    transport: T,
    phase: Phase,
    state: LinkState,
    permission: Option<Permission>,
    capabilities: Vec<String>,
    attempt: u32,
    budget: Budget,
    calls: HashMap<CallId, Call>,
    next_call: CallId,
    jitter: Box<dyn Fn(Duration) -> Duration + Send>,
}

fn full_jitter(ceiling: Duration) -> Duration {
    use rand::Rng;
    let millis = u64::try_from(ceiling.as_millis()).unwrap_or(u64::MAX);
    Duration::from_millis(rand::rng().random_range(0..=millis))
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

impl<T: PeerTransport> PeerLink<T> {
    pub fn new(cfg: LinkConfig, transport: T) -> Result<Self, ConfigError> {
        if cfg.channel < PEER_CHANNEL_MIN {
            return Err(ConfigError::ChannelOutsidePeerRange);
        }
        Ok(Self {
            cfg,
            transport,
            phase: Phase::Stopped,
            state: LinkState::Off,
            permission: None,
            capabilities: Vec::new(),
            attempt: 0,
            budget: Budget::new(),
            calls: HashMap::new(),
            next_call: 1,
            jitter: Box::new(full_jitter),
        })
    }

    /// Replaces the backoff jitter (tests use `|ceiling| ceiling` to know the wait).
    pub fn with_jitter(mut self, jitter: impl Fn(Duration) -> Duration + Send + 'static) -> Self {
        self.jitter = Box::new(jitter);
        self
    }

    pub fn state(&self) -> LinkState {
        self.state
    }

    /// The permission the executor reported when it confirmed this primary.
    pub fn permission(&self) -> Option<Permission> {
        self.permission
    }

    /// The capabilities the executor reported when it confirmed this primary (empty until then,
    /// and again after the link drops or the executor says pending).
    pub fn capabilities(&self) -> &[String] {
        &self.capabilities
    }

    /// Whether `peer.readSession` is allowed on this link right now: the link is `Connected` and
    /// the executor's last `confirmed` state carried `readSessions`. The executor still checks
    /// on every call; this only lets the Chief refuse early with a clear reason.
    pub fn can_read_sessions(&self) -> bool {
        self.state == LinkState::Connected
            && self.capabilities.iter().any(|c| c == CAP_READ_SESSIONS)
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Calls written and not yet answered.
    pub fn in_flight(&self) -> usize {
        self.calls.len()
    }

    fn set_state(&mut self, state: LinkState, reason: Option<String>, out: &mut Vec<LinkEvent>) {
        if self.state != state {
            self.state = state;
            out.push(LinkEvent::State(state, reason));
        }
    }

    /// Starts the link (the owner switched it on): the first dial starts at once.
    pub fn start(&mut self, now_ms: u64) -> Vec<LinkEvent> {
        let mut out = Vec::new();
        if matches!(self.phase, Phase::Stopped | Phase::Dead) {
            self.attempt = 0;
            self.budget = Budget::new();
            self.dial(now_ms, &mut out);
        }
        out
    }

    /// Stops the link (the owner switched it off): the connection is dropped and the calls in
    /// flight end `Lost`.
    pub fn stop(&mut self) -> Vec<LinkEvent> {
        let mut out = Vec::new();
        self.transport.close();
        self.fail_calls(&mut out);
        self.phase = Phase::Stopped;
        self.permission = None;
        self.capabilities.clear();
        self.set_state(LinkState::Off, None, &mut out);
        out
    }

    fn dial(&mut self, now_ms: u64, out: &mut Vec<LinkEvent>) {
        self.transport.begin_connect();
        self.phase = Phase::Dialing { since: now_ms };
        self.set_state(LinkState::Connecting, None, out);
    }

    fn fail_calls(&mut self, out: &mut Vec<LinkEvent>) {
        let mut ids: Vec<CallId> = self.calls.keys().copied().collect();
        ids.sort_unstable();
        for id in ids {
            self.calls.remove(&id);
            out.push(LinkEvent::Answer {
                id,
                result: CallResult::Lost,
            });
        }
    }

    /// The connection ended. Calls in flight are `Lost`; the next step comes from the relay's table.
    fn ended(&mut self, ended: Ended, now_ms: u64, out: &mut Vec<LinkEvent>) {
        self.transport.close();
        self.fail_calls(out);
        self.permission = None;
        self.capabilities.clear();
        let step = react(ended.into(), &mut self.budget);
        match step {
            Step::Stop {
                state: WebState::Revoked,
                error,
            } => {
                self.phase = Phase::Dead;
                self.set_state(LinkState::Revoked, Some(error), out);
            }
            Step::Stop { error, .. } => {
                // Refused for a reason a retry cannot fix soon: try again after the penalty.
                self.phase = Phase::Waiting {
                    until: now_ms.saturating_add(millis(self.cfg.timing.penalty)),
                };
                self.set_state(LinkState::Offline, Some(error), out);
            }
            Step::Immediate => {
                self.dial(now_ms, out);
            }
            Step::Backoff { reason } => {
                let ceiling = backoff_ceiling(&self.cfg.timing.relay(), self.attempt);
                self.attempt = self.attempt.saturating_add(1);
                let wait = (self.jitter)(ceiling);
                self.phase = Phase::Waiting {
                    until: now_ms.saturating_add(millis(wait)),
                };
                self.set_state(LinkState::Offline, reason, out);
            }
            Step::Penalty { reason } => {
                self.phase = Phase::Waiting {
                    until: now_ms.saturating_add(millis(self.cfg.timing.penalty)),
                };
                self.set_state(LinkState::Offline, Some(reason), out);
            }
        }
    }

    /// The time of the next thing the link wants to do on its own (a retry, a timeout), for the
    /// caller's sleep. `None` when nothing is scheduled.
    pub fn next_wake(&self) -> Option<u64> {
        let timing = &self.cfg.timing;
        let phase = match &self.phase {
            Phase::Waiting { until } => Some(*until),
            Phase::Dialing { since } | Phase::Handshake { since, .. } => {
                Some(since.saturating_add(millis(timing.connect)))
            }
            _ => None,
        };
        let calls = self
            .calls
            .values()
            .map(|c| c.sent_at.saturating_add(millis(timing.call)))
            .min();
        [phase, calls].into_iter().flatten().min()
    }

    /// Drives the link: reads what the transport has, runs the timeouts and the retry schedule.
    pub fn poll(&mut self, now_ms: u64) -> Vec<LinkEvent> {
        let mut out = Vec::new();
        while let Some(inbound) = self.transport.poll() {
            match inbound {
                Inbound::Connected => self.on_connected(now_ms, &mut out),
                Inbound::Frame(frame) => self.on_frame(frame, now_ms, &mut out),
                Inbound::Closed(ended) => {
                    if !matches!(self.phase, Phase::Stopped | Phase::Dead) {
                        self.ended(ended, now_ms, &mut out);
                    }
                }
            }
        }
        self.run_timers(now_ms, &mut out);
        out
    }

    fn run_timers(&mut self, now_ms: u64, out: &mut Vec<LinkEvent>) {
        let connect = millis(self.cfg.timing.connect);
        match &self.phase {
            Phase::Waiting { until } if now_ms >= *until => self.dial(now_ms, out),
            Phase::Dialing { since } | Phase::Handshake { since, .. }
                if now_ms.saturating_sub(*since) >= connect =>
            {
                self.ended(Ended::Lost, now_ms, out);
            }
            // A connection that held resets the backoff and the one-shot retries.
            Phase::Up { session }
                if now_ms.saturating_sub(session.since) >= millis(self.cfg.timing.stable) =>
            {
                self.attempt = 0;
                self.budget = Budget::new();
            }
            _ => {}
        }
        let call = millis(self.cfg.timing.call);
        let mut late: Vec<CallId> = self
            .calls
            .iter()
            .filter(|(_, c)| now_ms.saturating_sub(c.sent_at) >= call)
            .map(|(id, _)| *id)
            .collect();
        late.sort_unstable();
        for id in late {
            self.calls.remove(&id);
            out.push(LinkEvent::Answer {
                id,
                result: CallResult::Timeout,
            });
        }
    }

    fn on_connected(&mut self, now_ms: u64, out: &mut Vec<LinkEvent>) {
        if !matches!(self.phase, Phase::Dialing { .. }) {
            return;
        }
        let built = Initiator::new(
            &self.cfg.primary_private,
            &self.cfg.executor_public,
            &self.cfg.desktop_id,
            &self.cfg.peer_id,
            self.cfg.channel,
        );
        let hello = json!({"proto": PROTO, "name": self.cfg.primary_name});
        let sent = built.map_err(|_| Ended::Lost).and_then(|mut initiator| {
            let body = initiator
                .write_hs1(hello.to_string().as_bytes())
                .map_err(|_| Ended::Lost)?;
            self.transport.send(Frame {
                kind: FrameType::Hs1,
                channel: self.cfg.channel,
                device_id: self.cfg.peer_id,
                body,
            })?;
            Ok(initiator)
        });
        match sent {
            Ok(initiator) => {
                self.phase = Phase::Handshake {
                    initiator: Box::new(initiator),
                    since: now_ms,
                };
            }
            Err(ended) => self.ended(ended, now_ms, out),
        }
    }

    fn on_frame(&mut self, frame: Frame, now_ms: u64, out: &mut Vec<LinkEvent>) {
        if frame.channel != self.cfg.channel || frame.device_id != self.cfg.peer_id {
            return;
        }
        match frame.kind {
            // A BYE ends the connection, in the handshake or after it.
            FrameType::Bye => {
                if matches!(self.phase, Phase::Handshake { .. } | Phase::Up { .. }) {
                    self.ended(Ended::Closed(None), now_ms, out);
                }
            }
            FrameType::Hs2 => self.on_hs2(&frame.body, now_ms, out),
            FrameType::Transport => self.on_transport(&frame.body, now_ms, out),
            _ => {}
        }
    }

    fn on_hs2(&mut self, body: &[u8], now_ms: u64, out: &mut Vec<LinkEvent>) {
        let Phase::Handshake { .. } = &self.phase else {
            return;
        };
        let Phase::Handshake { initiator, .. } = std::mem::replace(&mut self.phase, Phase::Stopped)
        else {
            return;
        };
        let proto_ok = |payload: &[u8]| {
            serde_json::from_slice::<Value>(payload)
                .ok()
                .and_then(|v| v["proto"].as_u64())
                == Some(u64::from(PROTO))
        };
        match initiator.read_hs2(body) {
            Ok((payload, transport)) if proto_ok(&payload) => {
                self.phase = Phase::Up {
                    session: Box::new(Up {
                        transport,
                        reassembler: Reassembler::default(),
                        since: now_ms,
                        last_rekey: now_ms,
                        next_msg_id: 0,
                    }),
                };
                // The executor says whether it confirmed this primary right after HS2; until
                // then the link is up but not usable.
                self.set_state(LinkState::Pending, None, out);
            }
            _ => self.ended(Ended::Lost, now_ms, out),
        }
    }

    fn on_transport(&mut self, body: &[u8], now_ms: u64, out: &mut Vec<LinkEvent>) {
        let Phase::Up { session } = &mut self.phase else {
            return;
        };
        let plain = match session.transport.decrypt(body) {
            Ok(plain) => plain,
            Err(_) => {
                self.ended(Ended::Lost, now_ms, out);
                return;
            }
        };
        let pushed = session.reassembler.push(&plain, now_ms);
        let envelope = match pushed {
            Err(_) => {
                self.ended(Ended::Lost, now_ms, out);
                return;
            }
            Ok(Pushed::Rekey) => {
                session.transport.rekey_incoming();
                return;
            }
            Ok(Pushed::Partial) => return,
            Ok(Pushed::Message(bytes)) => match serde_json::from_slice::<Value>(&bytes) {
                Ok(value) => value,
                Err(_) => {
                    self.ended(Ended::Lost, now_ms, out);
                    return;
                }
            },
        };
        self.on_envelope(&envelope, out);
    }

    fn on_envelope(&mut self, envelope: &Value, out: &mut Vec<LinkEvent>) {
        if envelope["type"] == "state" {
            match envelope["state"].as_str() {
                Some("confirmed") => {
                    let permission = match envelope["permission"].as_str() {
                        Some("control") => Permission::Control,
                        _ => Permission::Read,
                    };
                    self.permission = Some(permission);
                    // Only text names are kept; anything else in the list is dropped.
                    self.capabilities = envelope["capabilities"]
                        .as_array()
                        .map(|list| {
                            list.iter()
                                .filter_map(Value::as_str)
                                .take(16)
                                .map(|name| name.chars().take(32).collect())
                                .collect()
                        })
                        .unwrap_or_default();
                    self.set_state(LinkState::Connected, None, out);
                    out.push(LinkEvent::Permission(permission));
                    out.push(LinkEvent::Capabilities(self.capabilities.clone()));
                }
                Some("pending") => {
                    self.permission = None;
                    self.capabilities.clear();
                    self.set_state(LinkState::Pending, None, out);
                }
                _ => {}
            }
            return;
        }
        if envelope["type"] == "push" {
            // Only a confirmed link takes a push, and one that is unknown or malformed is
            // dropped: a push never ends the link.
            if self.state == LinkState::Connected {
                if let Some(push) = Push::from_envelope(envelope) {
                    out.push(LinkEvent::Push(push));
                }
            }
            return;
        }
        let Some(id) = envelope["rid"].as_u64() else {
            return;
        };
        // An answer to a call that already timed out (or never existed) is dropped.
        if self.calls.remove(&id).is_none() {
            return;
        }
        let result = if envelope["ok"] == true {
            CallResult::Ok(envelope["result"].clone())
        } else {
            CallResult::Failed {
                error: envelope["error"]
                    .as_str()
                    .unwrap_or("The executor refused the call")
                    .chars()
                    .take(200)
                    .collect(),
                code: envelope["code"].as_str().map(str::to_owned),
            }
        };
        out.push(LinkEvent::Answer { id, result });
    }

    /// Sends one `peer.*` call. Only a `Connected` link sends: any other state is
    /// `Err(CallError::Offline(state))` and nothing was written, so the primary answers the owner
    /// `refused("offline")` and queues nothing. `Ok(id)` means the request was written; its
    /// answer arrives as [`LinkEvent::Answer`] (`Timeout` or `Lost` when none comes).
    pub fn call(
        &mut self,
        method: &str,
        params: Value,
        now_ms: u64,
    ) -> Result<(CallId, Vec<LinkEvent>), CallError> {
        let mut events = Vec::new();
        if self.state != LinkState::Connected {
            return Err(CallError::Offline(self.state));
        }
        let id = self.next_call;
        let envelope = json!({
            "version": 1,
            "rid": id,
            "id": format!("p{id}"),
            "method": method,
            "params": params,
        });
        let frames = self.encrypt(&envelope, now_ms)?;
        self.next_call += 1;
        let mut first = true;
        for frame in frames {
            if let Err(ended) = self.transport.send(frame) {
                if first {
                    // Nothing left this desktop: the owner may retry, so this is a refusal.
                    self.ended(ended, now_ms, &mut events);
                    return Err(CallError::Offline(self.state));
                }
                // Part of a multi-frame request left: the call is in flight and ends `Lost`.
                self.calls.insert(id, Call { sent_at: now_ms });
                self.ended(ended, now_ms, &mut events);
                return Ok((id, events));
            }
            first = false;
        }
        self.calls.insert(id, Call { sent_at: now_ms });
        Ok((id, events))
    }

    fn encrypt(&mut self, envelope: &Value, now_ms: u64) -> Result<Vec<Frame>, CallError> {
        let Phase::Up { session } = &mut self.phase else {
            return Err(CallError::Offline(self.state));
        };
        let bytes = serde_json::to_vec(envelope).map_err(|_| CallError::TooLarge)?;
        let msg_id = session.next_msg_id;
        session.next_msg_id = session.next_msg_id.wrapping_add(1);
        let parts =
            split_message(&bytes, msg_id, MAX_REQUEST_BYTES).map_err(|_| CallError::TooLarge)?;
        let frame = |body: Vec<u8>| Frame {
            kind: FrameType::Transport,
            channel: self.cfg.channel,
            device_id: self.cfg.peer_id,
            body,
        };
        let mut frames = Vec::with_capacity(parts.len());
        for part in parts {
            let due = session.transport.sent_count() >= REKEY_AFTER_MESSAGES
                || now_ms.saturating_sub(session.last_rekey) >= REKEY_AFTER_MS;
            if due {
                let rekey = Plaintext::Rekey.encode().map_err(|_| CallError::TooLarge)?;
                let body = session
                    .transport
                    .encrypt(&rekey)
                    .map_err(|_| CallError::Offline(LinkState::Offline))?;
                frames.push(frame(body));
                session.transport.rekey_outgoing();
                session.last_rekey = now_ms;
            }
            let body = session
                .transport
                .encrypt(&part)
                .map_err(|_| CallError::Offline(LinkState::Offline))?;
            frames.push(frame(body));
        }
        Ok(frames)
    }
}

// ---- What a command call means for the proposal ----

/// What the primary does with the owner's Send after the executor answered, or did not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    /// The executor took it: `QueuedAtMono` there.
    Accepted,
    /// The executor, or the link, refused it. Terminal on the primary.
    Refused(String),
    /// A replay of a command that ended there (`Failed` or `NotAttempted`), as
    /// `peer.command.status` reports it. Terminal on the primary, never sent again.
    Ended(crate::mono::chief::ProposalState),
    /// The answer was lost or unreadable: the proposal becomes `Unknown` and `peer.command.status`
    /// with the same id resolves it. The command is never sent again without an answer.
    Unknown,
}

/// The refusal for a Send while the link is not `Connected`: nothing is written or queued.
pub fn offline_outcome() -> SendOutcome {
    SendOutcome::Refused(Refusal::Offline.as_str().to_owned())
}

/// The meaning of the answer to `peer.command.send`.
pub fn send_outcome(result: &CallResult) -> SendOutcome {
    match result {
        CallResult::Ok(value) => match SendReply::from_value(value) {
            Some(SendReply::QueuedAtMono) => SendOutcome::Accepted,
            Some(SendReply::Refused(reason)) => SendOutcome::Refused(reason),
            Some(SendReply::Ended(status)) => match status.into_state() {
                Some(state) if state.is_terminal() => SendOutcome::Ended(state),
                _ => SendOutcome::Unknown,
            },
            None => SendOutcome::Unknown,
        },
        // The executor's policy refused the call itself (revoked, read only, ...).
        // `busy` is also what the executor answers when the app did not reply in time, after it
        // may have taken the command: not delivered cannot be told from delivered, so the
        // proposal is `Unknown` and `peer.command.status` resolves it.
        CallResult::Failed { code, .. } if code.as_deref() == Some("busy") => SendOutcome::Unknown,
        CallResult::Failed { error, code } => SendOutcome::Refused(
            code.clone()
                .unwrap_or_else(|| error.chars().take(64).collect()),
        ),
        CallResult::Timeout | CallResult::Lost => SendOutcome::Unknown,
    }
}

/// The meaning of the answer to `peer.start` (phase 5): the same outcomes as a command, and for an
/// accepted start the id of the Mono it went through (the new one when the executor created a
/// Mono). Offline, lost and refused answers have the same semantics as [`send_outcome`].
pub fn start_outcome(result: &CallResult) -> (SendOutcome, Option<String>) {
    match result {
        CallResult::Ok(value) => match StartReply::from_value(value) {
            Some(StartReply {
                reply: SendReply::QueuedAtMono,
                mono_id,
            }) => (SendOutcome::Accepted, mono_id),
            Some(StartReply {
                reply: SendReply::Refused(reason),
                ..
            }) => (SendOutcome::Refused(reason), None),
            // A start is never queued or replayed, so no status replay is expected for it. If
            // one arrives anyway, treat it like a command's replay and never send again.
            Some(StartReply {
                reply: SendReply::Ended(status),
                ..
            }) => match status.into_state() {
                Some(state) if state.is_terminal() => (SendOutcome::Ended(state), None),
                _ => (SendOutcome::Unknown, None),
            },
            None => (SendOutcome::Unknown, None),
        },
        other => (send_outcome(other), None),
    }
}

/// The state the answer to `peer.command.status` puts a proposal in, or `None` when the answer
/// is not usable (ask again later).
pub fn status_state(result: &CallResult) -> Option<crate::mono::chief::ProposalState> {
    let CallResult::Ok(value) = result else {
        return None;
    };
    serde_json::from_value::<CommandStatus>(value.clone())
        .ok()?
        .into_state()
}
