//! The async driver of the link: one relay WebSocket per desktop, the Noise session on top, request and
//! watch bookkeeping, keepalive, and reconnects that follow the close-code table of web/protocol/vectors.json.

use crate::frame::{decode_frame, uuid_to_bytes};
use crate::session::{EndReason, Event, LinkSession, Output, RequestFailure, SessionKeys};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use zeroize::Zeroizing;

pub const PING_INTERVAL: Duration = Duration::from_secs(30);
pub const READY_TIMEOUT: Duration = Duration::from_secs(30);
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(30);
pub const DEAD_AFTER: Duration = Duration::from_secs(75);
/// A wake pings the relay and gives the pong this long: a socket the OS or a network change killed still looks open.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// Waits before the reconnects after a BYE that came before any `state`. A desktop that has not heard of a new grant
/// yet answers like that (`REFUSED_RETRY_DELAYS_MS` of web/app/src/features/desktops/useLazyGrant.ts).
pub const REFUSED_RETRIES: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
];
const TICK: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(30);

/// Send pace: 90 % of the relay's device quota (`ROOM_QUOTAS.deviceRate` of web/protocol/src/limits.ts: 1 MiB/s,
/// 40 messages/s, burst 100), as `SEND_PACE` of web/app/src/link/relay.ts. The relay drops frames over the quota
/// without saying so and closes with 4008 after three drops.
pub const PACE_BYTES_PER_SECOND: f64 = (1024 * 1024 * 9 / 10) as f64;
pub const PACE_MESSAGES_PER_SECOND: f64 = 36.0;
pub const PACE_BURST: f64 = 90.0;

/// A refilling budget, the client twin of the Worker's `TokenBucket`.
struct Budget {
    tokens: f64,
    last: Instant,
    capacity: f64,
    per_second: f64,
}

impl Budget {
    fn new(capacity: f64, per_second: f64, now: Instant) -> Self {
        Self {
            tokens: capacity,
            last: now,
            capacity,
            per_second,
        }
    }

    /// How long until `cost` tokens are there.
    fn wait(&mut self, cost: f64, now: Instant) -> Duration {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.per_second).min(self.capacity);
        self.last = self.last.max(now);
        Duration::from_secs_f64(((cost - self.tokens) / self.per_second).max(0.0))
    }
}

/// Binary frames waiting for their turn on the socket. Order is kept: transport frames carry Noise nonces.
pub(crate) struct Pacer {
    queue: VecDeque<Vec<u8>>,
    queued_bytes: usize,
    bytes: Budget,
    messages: Budget,
}

impl Pacer {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            queue: VecDeque::new(),
            queued_bytes: 0,
            bytes: Budget::new(PACE_BYTES_PER_SECOND, PACE_BYTES_PER_SECOND, now),
            messages: Budget::new(PACE_BURST, PACE_MESSAGES_PER_SECOND, now),
        }
    }

    pub(crate) fn push(&mut self, frames: Vec<Vec<u8>>) {
        for frame in frames {
            self.queued_bytes += frame.len();
            self.queue.push_back(frame);
        }
    }

    /// The next frame if it may go out now; else how long to wait (`None`: nothing is queued).
    pub(crate) fn pop(&mut self, now: Instant) -> Result<Vec<u8>, Option<Duration>> {
        let cost = self.queue.front().ok_or(None)?.len() as f64;
        let wait = self.bytes.wait(cost, now).max(self.messages.wait(1.0, now));
        if !wait.is_zero() {
            return Err(Some(wait.max(Duration::from_millis(1))));
        }
        let frame = self.queue.pop_front().ok_or(None)?;
        self.queued_bytes -= frame.len();
        self.bytes.tokens -= cost;
        self.messages.tokens -= 1.0;
        Ok(frame)
    }

    /// The time pacing adds to a request behind everything queued, for its timeout (`paceDelayMs` of relay.ts).
    pub(crate) fn delay(&self) -> Duration {
        Duration::from_secs_f64((self.queued_bytes as f64 / PACE_BYTES_PER_SECOND - 1.0).max(0.0))
    }
}

/// What the link is doing, for the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    /// The device waits for "Confirm this device" on the desktop.
    Pending,
    Confirmed {
        permission: String,
    },
    Offline,
    Reconnecting {
        in_seconds: u32,
    },
    /// The cookie session is gone: sign in again.
    NeedsLogin,
    /// No retry: revoked, refused, or a version mismatch. `message` is for the user.
    Stopped {
        reason: String,
        message: String,
    },
}

pub trait Listener: Send + Sync {
    fn on_status(&self, status: Status);
    fn on_state(&self, state: Value);
    fn on_watch_frame(&self, rid: u32, frame: Value);
    fn on_watch_closed(&self, rid: u32, error: Option<RequestFailure>);
    /// Relay CTRL `presence`: is the desktop connected to the relay.
    fn on_presence(&self, online: bool);
}

#[derive(Clone)]
pub struct Config {
    /// `https://host` of the Worker (also the WebSocket origin and the `Origin` header).
    pub base_url: String,
    pub desktop_id: String,
    pub device_id: String,
    pub channel: u16,
    pub desktop_public_key: Vec<u8>,
    pub device_private_key: Zeroizing<Vec<u8>>,
    pub device_name: String,
    pub user_agent: String,
    /// The `__Host-mc_session` cookie value.
    pub session_cookie: Zeroizing<String>,
    /// `REKEY_AFTER_MESSAGES`; the live test lowers it to see the desktop follow.
    pub rekey_after_messages: u64,
}

pub enum Command {
    Request {
        /// The command id of an earlier try, to repeat it; `None` for a new one.
        id: Option<String>,
        method: String,
        params: Value,
        reply: oneshot::Sender<Result<Value, RequestFailure>>,
    },
    Watch {
        method: String,
        params: Value,
        reply: oneshot::Sender<Result<u32, RequestFailure>>,
    },
    StopWatch(u32),
    Presence(Option<(String, String)>),
    /// Reconnect now if waiting (the app came to the foreground or the network came back).
    Wake,
    Close,
}

/// `wss://HOST/relay/device/:desktopId?device=<deviceId>`; `ws://` only for localhost.
pub fn relay_url(base_url: &str, desktop_id: &str, device_id: &str) -> Result<String, String> {
    let base = url::Url::parse(base_url).map_err(|e| e.to_string())?;
    let host = base.host_str().ok_or("the base URL has no host")?;
    let local = host == "localhost" || host == "127.0.0.1";
    let scheme = match base.scheme() {
        "https" => "wss",
        "http" if local => "ws",
        _ => return Err("the base URL must be https".into()),
    };
    let port = base.port().map(|p| format!(":{p}")).unwrap_or_default();
    uuid_to_bytes(desktop_id).map_err(|_| "bad desktop id")?;
    uuid_to_bytes(device_id).map_err(|_| "bad device id")?;
    Ok(format!(
        "{scheme}://{host}{port}/relay/device/{desktop_id}?device={device_id}"
    ))
}

/// The `Origin` the Worker expects (`RP_ORIGIN`): scheme, host and port of the base URL.
pub fn origin_of(base_url: &str) -> Result<String, String> {
    let base = url::Url::parse(base_url).map_err(|e| e.to_string())?;
    Ok(base.origin().ascii_serialization())
}

/// What to do after the relay closed (vectors.json `close[].device.action`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseAction {
    Backoff,
    Immediate,
    Wait60,
    Login,
    Stop(&'static str),
}

pub fn close_action(code: u16) -> CloseAction {
    match code {
        1001 | 4009 | 4012 => CloseAction::Immediate,
        1008 => CloseAction::Stop("Connection refused"),
        1009 => CloseAction::Stop("Connection error"),
        4001 => CloseAction::Login,
        4003 => CloseAction::Stop("Access revoked"),
        4008 | 4010 => CloseAction::Wait60,
        4011 => CloseAction::Stop("Account blocked"),
        _ => CloseAction::Backoff,
    }
}

/// What to do after a session ended for `reason`.
pub fn end_action(reason: EndReason) -> CloseAction {
    match reason {
        // Before any `state`, `run` first tries again (`REFUSED_RETRIES`). After it, the desktop restarted.
        EndReason::Bye => CloseAction::Stop("The desktop refused this device (it may be revoked)"),
        EndReason::Revoked => CloseAction::Stop("Access revoked on the desktop"),
        EndReason::UnsupportedProto => {
            CloseAction::Stop("Update the zptah app: the desktop is newer")
        }
        EndReason::DesktopProtoOlder => CloseAction::Stop("Update zptah on your desktop"),
        EndReason::Closed => CloseAction::Stop("Closed"),
        EndReason::DecryptFailed | EndReason::ProtocolError => CloseAction::Immediate,
        EndReason::RelayError => CloseAction::Backoff,
    }
}

/// Exponential backoff from 1 s to 30 s with up to 20% jitter.
pub fn backoff(attempt: u32) -> Duration {
    let base = Duration::from_secs(1u64 << attempt.min(5)).min(MAX_BACKOFF);
    let jitter = rand::random::<f64>() * 0.2;
    base.mul_f64(1.0 + jitter)
        .min(MAX_BACKOFF + MAX_BACKOFF / 5)
}

struct PendingRequest {
    deadline: Instant,
    reply: oneshot::Sender<Result<Value, RequestFailure>>,
}

struct WatchState {
    ack: Option<(Instant, oneshot::Sender<Result<u32, RequestFailure>>)>,
    last_seen: Instant,
}

enum Outcome {
    Ended(EndReason),
    RelayClosed(u16),
    Refused(u16),
    Unreachable,
    ReadyTimeout,
    /// The desktop joined the relay again: it starts without sessions, so this one is dead.
    DesktopRejoined,
    /// The socket looks open but nothing comes back.
    Silent,
    Closed,
}

pub async fn run(
    config: Config,
    listener: std::sync::Arc<dyn Listener>,
    mut commands: mpsc::UnboundedReceiver<Command>,
) {
    let mut attempt = 0u32;
    let mut immediate_used = false;
    let mut refusals = REFUSED_RETRIES.iter();
    loop {
        listener.on_status(Status::Connecting);
        let (outcome, reached_ready) = run_once(&config, &*listener, &mut commands).await;
        if reached_ready {
            attempt = 0;
            immediate_used = false;
            refusals = REFUSED_RETRIES.iter();
        }
        let mut refused_wait = None;
        let action = match outcome {
            Outcome::Closed => return,
            Outcome::Ended(EndReason::Bye) if reached_ready => CloseAction::Backoff,
            Outcome::Ended(EndReason::Bye) => {
                refused_wait = refusals.next().copied();
                end_action(EndReason::Bye)
            }
            Outcome::Ended(reason) => end_action(reason),
            Outcome::DesktopRejoined | Outcome::Silent => CloseAction::Immediate,
            Outcome::RelayClosed(code) => close_action(code),
            Outcome::Refused(401) => CloseAction::Login,
            Outcome::Refused(403) => CloseAction::Stop(
                "The relay refused this device (no grant for this desktop, or revoked)",
            ),
            Outcome::Refused(404) => CloseAction::Stop("This desktop is not in your account"),
            Outcome::Refused(_) | Outcome::Unreachable | Outcome::ReadyTimeout => {
                CloseAction::Backoff
            }
        };
        let wait = match action {
            CloseAction::Stop(_) if refused_wait.is_some() => refused_wait.unwrap_or_default(),
            CloseAction::Login => {
                listener.on_status(Status::NeedsLogin);
                return drain_until_close(&mut commands).await;
            }
            CloseAction::Stop(message) => {
                let reason = match outcome {
                    Outcome::Ended(r) => r.as_str().to_owned(),
                    Outcome::RelayClosed(code) | Outcome::Refused(code) => code.to_string(),
                    _ => "stopped".to_owned(),
                };
                listener.on_status(Status::Stopped {
                    reason,
                    message: message.to_owned(),
                });
                return drain_until_close(&mut commands).await;
            }
            CloseAction::Immediate if !immediate_used => {
                immediate_used = true;
                Duration::ZERO
            }
            CloseAction::Wait60 => Duration::from_secs(60),
            CloseAction::Immediate | CloseAction::Backoff => {
                attempt += 1;
                backoff(attempt)
            }
        };
        if matches!(outcome, Outcome::Unreachable | Outcome::Refused(_)) {
            listener.on_status(Status::Offline);
        }
        listener.on_status(Status::Reconnecting {
            in_seconds: wait.as_secs() as u32,
        });
        // The relay asked for this pause, so coming back to the app does not cut it short.
        let wakes = !matches!(action, CloseAction::Wait60);
        if !wait_or_wake(wait, wakes, &mut commands).await {
            return;
        }
    }
}

/// Between connections: requests fail at once with `NotReady`. Returns false on Close.
pub(crate) async fn wait_or_wake(
    wait: Duration,
    wakes: bool,
    commands: &mut mpsc::UnboundedReceiver<Command>,
) -> bool {
    let sleep = tokio::time::sleep(wait);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = &mut sleep => return true,
            command = commands.recv() => match command {
                None | Some(Command::Close) => return false,
                Some(Command::Wake) if wakes => return true,
                Some(command) => refuse(command, RequestFailure::NotReady),
            },
        }
    }
}

async fn drain_until_close(commands: &mut mpsc::UnboundedReceiver<Command>) {
    while let Some(command) = commands.recv().await {
        if matches!(command, Command::Close) {
            return;
        }
        refuse(command, RequestFailure::SessionEnded);
    }
}

fn refuse(command: Command, failure: RequestFailure) {
    match command {
        Command::Request { reply, .. } => drop(reply.send(Err(failure))),
        Command::Watch { reply, .. } => drop(reply.send(Err(failure))),
        _ => {}
    }
}

async fn run_once(
    config: &Config,
    listener: &dyn Listener,
    commands: &mut mpsc::UnboundedReceiver<Command>,
) -> (Outcome, bool) {
    let Ok(url) = relay_url(&config.base_url, &config.desktop_id, &config.device_id) else {
        return (Outcome::Refused(400), false);
    };
    let Ok(mut request) = url.into_client_request() else {
        return (Outcome::Refused(400), false);
    };
    let headers = request.headers_mut();
    let (Ok(origin), Ok(cookie), Ok(agent)) = (
        HeaderValue::from_str(&origin_of(&config.base_url).unwrap_or_default()),
        HeaderValue::from_str(&format!(
            "__Host-mc_session={}",
            config.session_cookie.as_str()
        )),
        HeaderValue::from_str(&config.user_agent),
    ) else {
        return (Outcome::Refused(400), false);
    };
    headers.insert("Origin", origin);
    headers.insert("Cookie", cookie);
    headers.insert("User-Agent", agent);
    let opening = tokio::time::timeout(OPEN_TIMEOUT, tokio_tungstenite::connect_async(request));
    tokio::pin!(opening);
    // Opening can take `OPEN_TIMEOUT`: a Close in between must not wait for it, or report how it went.
    let opened = loop {
        tokio::select! {
            biased;
            command = commands.recv() => match command {
                None | Some(Command::Close) => return (Outcome::Closed, false),
                Some(command) => refuse(command, RequestFailure::NotReady),
            },
            opened = &mut opening => break opened,
        }
    };
    let socket = match opened {
        Ok(Ok((socket, _))) => socket,
        Ok(Err(WsError::Http(response))) => {
            return (Outcome::Refused(response.status().as_u16()), false)
        }
        _ => return (Outcome::Unreachable, false),
    };
    let (mut sink, mut stream) = socket.split();

    let keys = SessionKeys {
        desktop_id: uuid_to_bytes(&config.desktop_id).expect("checked by relay_url"),
        device_id: uuid_to_bytes(&config.device_id).expect("checked by relay_url"),
        channel: config.channel,
        desktop_public_key: config.desktop_public_key.clone(),
        device_private_key: config.device_private_key.clone(),
    };
    let (mut session, hs1) = match LinkSession::start(keys, &config.device_name, &config.user_agent)
    {
        Ok(started) => started,
        Err(reason) => return (Outcome::Ended(reason), false),
    };
    session.rekey_after(config.rekey_after_messages);
    if sink.send(Message::Binary(hs1.into())).await.is_err() {
        return (Outcome::Unreachable, false);
    }

    let started = Instant::now();
    let mut pending: HashMap<u32, PendingRequest> = HashMap::new();
    let mut watches: HashMap<u32, WatchState> = HashMap::new();
    let mut ping =
        tokio::time::interval_at(tokio::time::Instant::now() + PING_INTERVAL, PING_INTERVAL);
    let mut tick = tokio::time::interval(TICK);
    let mut reached_ready = false;
    let mut pacer = Pacer::new(Instant::now());
    let mut last_heard = started;
    let mut probe: Option<tokio::time::Instant> = None;
    let mut desktop_joined = false;

    // Skips the pacer: only for the frames that end the session (BYE).
    macro_rules! send_now {
        ($frames:expr) => {
            for frame in $frames {
                if sink.send(Message::Binary(frame.into())).await.is_err() {
                    break;
                }
            }
        };
    }

    let outcome = 'link: loop {
        let pace = loop {
            match pacer.pop(Instant::now()) {
                Ok(frame) => {
                    if sink.send(Message::Binary(frame.into())).await.is_err() {
                        break 'link Outcome::RelayClosed(1006);
                    }
                }
                Err(wait) => break wait,
            }
        };
        tokio::select! {
            _ = tokio::time::sleep(pace.unwrap_or_default()), if pace.is_some() => {}
            _ = tokio::time::sleep_until(probe.unwrap_or_else(tokio::time::Instant::now)), if probe.is_some() => {
                break Outcome::Silent;
            }
            message = stream.next() => {
                let now = Instant::now();
                last_heard = now;
                probe = None;
                let bytes = match message {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Close(frame))) => break Outcome::RelayClosed(frame.map_or(1005, |f| u16::from(f.code))),
                    Some(Ok(_)) => continue, // text `pong`, pings
                    Some(Err(_)) | None => break Outcome::RelayClosed(1006),
                };
                let Ok(frame) = decode_frame(&bytes) else { continue };
                let Output { frames, events } = session.on_frame(&frame, now);
                // The relay sends the presence once at the join, then only when the desktop leaves or joins.
                let presence = events.iter().find_map(|event| match event {
                    Event::Presence { online } => Some(*online),
                    _ => None,
                });
                if let Some(reason) = dispatch(events, listener, &mut pending, &mut watches, &mut reached_ready, now) {
                    send_now!(frames);
                    break Outcome::Ended(reason);
                }
                pacer.push(frames);
                if let Some(online) = presence {
                    if online && desktop_joined {
                        break Outcome::DesktopRejoined;
                    }
                    desktop_joined = true;
                }
            }
            command = commands.recv() => {
                let now = Instant::now();
                match command {
                    None | Some(Command::Close) => {
                        let output = session.close(EndReason::Closed, true);
                        send_now!(output.frames);
                        dispatch(output.events, listener, &mut pending, &mut watches, &mut reached_ready, now);
                        let _ = sink.send(Message::Close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame { code: CloseCode::Normal, reason: "".into() }))).await;
                        return (Outcome::Closed, reached_ready);
                    }
                    Some(Command::Request { id, method, params, reply }) => match session.request_as(id, &method, params, now) {
                        Ok((rid, frames)) => {
                            let timeout = Duration::from_millis(crate::methods::request_timeout_ms(&method));
                            pacer.push(frames);
                            pending.insert(rid, PendingRequest { deadline: now + timeout + pacer.delay(), reply });
                        }
                        Err(failure) => drop(reply.send(Err(failure))),
                    },
                    Some(Command::Watch { method, params, reply }) => match session.request(&method, params, now) {
                        Ok((rid, frames)) => {
                            pacer.push(frames);
                            watches.insert(rid, WatchState { ack: Some((now + Duration::from_secs(35) + pacer.delay(), reply)), last_seen: now });
                        }
                        Err(failure) => drop(reply.send(Err(failure))),
                    },
                    Some(Command::StopWatch(rid)) => {
                        watches.remove(&rid);
                        pacer.push(session.cancel_watch(rid, now));
                    }
                    Some(Command::Presence(target)) => {
                        pacer.push(session.presence(target.as_ref().map(|(k, i)| (k.as_str(), i.as_str())), now));
                    }
                    Some(Command::Wake) => {
                        if sink.send(Message::Text("ping".into())).await.is_err() {
                            break Outcome::RelayClosed(1006);
                        }
                        probe.get_or_insert(tokio::time::Instant::now() + PROBE_TIMEOUT);
                    }
                }
            }
            _ = ping.tick() => {
                if sink.send(Message::Text("ping".into())).await.is_err() {
                    break Outcome::RelayClosed(1006);
                }
            }
            _ = tick.tick() => {
                let now = Instant::now();
                // Every ping is answered, so this much silence means the socket is dead.
                if now.duration_since(last_heard) > DEAD_AFTER {
                    break Outcome::Silent;
                }
                if !session.ready() && now.duration_since(started) > READY_TIMEOUT {
                    let output = session.close(EndReason::ProtocolError, true);
                    send_now!(output.frames);
                    dispatch(output.events, listener, &mut pending, &mut watches, &mut reached_ready, now);
                    break Outcome::ReadyTimeout;
                }
                let Output { frames, events } = session.tick(now);
                if let Some(reason) = dispatch(events, listener, &mut pending, &mut watches, &mut reached_ready, now) {
                    send_now!(frames);
                    break Outcome::Ended(reason);
                }
                pacer.push(frames);
                for rid in pending.iter().filter(|(_, p)| p.deadline <= now).map(|(rid, _)| *rid).collect::<Vec<_>>() {
                    session.forget(rid);
                    if let Some(p) = pending.remove(&rid) {
                        let _ = p.reply.send(Err(RequestFailure::Desktop { message: "The desktop did not answer in time".into(), code: Some("timeout".into()), retry_after: None }));
                    }
                }
                let expired: Vec<u32> = watches
                    .iter()
                    .filter(|(_, w)| w.ack.as_ref().map_or(now.duration_since(w.last_seen) > DEAD_AFTER, |(deadline, _)| *deadline <= now))
                    .map(|(rid, _)| *rid)
                    .collect();
                for rid in expired {
                    pacer.push(session.cancel_watch(rid, now));
                    if let Some(w) = watches.remove(&rid) {
                        match w.ack {
                            Some((_, reply)) => drop(reply.send(Err(RequestFailure::Desktop { message: "The desktop did not answer in time".into(), code: Some("timeout".into()), retry_after: None }))),
                            None => listener.on_watch_closed(rid, Some(RequestFailure::Desktop { message: "The live view went quiet".into(), code: Some("dead".into()), retry_after: None })),
                        }
                    }
                }
            }
        }
    };
    // The session is over: fail what is left so callers never hang.
    for (_, p) in pending.drain() {
        let _ = p.reply.send(Err(RequestFailure::SessionEnded));
    }
    for (rid, w) in watches.drain() {
        match w.ack {
            Some((_, reply)) => drop(reply.send(Err(RequestFailure::SessionEnded))),
            None => listener.on_watch_closed(rid, Some(RequestFailure::SessionEnded)),
        }
    }
    (outcome, reached_ready)
}

/// Routes session events; returns the end reason when the session ended.
fn dispatch(
    events: Vec<Event>,
    listener: &dyn Listener,
    pending: &mut HashMap<u32, PendingRequest>,
    watches: &mut HashMap<u32, WatchState>,
    reached_ready: &mut bool,
    now: Instant,
) -> Option<EndReason> {
    let mut ended = None;
    for event in events {
        match event {
            Event::State(state) => {
                *reached_ready = true;
                let status = match state.get("state").and_then(Value::as_str) {
                    Some("confirmed") => Status::Confirmed {
                        permission: state
                            .get("permission")
                            .and_then(Value::as_str)
                            .unwrap_or("read")
                            .to_owned(),
                    },
                    // The session ends with it, and `run` reports that.
                    Some("revoked") => {
                        listener.on_state(state);
                        continue;
                    }
                    _ => Status::Pending,
                };
                listener.on_state(state);
                listener.on_status(status);
            }
            Event::Response { rid, result } => {
                if let Some(p) = pending.remove(&rid) {
                    let _ = p.reply.send(result);
                }
            }
            Event::WatchAck { rid } => {
                if let Some(w) = watches.get_mut(&rid) {
                    w.last_seen = now;
                    if let Some((_, reply)) = w.ack.take() {
                        let _ = reply.send(Ok(rid));
                    }
                }
            }
            Event::WatchHeartbeat { rid } => {
                if let Some(w) = watches.get_mut(&rid) {
                    w.last_seen = now;
                }
            }
            Event::WatchFrame { rid, frame } => {
                if let Some(w) = watches.get_mut(&rid) {
                    w.last_seen = now;
                    listener.on_watch_frame(rid, frame);
                }
            }
            Event::WatchClosed { rid, error } => {
                if let Some(w) = watches.remove(&rid) {
                    match w.ack {
                        Some((_, reply)) => drop(reply.send(Err(error))),
                        None => listener.on_watch_closed(rid, Some(error)),
                    }
                }
            }
            Event::Presence { online } => listener.on_presence(online),
            Event::RelayError { .. } => {}
            Event::Ended(reason) => ended = Some(reason),
        }
    }
    ended
}
