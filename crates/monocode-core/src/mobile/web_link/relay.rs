//! The outbound relay connection of the web link (architecture 4.4 and 4.5).
//!
//! One task dials `wss://<host>/relay/desktop/<id>` with the desktop token,
//! keeps the socket alive with a text `ping`, feeds binary frames to the
//! session table, and reconnects with exponential backoff and full jitter. It
//! binds no port. Nothing here logs frame bytes, plaintext or the token.
use super::channel::{Out, Requests};
use super::desktop_api;
use super::frame::{CloseCode, Frame, FrameType, RELAY_ERROR_CODES};
use super::presence;
use super::session::{Action, Directory, Lookup, SendError, SessionTable, PROTO};
use super::{LinkCommand, WebLink, WebState};
use crate::mobile::host::MobileHost;
use crate::mobile::identity_store::WebIdentity;
use crate::mobile::policy::{self, DeviceKind};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::{sync::mpsc, time::Instant};
use tokio_tungstenite::tungstenite::{
    client::IntoClientRequest,
    http::{header::AUTHORIZATION, HeaderValue},
    protocol::WebSocketConfig,
    Error as WsError, Message,
};
use zeroize::Zeroizing;

/// What the desktop shows when the relay refused it for good.
pub const REVOKED_TEXT: &str = "Web app: access revoked, pair again";
/// Longest wait for the relay to accept the WebSocket upgrade.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Every duration the client uses, injectable so tests need not wait.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timing {
    /// First backoff ceiling.
    pub base: Duration,
    /// Backoff cap.
    pub cap: Duration,
    /// Wait after a rate-limit or room-quota close.
    pub penalty: Duration,
    /// Keepalive `ping` interval.
    pub ping: Duration,
    /// How often the session table's timeouts run.
    pub tick: Duration,
    /// A connection this old resets the backoff and the one-shot retries.
    pub stable: Duration,
    /// No inbound message at all (the relay answers `ping` with `pong`) for
    /// this long means the path is dead: the connection counts as lost.
    pub read_deadline: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            base: Duration::from_secs(1),
            cap: Duration::from_secs(60),
            penalty: Duration::from_secs(60),
            ping: Duration::from_secs(30),
            tick: Duration::from_secs(5),
            stable: Duration::from_secs(30),
            read_deadline: Duration::from_secs(90),
        }
    }
}

/// The relay URL for `host_url` (`https://H[:p]` or `wss://H[:p]`) and the
/// desktop id. `http://` and `ws://` are accepted only when
/// `allow_insecure_localhost` is set and the host is local; production passes
/// `cfg!(debug_assertions)`. A path, query, fragment or userinfo is refused.
pub fn relay_url(
    host_url: &str,
    desktop_id: &str,
    allow_insecure_localhost: bool,
) -> Result<String, String> {
    if desktop_id.is_empty()
        || !desktop_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Invalid desktop id".into());
    }
    let (secure, rest) = if let Some(rest) = host_url.strip_prefix("https://") {
        (true, rest)
    } else if let Some(rest) = host_url.strip_prefix("wss://") {
        (true, rest)
    } else if let Some(rest) = host_url.strip_prefix("http://") {
        (false, rest)
    } else if let Some(rest) = host_url.strip_prefix("ws://") {
        (false, rest)
    } else {
        return Err("The web host must be an https:// address".into());
    };
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    if rest.is_empty() || rest.contains(['/', '?', '#', '@', '\\', ' ']) {
        return Err("The web host address must be a bare host".into());
    }
    let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
        let (host, after) = inner.split_once(']').ok_or("Invalid web host address")?;
        let port = match after {
            "" => None,
            after => Some(after.strip_prefix(':').ok_or("Invalid web host address")?),
        };
        (format!("[{host}]"), port)
    } else {
        match rest.split_once(':') {
            Some((host, port)) => (host.to_string(), Some(port)),
            None => (rest.to_string(), None),
        }
    };
    let port = match port {
        None | Some("") => None,
        Some(port) => {
            let valid = port.len() <= 5
                && port.chars().all(|c| c.is_ascii_digit())
                && port.parse::<u32>().is_ok_and(|p| (1..=65_535).contains(&p));
            if !valid {
                return Err("Invalid web host port".into());
            }
            Some(port)
        }
    };
    if host.is_empty() || host == "[]" || (host.contains(':') && !host.starts_with('[')) {
        return Err("Invalid web host address".into());
    }
    if !secure {
        let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
        if !allow_insecure_localhost || !local {
            return Err("The web host must use https://".into());
        }
    }
    let scheme = if secure { "wss" } else { "ws" };
    let authority = match port {
        Some(port) => format!("{host}:{port}"),
        None => host,
    };
    Ok(format!("{scheme}://{authority}/relay/desktop/{desktop_id}"))
}

/// The backoff ceiling for attempt `attempt` (0 based): `base`, doubling, capped.
pub(crate) fn backoff_ceiling(timing: &Timing, attempt: u32) -> Duration {
    timing
        .base
        .saturating_mul(1u32.checked_shl(attempt.min(16)).unwrap_or(u32::MAX))
        .min(timing.cap)
}

/// Full jitter: uniform in `[0, ceiling]`.
fn jitter(ceiling: Duration) -> Duration {
    use rand::Rng;
    let millis = u64::try_from(ceiling.as_millis()).unwrap_or(u64::MAX);
    Duration::from_millis(rand::rng().random_range(0..=millis))
}

/// How one connection ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    /// The relay closed with this code (`None`: a close frame with no code).
    Closed(Option<u16>),
    /// The socket failed or ended without a close frame.
    Lost,
    /// The upgrade was refused with HTTP 401.
    Unauthorized,
}

/// What to do after a connection ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Stop { state: WebState, error: String },
    Immediate,
    Backoff { reason: Option<String> },
    Penalty { reason: String },
}

/// The one-shot retries of architecture 4.5 (1001 and 4009).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Budget {
    going_away: bool,
    replaced: bool,
}

impl Budget {
    pub(crate) fn new() -> Self {
        Self {
            going_away: true,
            replaced: true,
        }
    }
}

/// The close-code table of architecture 4.5, from the desktop's side.
pub(crate) fn react(end: End, budget: &mut Budget) -> Step {
    let revoked = || Step::Stop {
        state: WebState::Revoked,
        error: REVOKED_TEXT.into(),
    };
    let code = match end {
        End::Lost => {
            return Step::Backoff {
                reason: Some("The connection to the relay was lost".into()),
            }
        }
        End::Unauthorized => return revoked(),
        End::Closed(code) => code,
    };
    match code {
        Some(1001) if std::mem::take(&mut budget.going_away) => Step::Immediate,
        Some(4009) if std::mem::take(&mut budget.replaced) => Step::Immediate,
        Some(1008) => Step::Stop {
            state: WebState::Offline,
            error: "The relay refused the connection (policy)".into(),
        },
        Some(1009) => Step::Stop {
            state: WebState::Offline,
            error: "The relay refused a message as too big".into(),
        },
        Some(4001 | 4003 | 4011) => revoked(),
        Some(4008) => Step::Penalty {
            reason: "The relay is rate limiting this desktop".into(),
        },
        Some(4010) => Step::Penalty {
            reason: "The relay has no room for this desktop".into(),
        },
        Some(code) => Step::Backoff {
            reason: CloseCode::from_code(code)
                .filter(|c| *c != CloseCode::Normal)
                .map(|c| format!("The relay closed the connection ({})", c.as_str())),
        },
        None => Step::Backoff { reason: None },
    }
}

/// The WebSocket address to connect to: always the canonical one built from
/// the host and the desktop id (`wss` for https, lowercase hyphenated id). The
/// stored string is used only when it is exactly that address; any other form
/// (an `https` scheme, an upper-case id, a bare host from an older install)
/// falls back to the canonical one. `base` is the checked HTTP base of `stored`.
pub(crate) fn connect_url(
    stored: &str,
    base: &str,
    desktop_uuid: &uuid::Uuid,
) -> Result<String, String> {
    let canonical = relay_url(
        base,
        &desktop_uuid.hyphenated().to_string(),
        cfg!(debug_assertions),
    )?;
    Ok(if stored.trim() == canonical {
        stored.trim().to_owned()
    } else {
        canonical
    })
}

/// The client task: connect, serve, react to the close, repeat. Returns only
/// when the relay refuses the desktop for good or the identity is unusable.
pub(crate) async fn run(host: MobileHost, link: WebLink, identity: WebIdentity, timing: Timing) {
    let Ok(desktop_uuid) = uuid::Uuid::parse_str(&identity.desktop_id) else {
        link.set(WebState::Off, Some("The web identity is invalid".into()));
        return;
    };
    // The stored address is the full `.../relay/desktop/<id>` form the server
    // returned at pairing (an older install stored the bare host).
    let base = match desktop_api::base_url(&identity.relay_url, cfg!(debug_assertions)) {
        Ok(base) => base,
        Err(error) => {
            link.set(WebState::Off, Some(error));
            return;
        }
    };
    let url = match connect_url(&identity.relay_url, &base, &desktop_uuid) {
        Ok(url) => url,
        Err(error) => {
            link.set(WebState::Off, Some(error));
            return;
        }
    };
    let token = Zeroizing::new(identity.desktop_token.clone());
    let sync = GrantSync {
        host: host.clone(),
        link: link.clone(),
        base,
        token: Arc::new(token.clone()),
        generation: link.generation(),
    };
    // Our own copy of the desktop key, wiped when the client ends. snow keeps
    // further copies it does not wipe (see `SessionTable`).
    let static_private = Zeroizing::new(identity.static_private);
    let mut attempt = 0u32;
    let mut budget = Budget::new();
    loop {
        link.set(WebState::Connecting, None);
        let mut connected_for = Duration::ZERO;
        let end = match connect(&url, &token).await {
            Ok(socket) => {
                link.set(WebState::Connected, None);
                let since = Instant::now();
                let end = serve_socket(
                    socket,
                    &host,
                    &link,
                    &sync,
                    &static_private,
                    *desktop_uuid.as_bytes(),
                    &timing,
                )
                .await;
                connected_for = since.elapsed();
                end
            }
            Err(end) => end,
        };
        if connected_for >= timing.stable {
            attempt = 0;
            budget = Budget::new();
        }
        let wait = match react(end, &mut budget) {
            Step::Stop { state, error } => {
                link.set(state, Some(error));
                return;
            }
            Step::Immediate => {
                link.set(WebState::Offline, None);
                Duration::ZERO
            }
            Step::Backoff { reason } => {
                link.set(WebState::Offline, reason);
                let wait = jitter(backoff_ceiling(&timing, attempt));
                attempt = attempt.saturating_add(1);
                wait
            }
            Step::Penalty { reason } => {
                link.set(WebState::Offline, Some(reason));
                timing.penalty
            }
        };
        tokio::time::sleep(wait).await;
    }
}

pub(crate) type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub(crate) async fn connect(url: &str, token: &str) -> Result<Socket, End> {
    let mut request = url.into_client_request().map_err(|_| End::Lost)?;
    // The header text is wiped once the value is built. The `HeaderValue`'s
    // own bytes (and the request that carries them) are not wipeable.
    let header = Zeroizing::new(format!("Bearer {token}"));
    let mut bearer = HeaderValue::from_str(&header).map_err(|_| End::Lost)?;
    bearer.set_sensitive(true);
    request.headers_mut().insert(AUTHORIZATION, bearer);
    let config = WebSocketConfig::default()
        .max_message_size(Some(super::frame::MAX_FRAME_SIZE * 2))
        .max_frame_size(Some(super::frame::MAX_FRAME_SIZE * 2));
    match tokio::time::timeout(
        CONNECT_TIMEOUT,
        tokio_tungstenite::connect_async_with_config(request, Some(config), false),
    )
    .await
    {
        Ok(Ok((socket, _))) => Ok(socket),
        Ok(Err(WsError::Http(response))) => Err(handshake_end(response.status().as_u16())),
        _ => Err(End::Lost),
    }
}

/// How a refused WebSocket handshake ends the attempt: 401 is a revoked
/// token, 429 is the relay's `slow_down` (the same wait as close 4008), any
/// other status is a lost connection to retry with backoff.
pub(crate) fn handshake_end(status: u16) -> End {
    match status {
        401 => End::Unauthorized,
        429 => End::Closed(Some(4008)),
        _ => End::Lost,
    }
}

/// Fetches `GET /api/desktop/grants` and applies it, off the async workers.
/// One sync runs at a time; a request that arrives meanwhile repeats it.
#[derive(Clone)]
struct GrantSync {
    host: MobileHost,
    link: WebLink,
    base: String,
    token: Arc<Zeroizing<String>>,
    /// The link generation this client belongs to: a sync that finishes after
    /// an unpair or a restart applies nothing.
    generation: u64,
}

impl GrantSync {
    fn trigger(&self) {
        if !self.link.sync_gate().enter() {
            return;
        }
        let this = self.clone();
        tokio::task::spawn_blocking(move || loop {
            this.once();
            if !this.link.sync_gate().again_or_leave() {
                break;
            }
        });
    }

    fn once(&self) {
        self.once_peers();
        let seen = self.link.dropped_requests();
        let Ok((grants, unreadable)) = desktop_api::desktop_grants(&self.base, &self.token) else {
            return;
        };
        for (device_id, state, permission) in
            self.host
                .apply_server_grants_listed(&grants, &unreadable, self.generation, seen)
        {
            // Best effort: the next sync repeats what the server still lacks.
            let answer = desktop_api::report_grant_state(
                &self.base,
                &self.token,
                &device_id,
                state,
                permission,
                None,
            );
            // The server says the grant is gone or revoked: go round once
            // more, which drops the row it still has here.
            if answer == Ok(desktop_api::Reported::Gone) {
                self.link.sync_gate().enter();
            }
        }
    }
}

impl GrantSync {
    /// The desktop peers of this desktop (as an executor): the server's rows become the pending
    /// peers, and a row the server revoked loses its local row. Best effort, like the grants.
    fn once_peers(&self) {
        let Ok((peers, unreadable)) = desktop_api::desktop_peers(&self.base, &self.token) else {
            return;
        };
        for (peer_id, state, permission) in
            self.host
                .apply_server_peers(&peers, &unreadable, self.generation)
        {
            let answer = desktop_api::report_peer_state(
                &self.base,
                &self.token,
                &peer_id,
                state,
                permission,
            );
            if answer == Ok(desktop_api::Reported::Gone) {
                self.link.sync_gate().enter();
            }
        }
    }
}

async fn serve_socket(
    socket: Socket,
    host: &MobileHost,
    link: &WebLink,
    sync: &GrantSync,
    static_private: &Zeroizing<[u8; 32]>,
    desktop_id: [u8; 16],
    timing: &Timing,
) -> End {
    let (mut sink, mut stream) = socket.split();
    let directory_host = host.clone();
    let directory: Directory =
        Box::new(move |fingerprint, relay_id| directory_host.web_lookup_for(fingerprint, relay_id));
    let mut table = SessionTable::new(
        static_private.clone(),
        desktop_id,
        link.desktop_name(),
        env!("CARGO_PKG_VERSION"),
        directory,
    )
    .with_denied_requests({
        let link = link.clone();
        Box::new(move |device_id| link.denied_request(device_id))
    });
    let (out_tx, mut out_rx) = mpsc::channel::<Out>(256);
    let mut requests = Requests::new(host.clone(), out_tx);
    let mut commands = link.install_commands(sync.generation);
    // Every connect fetches the grants: the pending ones live in memory only.
    sync.trigger();
    let started = Instant::now();
    let now_ms = move || u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let mut ping = tokio::time::interval_at(started + timing.ping, timing.ping);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut tick = tokio::time::interval_at(started + timing.tick, timing.tick);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut frames: Vec<Frame> = Vec::new();
    let mut last_read = Instant::now();
    let end = loop {
        tokio::select! {
            // An inbound message that is ready wins over the deadline, so a
            // long outbound flush with pongs buffered is not taken for a
            // dead link.
            biased;
            message = stream.next() => match message {
                None | Some(Err(_)) => break End::Lost,
                Some(Ok(Message::Close(frame))) => {
                    break End::Closed(frame.map(|frame| u16::from(frame.code)));
                }
                Some(Ok(Message::Binary(bytes))) => {
                    last_read = Instant::now();
                    on_binary(&bytes, &mut table, &mut requests, link, sync, now_ms(), &mut frames);
                }
                // Text other than `pong`, and control frames, carry nothing
                // but they prove the relay is there.
                Some(Ok(_)) => last_read = Instant::now(),
            },
            // Nothing at all from the relay, not even a `pong`: the path is
            // dead (a sleeping laptop, a dropped NAT mapping).
            _ = tokio::time::sleep_until(last_read + timing.read_deadline) => break End::Lost,
            Some(out) = out_rx.recv() => {
                reply(&mut table, &mut requests, out, now_ms(), &mut frames);
            }
            Some(command) = commands.recv() => {
                if matches!(command, LinkCommand::SyncGrants) {
                    sync.trigger();
                } else {
                    run_command(command, host, link, &mut table, &mut requests, now_ms(), &mut frames);
                }
            }
            _ = ping.tick() => {
                if sink.send(Message::text("ping")).await.is_err() {
                    break End::Lost;
                }
            }
            _ = tick.tick() => {
                let actions = table.tick(now_ms());
                collect(actions, &mut requests, link, &mut frames);
            }
        }
        if flush(&mut sink, &mut frames).await.is_err() {
            break End::Lost;
        }
    };
    // The socket is gone: end every session without sending anything.
    let actions = table.close_all();
    collect(actions, &mut requests, link, &mut Vec::new());
    link.end_run(sync.generation);
    end
}

async fn flush<S>(sink: &mut S, frames: &mut Vec<Frame>) -> Result<(), ()>
where
    S: futures_util::Sink<Message> + Unpin,
{
    for frame in frames.drain(..) {
        let Ok(bytes) = frame.encode() else { continue };
        sink.send(Message::Binary(bytes.into()))
            .await
            .map_err(|_| ())?;
    }
    Ok(())
}

/// Turns the table's actions into frames to send and requests to serve.
fn collect(actions: Vec<Action>, requests: &mut Requests, link: &WebLink, frames: &mut Vec<Frame>) {
    for action in actions {
        match action {
            Action::Send(frame) => frames.push(frame),
            Action::Deliver {
                key,
                device,
                envelope,
                ..
            } if device.kind == DeviceKind::Peer => {
                // A peer desktop speaks only the `peer.*` methods, answered by the app.
                requests.deliver_peer(key, device, envelope);
            }
            Action::Deliver {
                key,
                peer,
                device,
                envelope,
            } => match presence::parse(&envelope) {
                // A presence report has no `rid` and gets no answer.
                Some(target) => {
                    if let Some(id) = device.server_device_id.as_deref() {
                        link.presence_set(key, id, target);
                    }
                }
                None => requests.deliver(key, peer, envelope),
            },
            Action::Closed { key } => {
                link.live_remove(&key);
                requests.closed(key);
            }
            // Settings lists the device as online while its session is open.
            Action::Pending { key, peer, .. } => link.live_insert(key, peer),
        }
    }
}

fn on_binary(
    bytes: &[u8],
    table: &mut SessionTable,
    requests: &mut Requests,
    link: &WebLink,
    sync: &GrantSync,
    now: u64,
    frames: &mut Vec<Frame>,
) {
    // A frame that does not decode is dropped.
    let Ok(frame) = Frame::decode(bytes) else {
        return;
    };
    let actions = match frame.kind {
        FrameType::Ctrl => control(&frame.body, table, sync),
        FrameType::Error => {
            relay_error(&frame.body);
            Vec::new()
        }
        _ => table.on_frame(frame, now),
    };
    collect(actions, requests, link, frames);
}

/// Relay control frames: a device left, or the grants changed.
fn control(body: &[u8], table: &mut SessionTable, sync: &GrantSync) -> Vec<Action> {
    let Ok(message) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    match message["t"].as_str() {
        Some("device") if message["event"] == "left" => message["id"]
            .as_str()
            .and_then(|id| uuid::Uuid::parse_str(id).ok())
            .map(|id| table.close_device(id.as_bytes()))
            .unwrap_or_default(),
        Some("grants") => {
            sync.trigger();
            Vec::new()
        }
        Some("peer") => peer_presence(&message, table, &sync.link),
        _ => Vec::new(),
    }
}

/// The relay's `{"t":"peer","id":<peer relay id>,"event":"joined"|"left"}` control event: a peer
/// desktop's socket joined the room or closed. It only marks the peer online or offline for
/// Settings (and ends the peer's sessions when it left, as a browser's `device` event does): it
/// is a presence hint, never an authorization. A malformed id or an unknown event changes
/// nothing.
fn peer_presence(message: &Value, table: &mut SessionTable, link: &WebLink) -> Vec<Action> {
    let Some(id) = message["id"]
        .as_str()
        .and_then(|id| uuid::Uuid::parse_str(id).ok())
    else {
        return Vec::new();
    };
    let relay_id = id.hyphenated().to_string();
    match message["event"].as_str() {
        Some("joined") => {
            link.peer_presence_set(&relay_id, true);
            Vec::new()
        }
        Some("left") => {
            link.peer_presence_set(&relay_id, false);
            table.close_device(id.as_bytes())
        }
        _ => Vec::new(),
    }
}

/// The ready peer sessions a push goes to: those of kind `Peer` whose row is still confirmed
/// right now (`current` looks the fingerprint up: the feature is on, the fingerprint is not
/// denied, the row exists), whose relay id matches the row, and, when `target` is given, whose
/// server peer id is `target`. The copy of the row stored at connect time is never trusted.
pub(crate) fn select_push_sessions(
    ready: Vec<(super::session::SessionKey, crate::mobile::host::Device)>,
    target: Option<&str>,
    current: impl Fn(&str) -> Lookup,
) -> Vec<(super::session::SessionKey, crate::mobile::host::Device)> {
    ready
        .into_iter()
        .filter_map(|(key, stored)| {
            let Lookup::Confirmed { device } = current(&stored.fingerprint) else {
                return None;
            };
            let relay_id = uuid::Uuid::from_bytes(key.device_id)
                .hyphenated()
                .to_string();
            let own = device.server_device_id.as_deref()?;
            let matches = device.kind == DeviceKind::Peer
                && own.eq_ignore_ascii_case(&relay_id)
                && target.is_none_or(|wanted| own.eq_ignore_ascii_case(wanted));
            matches.then_some((key, device))
        })
        .collect()
}

/// Writes the audit line of one push that was sent: the peer and the session or proposal id,
/// never the pushed values.
fn audit_push(device: &crate::mobile::host::Device, envelope: &Value) {
    use crate::mobile::audit::{self, PeerEvent, PeerSessionRecord};
    use crate::mobile::peer_wire::Push;
    let peer_id = device.server_device_id.as_deref().unwrap_or("");
    let (event, session_id, proposal_id) = match Push::from_envelope(envelope) {
        Some(Push::Status(status)) => (PeerEvent::PushStatus, Some(status.session_id), None),
        Some(Push::Notice(notice)) => (PeerEvent::PushNotice, None, Some(notice.proposal_id)),
        None => return,
    };
    audit::record_peer_session_event(&PeerSessionRecord {
        event,
        peer_id,
        fingerprint: &device.fingerprint,
        session_id,
        proposal_id: proposal_id.as_deref(),
        reason: None,
    });
}

/// Logs a relay ERROR frame by its code only.
fn relay_error(body: &[u8]) {
    let code = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| value["code"].as_str().map(str::to_owned));
    let known = code
        .as_deref()
        .and_then(|code| RELAY_ERROR_CODES.iter().find(|known| **known == code));
    crate::mobile::relay_log::log("relay error", known.copied().unwrap_or("unknown"));
}

fn reply(
    table: &mut SessionTable,
    requests: &mut Requests,
    out: Out,
    now: u64,
    frames: &mut Vec<Frame>,
) {
    // A watch ended for a frame that was too large sends nothing more.
    if requests.is_ended(out.key, &out.value["rid"]) {
        return;
    }
    match table.send(out.key, &out.value, now) {
        Ok(sent) => frames.extend(sent),
        Err(SendError::Encrypt) => {
            frames.push(SessionTable::bye_frame(out.key));
            requests.closed(out.key);
        }
        Err(SendError::TooLarge) => {
            let rid = out.value["rid"].clone();
            let error = json!({"rid": rid, "ok": false, "error": "Response too large"});
            if let Ok(sent) = table.send(out.key, &error, now) {
                frames.extend(sent);
            }
            // A watch whose frame cannot be sent ends: the frames only grow.
            // The error above tells the browser, which reopens with `from`.
            requests.cancel(out.key, &rid);
        }
        Err(SendError::UnknownSession | SendError::NotReady) => {}
    }
}

/// The `state` message of a confirmed session, as `SessionTable` sends it.
fn confirmed_state(device: &crate::mobile::host::Device, name: &str) -> Value {
    // A peer desktop speaks `PEER_METHODS`, not the browser's methods: it is offered none of
    // the browser capabilities (as `Sessions::state_message_with` does).
    let capabilities = if device.kind == DeviceKind::Peer {
        policy::peer_capabilities(device)
    } else {
        policy::device_capabilities(&policy::flags(), device)
    };
    json!({
        "type": "state",
        "state": "confirmed",
        "permission": desktop_api::permission_name(device.permission),
        "proto": PROTO,
        "capabilities": capabilities,
        "desktop": { "name": name, "version": env!("CARGO_PKG_VERSION") },
    })
}

/// [`confirmed_state`], with the denial of the device's last permission request.
fn current_state(device: &crate::mobile::host::Device, link: &WebLink) -> Value {
    let mut state = confirmed_state(device, &link.desktop_name());
    super::session::note_denied(&mut state, link.denied_request(&device.id));
    state
}

/// Ends every session of the relay devices behind `fingerprint` with a BYE,
/// after telling each ready one `state: revoked` so the browser shows "Access
/// revoked" and wipes its cache even when the server report is late.
fn close_fingerprint(
    fingerprint: &str,
    table: &mut SessionTable,
    requests: &mut Requests,
    link: &WebLink,
    now: u64,
    frames: &mut Vec<Frame>,
) {
    let revoked = json!({"type": "state", "state": "revoked"});
    for key in table.live_channels(fingerprint) {
        // A session that is not ready (pending) cannot carry it; it gets BYE only.
        if let Ok(sent) = table.send(key, &revoked, now) {
            frames.extend(sent);
        }
    }
    let mut devices: Vec<[u8; 16]> = table
        .live_channels(fingerprint)
        .iter()
        .map(|key| key.device_id)
        .collect();
    devices.dedup();
    for device in devices {
        let actions = table.close_device(&device);
        collect(actions, requests, link, frames);
    }
}

/// A desktop action on the live sessions (confirm, deny, revoke, resend).
fn run_command(
    command: LinkCommand,
    host: &MobileHost,
    link: &WebLink,
    table: &mut SessionTable,
    requests: &mut Requests,
    now: u64,
    frames: &mut Vec<Frame>,
) {
    match command {
        LinkCommand::Confirm {
            fingerprint,
            device,
        } => {
            // Only a session under the relay id the grant named becomes ready:
            // any other of this key is ended.
            let bound = device.server_device_id.clone().unwrap_or_default();
            for key in table.live_channels(&fingerprint) {
                link.live_remove(&key);
                let id = uuid::Uuid::from_bytes(key.device_id)
                    .hyphenated()
                    .to_string();
                let actions = if id.eq_ignore_ascii_case(&bound) {
                    table.confirm(key, (*device).clone(), now)
                } else {
                    table.close_device(&key.device_id)
                };
                collect(actions, requests, link, frames);
            }
        }
        LinkCommand::Deny { fingerprint } | LinkCommand::Revoke { fingerprint } => {
            host.terminals()
                .kill_fingerprint(&fingerprint, crate::mobile::terminal::Reason::Revoked);
            close_fingerprint(&fingerprint, table, requests, link, now, frames);
        }
        // Handled by the loop, which owns the grant sync.
        LinkCommand::SyncGrants => {}
        LinkCommand::PeerPush { peer_id, envelope } => {
            // Only a ready session of a peer that is still confirmed gets it; pending, revoked
            // and denied peers have none, and a send that fails is dropped (best effort).
            let targets =
                select_push_sessions(table.ready_peer_sessions(), peer_id.as_deref(), |fp| {
                    host.web_lookup(fp)
                });
            for (key, device) in targets {
                match table.send(key, &envelope, now) {
                    Ok(sent) => {
                        frames.extend(sent);
                        audit_push(&device, &envelope);
                    }
                    Err(SendError::Encrypt) => {
                        frames.push(SessionTable::bye_frame(key));
                        requests.closed(key);
                    }
                    Err(_) => {}
                }
            }
        }
        LinkCommand::ResendAll => {
            // The permission comes from the desktop's current row, as for
            // `Resend`, never from the copy stored when the tab connected.
            for (key, fingerprint) in table.ready_sessions() {
                let Lookup::Confirmed { device } = host.web_lookup(&fingerprint) else {
                    continue;
                };
                match table.send(key, &current_state(&device, link), now) {
                    Ok(sent) => frames.extend(sent),
                    Err(SendError::Encrypt) => {
                        frames.push(SessionTable::bye_frame(key));
                        requests.closed(key);
                    }
                    Err(_) => {}
                }
            }
        }
        LinkCommand::Resend { fingerprint } => {
            let Lookup::Confirmed { device } = host.web_lookup(&fingerprint) else {
                return;
            };
            let state = current_state(&device, link);
            for key in table.live_channels(&fingerprint) {
                match table.send(key, &state, now) {
                    Ok(sent) => frames.extend(sent),
                    Err(SendError::Encrypt) => {
                        frames.push(SessionTable::bye_frame(key));
                        requests.closed(key);
                    }
                    Err(_) => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod confirmed_state_tests {
    use super::*;
    use crate::mobile::host::Device;
    use crate::mobile::policy::Permission;

    fn device(kind: DeviceKind) -> Device {
        Device {
            id: "d-1".into(),
            name: "Device".into(),
            fingerprint: "fp".into(),
            push: None,
            kind,
            permission: Permission::Control,
            projects: None,
            monos: None,
            server_device_id: None,
            created_at: None,
            last_seen: None,
            accept_commands: true,
            read_sessions: false,
            accept_starts: false,
            accept_mono_create: false,
            created_monos: Vec::new(),
            accept_direct: false,
        }
    }

    #[test]
    fn a_confirmed_peer_state_lists_no_browser_capabilities() {
        let peer = confirmed_state(&device(DeviceKind::Peer), "Studio");
        assert_eq!(peer["capabilities"], json!([]));
        assert_eq!(peer["state"], "confirmed");
        // A browser device keeps its capabilities.
        let web = confirmed_state(&device(DeviceKind::Web), "Studio");
        assert_eq!(
            web["capabilities"],
            json!(policy::device_capabilities(
                &policy::flags(),
                &device(DeviceKind::Web)
            ))
        );
    }

    #[test]
    fn a_confirmed_peer_state_carries_read_sessions_only_with_the_grant() {
        let mut peer = device(DeviceKind::Peer);
        assert_eq!(confirmed_state(&peer, "Studio")["capabilities"], json!([]));
        peer.read_sessions = true;
        assert_eq!(
            confirmed_state(&peer, "Studio")["capabilities"],
            json!(["readSessions"])
        );
        // The grant on a browser row is not a browser capability.
        let mut web = device(DeviceKind::Web);
        web.read_sessions = true;
        assert!(!confirmed_state(&web, "Studio")["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "readSessions"));
    }

    // ---- Pushes and the peer control event ----

    use super::super::session::SessionKey;

    const PEER_A: [u8; 16] = [0xA1; 16];
    const PEER_B: [u8; 16] = [0xB2; 16];

    fn relay_id(id: [u8; 16]) -> String {
        uuid::Uuid::from_bytes(id).hyphenated().to_string()
    }

    fn peer_row(id: [u8; 16], fingerprint: &str) -> Device {
        let mut row = device(DeviceKind::Peer);
        row.fingerprint = fingerprint.into();
        row.server_device_id = Some(relay_id(id));
        row
    }

    fn key(id: [u8; 16]) -> SessionKey {
        SessionKey {
            device_id: id,
            channel: 0x8000,
        }
    }

    fn directory(rows: Vec<Device>) -> impl Fn(&str) -> Lookup {
        move |fingerprint| {
            rows.iter()
                .find(|row| row.fingerprint == fingerprint)
                .map_or(Lookup::Unknown, |device| Lookup::Confirmed {
                    device: device.clone(),
                })
        }
    }

    #[test]
    fn a_push_goes_to_every_confirmed_peer_or_to_the_named_one() {
        let a = peer_row(PEER_A, "fa");
        let b = peer_row(PEER_B, "fb");
        let ready = vec![(key(PEER_A), a.clone()), (key(PEER_B), b.clone())];
        let current = directory(vec![a, b]);
        let all = select_push_sessions(ready.clone(), None, &current);
        assert_eq!(all.len(), 2);
        let only_b = select_push_sessions(ready.clone(), Some(&relay_id(PEER_B)), &current);
        assert_eq!(only_b.len(), 1);
        assert_eq!(only_b[0].0, key(PEER_B));
        // The id match ignores case, as every peer id comparison does.
        let upper = relay_id(PEER_A).to_uppercase();
        assert_eq!(
            select_push_sessions(ready.clone(), Some(&upper), &current).len(),
            1
        );
        assert!(select_push_sessions(ready, Some("nobody"), &current).is_empty());
    }

    #[test]
    fn a_push_skips_a_peer_that_is_not_confirmed_now_or_is_not_a_peer() {
        let a = peer_row(PEER_A, "fa");
        let ready = vec![(key(PEER_A), a.clone())];
        // Revoked, denied or the feature off: the directory no longer knows it.
        assert!(select_push_sessions(ready.clone(), None, directory(vec![])).is_empty());
        // Pending only.
        let pending = |_: &str| Lookup::Pending {
            kind: DeviceKind::Peer,
            relay_id: relay_id(PEER_A),
        };
        assert!(select_push_sessions(ready.clone(), None, pending).is_empty());
        // The current row names another relay id than the session.
        let moved = peer_row(PEER_B, "fa");
        assert!(select_push_sessions(ready.clone(), None, directory(vec![moved])).is_empty());
        // A browser row, even stored as ready, never gets a push.
        let mut web = a.clone();
        web.kind = DeviceKind::Web;
        assert!(
            select_push_sessions(vec![(key(PEER_A), web.clone())], None, directory(vec![web]))
                .is_empty()
        );
        // A row with no relay id is not reachable.
        let mut anonymous = a;
        anonymous.server_device_id = None;
        assert!(select_push_sessions(ready, None, directory(vec![anonymous])).is_empty());
    }

    fn table() -> SessionTable {
        let (private, _) = super::super::noise::generate_static().unwrap();
        SessionTable::new(
            private,
            [9; 16],
            "Desk",
            "0",
            Box::new(|_, _| Lookup::Unknown),
        )
    }

    #[test]
    fn the_peer_control_event_marks_a_peer_online_and_offline() {
        let link = WebLink::default();
        let mut table = table();
        let mut changes = link.subscribe_peer_presence();
        let id = relay_id(PEER_A);
        let joined = json!({"t": "peer", "id": id, "event": "joined"});
        assert!(peer_presence(&joined, &mut table, &link).is_empty());
        assert_eq!(link.peers_online(), vec![id.clone()]);
        assert!(changes.has_changed().unwrap());
        changes.mark_changed();
        // The same event again changes nothing.
        let seen = *changes.borrow_and_update();
        peer_presence(&joined, &mut table, &link);
        assert_eq!(*changes.borrow(), seen);
        // An upper-case id is the same peer.
        let upper = json!({"t": "peer", "id": id.to_uppercase(), "event": "left"});
        peer_presence(&upper, &mut table, &link);
        assert!(link.peers_online().is_empty());
        assert!(*changes.borrow() > seen);
    }

    #[test]
    fn a_malformed_peer_control_event_changes_nothing() {
        let link = WebLink::default();
        let mut table = table();
        let id = relay_id(PEER_A);
        for message in [
            json!({"t": "peer"}),
            json!({"t": "peer", "id": 5, "event": "joined"}),
            json!({"t": "peer", "id": "not-a-uuid", "event": "joined"}),
            json!({"t": "peer", "id": id, "event": "wandered"}),
            json!({"t": "peer", "id": id}),
            json!({"t": "peer", "id": id, "event": 3}),
        ] {
            assert!(
                peer_presence(&message, &mut table, &link).is_empty(),
                "{message}"
            );
            assert!(link.peers_online().is_empty(), "{message}");
        }
        // A forgotten link has no joined peers.
        link.peer_presence_set(&id, true);
        link.live_clear();
        assert!(link.peers_online().is_empty());
    }
}
