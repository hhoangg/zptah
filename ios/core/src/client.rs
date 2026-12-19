//! The async driver of the link: one relay WebSocket per desktop, the Noise session on top, request and
//! watch bookkeeping, keepalive, and reconnects that follow the close-code table of web/protocol/vectors.json.

use crate::frame::{decode_frame, uuid_to_bytes};
use crate::session::{EndReason, Event, LinkSession, RequestFailure, SessionKeys};
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::collections::HashMap;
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
const TICK: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(30);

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
}

pub enum Command {
    Request {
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
        EndReason::Bye => {
            CloseAction::Stop("The desktop ended the link (this device may be revoked)")
        }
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
    Closed,
}

pub async fn run(
    config: Config,
    listener: std::sync::Arc<dyn Listener>,
    mut commands: mpsc::UnboundedReceiver<Command>,
) {
    let mut attempt = 0u32;
    let mut immediate_used = false;
    loop {
        listener.on_status(Status::Connecting);
        let (outcome, reached_ready) = run_once(&config, &*listener, &mut commands).await;
        if reached_ready {
            attempt = 0;
            immediate_used = false;
        }
        let action = match outcome {
            Outcome::Closed => return,
            Outcome::Ended(reason) => end_action(reason),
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
        if !wait_or_wake(wait, &mut commands).await {
            return;
        }
    }
}

/// Between connections: requests fail at once with `NotReady`. Returns false on Close.
async fn wait_or_wake(wait: Duration, commands: &mut mpsc::UnboundedReceiver<Command>) -> bool {
    let sleep = tokio::time::sleep(wait);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = &mut sleep => return true,
            command = commands.recv() => match command {
                None | Some(Command::Close) => return false,
                Some(Command::Wake) => return true,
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
    let socket =
        match tokio::time::timeout(OPEN_TIMEOUT, tokio_tungstenite::connect_async(request)).await {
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

    macro_rules! send_all {
        ($frames:expr) => {
            for frame in $frames {
                if sink.send(Message::Binary(frame.into())).await.is_err() {
                    break;
                }
            }
        };
    }

    let outcome = loop {
        tokio::select! {
            message = stream.next() => {
                let now = Instant::now();
                let bytes = match message {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Close(frame))) => break Outcome::RelayClosed(frame.map_or(1005, |f| u16::from(f.code))),
                    Some(Ok(_)) => continue, // text `pong`, pings
                    Some(Err(_)) | None => break Outcome::RelayClosed(1006),
                };
                let Ok(frame) = decode_frame(&bytes) else { continue };
                let output = session.on_frame(&frame, now);
                send_all!(output.frames);
                if let Some(reason) = dispatch(output.events, listener, &mut pending, &mut watches, &mut reached_ready, now) {
                    break Outcome::Ended(reason);
                }
            }
            command = commands.recv() => {
                let now = Instant::now();
                match command {
                    None | Some(Command::Close) => {
                        let output = session.close(EndReason::Closed, true);
                        send_all!(output.frames);
                        dispatch(output.events, listener, &mut pending, &mut watches, &mut reached_ready, now);
                        let _ = sink.send(Message::Close(Some(tokio_tungstenite::tungstenite::protocol::CloseFrame { code: CloseCode::Normal, reason: "".into() }))).await;
                        return (Outcome::Closed, reached_ready);
                    }
                    Some(Command::Request { method, params, reply }) => match session.request(&method, params, now) {
                        Ok((rid, frames)) => {
                            let timeout = Duration::from_millis(crate::methods::request_timeout_ms(&method));
                            pending.insert(rid, PendingRequest { deadline: now + timeout, reply });
                            send_all!(frames);
                        }
                        Err(failure) => drop(reply.send(Err(failure))),
                    },
                    Some(Command::Watch { method, params, reply }) => match session.request(&method, params, now) {
                        Ok((rid, frames)) => {
                            watches.insert(rid, WatchState { ack: Some((now + Duration::from_secs(35), reply)), last_seen: now });
                            send_all!(frames);
                        }
                        Err(failure) => drop(reply.send(Err(failure))),
                    },
                    Some(Command::StopWatch(rid)) => {
                        watches.remove(&rid);
                        send_all!(session.cancel_watch(rid, now));
                    }
                    Some(Command::Presence(target)) => {
                        send_all!(session.presence(target.as_ref().map(|(k, i)| (k.as_str(), i.as_str())), now));
                    }
                    Some(Command::Wake) => {
                        if sink.send(Message::Text("ping".into())).await.is_err() {
                            break Outcome::RelayClosed(1006);
                        }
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
                if !session.ready() && now.duration_since(started) > READY_TIMEOUT {
                    let output = session.close(EndReason::ProtocolError, true);
                    send_all!(output.frames);
                    dispatch(output.events, listener, &mut pending, &mut watches, &mut reached_ready, now);
                    break Outcome::ReadyTimeout;
                }
                let output = session.tick(now);
                send_all!(output.frames);
                if let Some(reason) = dispatch(output.events, listener, &mut pending, &mut watches, &mut reached_ready, now) {
                    break Outcome::Ended(reason);
                }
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
                    send_all!(session.cancel_watch(rid, now));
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
                    Some("revoked") => Status::Stopped {
                        reason: "revoked".into(),
                        message: "Access revoked on the desktop".into(),
                    },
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
