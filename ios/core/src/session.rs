//! The device side of one link session, without I/O (web/app/src/link/session.ts). Frames go in, frames to
//! send and events come out; the async driver (client.rs) owns the socket and the timers. Keeping it pure lets
//! the whole handshake, request and watch flow run in Linux tests against a fake desktop.

use crate::channel::{SecureChannel, REKEY_AFTER, REKEY_AFTER_MESSAGES};
use crate::frame::{bytes_to_uuid, encode_frame, Frame, FrameType};
use crate::methods;
use crate::noise::{prologue, Initiator};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;
use zeroize::Zeroizing;

pub const PROTOCOL_VERSION: u64 = 1;
pub const ENVELOPE_VERSION: u64 = 1;
pub const MAX_COMMAND_ID_LENGTH: usize = 128;
const MAX_USER_AGENT: usize = 160;

/// Request ids are unique for the life of the app, not of one session: the Swift `WatchRouter` tells watches
/// apart by rid alone, and events of an ended session (or of a closed `LinkClient`) can still be in flight when
/// the next one opens its watches.
static NEXT_RID: AtomicU32 = AtomicU32::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// BYE from the desktop (it does not know this device or session, or the key is wrong). Not authenticated.
    Bye,
    /// The desktop said `state: revoked`, encrypted.
    Revoked,
    DecryptFailed,
    ProtocolError,
    /// The desktop speaks a newer protocol: update the app.
    UnsupportedProto,
    /// The desktop speaks an older protocol: update zptah on the desktop.
    DesktopProtoOlder,
    RelayError,
    Closed,
}

impl EndReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bye => "bye",
            Self::Revoked => "revoked",
            Self::DecryptFailed => "decrypt_failed",
            Self::ProtocolError => "protocol_error",
            Self::UnsupportedProto => "unsupported_proto",
            Self::DesktopProtoOlder => "desktop_proto_older",
            Self::RelayError => "relay_error",
            Self::Closed => "closed",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RequestFailure {
    /// `{ok: false, error, code?, retryAfter?}` from the desktop.
    Desktop {
        message: String,
        code: Option<String>,
        retry_after: Option<u64>,
    },
    NotReady,
    SessionEnded,
    TooLarge,
    InvalidFrame,
    MethodNotAllowed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Every `state` message (the first one marks the session ready).
    State(Value),
    Response {
        rid: u32,
        result: Result<Value, RequestFailure>,
    },
    WatchAck {
        rid: u32,
    },
    WatchHeartbeat {
        rid: u32,
    },
    WatchFrame {
        rid: u32,
        frame: Value,
    },
    /// The desktop ended a watch with an error, or sent a frame that is not an object.
    WatchClosed {
        rid: u32,
        error: RequestFailure,
    },
    Presence {
        online: bool,
    },
    RelayError {
        code: String,
    },
    Ended(EndReason),
}

#[derive(Default, Debug)]
pub struct Output {
    /// Encoded frames to send, in order.
    pub frames: Vec<Vec<u8>>,
    pub events: Vec<Event>,
}

pub struct SessionKeys {
    pub desktop_id: [u8; 16],
    pub device_id: [u8; 16],
    pub channel: u16,
    pub desktop_public_key: Vec<u8>,
    /// Zeroed when the handshake ends.
    pub device_private_key: Zeroizing<Vec<u8>>,
}

pub struct LinkSession {
    device_id: [u8; 16],
    channel: u16,
    handshake: Option<Initiator>,
    crypto: Option<SecureChannel>,
    rekey_after_messages: u64,
    state: Value,
    ready: bool,
    ended: bool,
    /// rid -> method (requests).
    pending: HashMap<u32, String>,
    /// rid -> acked.
    watches: HashMap<u32, bool>,
}

fn random_id() -> String {
    let bytes: [u8; 16] = rand::random();
    hex::encode(bytes)
}

impl LinkSession {
    /// Builds the session and the HS1 frame. `device_name` and `user_agent` go encrypted in HS1 (untrusted text on the desktop).
    pub fn start(
        keys: SessionKeys,
        device_name: &str,
        user_agent: &str,
    ) -> Result<(Self, Vec<u8>), EndReason> {
        let prologue = prologue(&keys.desktop_id, &keys.device_id, keys.channel);
        let mut handshake = Initiator::new(
            &prologue,
            &keys.device_private_key,
            &keys.desktop_public_key,
        )
        .map_err(|_| EndReason::ProtocolError)?;
        drop(keys.device_private_key);
        let ua: String = user_agent.chars().take(MAX_USER_AGENT).collect();
        let payload = serde_json::to_vec(&json!({ "name": device_name, "ua": ua })).expect("json");
        let hs1 = handshake
            .write_hs1(&payload)
            .map_err(|_| EndReason::ProtocolError)?;
        let frame = encode_frame(FrameType::Hs1, keys.channel, &keys.device_id, &hs1)
            .map_err(|_| EndReason::ProtocolError)?;
        let session = Self {
            device_id: keys.device_id,
            channel: keys.channel,
            handshake: Some(handshake),
            crypto: None,
            rekey_after_messages: REKEY_AFTER_MESSAGES,
            state: json!({ "type": "state", "state": "pending" }),
            ready: false,
            ended: false,
            pending: HashMap::new(),
            watches: HashMap::new(),
        };
        Ok((session, frame))
    }

    /// Rekeys after this many messages instead of `REKEY_AFTER_MESSAGES`; call it before the handshake ends.
    pub fn rekey_after(&mut self, messages: u64) {
        self.rekey_after_messages = messages;
    }

    pub fn device_id(&self) -> String {
        bytes_to_uuid(&self.device_id)
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn ended(&self) -> bool {
        self.ended
    }

    pub fn state(&self) -> &Value {
        &self.state
    }

    pub fn confirmed(&self) -> bool {
        !self.ended && self.state.get("state").and_then(Value::as_str) == Some("confirmed")
    }

    pub fn has_watch(&self, rid: u32) -> bool {
        self.watches.contains_key(&rid)
    }

    fn allocate_rid(&mut self) -> u32 {
        loop {
            let rid = NEXT_RID.fetch_add(1, Ordering::Relaxed);
            if !self.pending.contains_key(&rid) && !self.watches.contains_key(&rid) {
                return rid;
            }
        }
    }

    /// Sends a request (or opens a watch for a watch method). Returns the rid and the frames to send.
    pub fn request(
        &mut self,
        method: &str,
        params: Value,
        now: Instant,
    ) -> Result<(u32, Vec<Vec<u8>>), RequestFailure> {
        self.request_as(None, method, params, now)
    }

    /// `request` under a command id of the caller. The desktop runs one id once and answers a repeat from its
    /// receipts, so a retry after a lost reply must carry the id of the first try. `None` makes a new one.
    pub fn request_as(
        &mut self,
        id: Option<String>,
        method: &str,
        params: Value,
        now: Instant,
    ) -> Result<(u32, Vec<Vec<u8>>), RequestFailure> {
        if self.ended {
            return Err(RequestFailure::SessionEnded);
        }
        if !methods::is_allowed(method) {
            return Err(RequestFailure::MethodNotAllowed);
        }
        if !self.confirmed() || self.crypto.is_none() {
            return Err(RequestFailure::NotReady);
        }
        if !params.is_object() {
            return Err(RequestFailure::InvalidFrame);
        }
        let watch = methods::is_watch(method);
        let rid = self.allocate_rid();
        let id = id.unwrap_or_else(random_id);
        if id.is_empty() || id.len() > MAX_COMMAND_ID_LENGTH {
            return Err(RequestFailure::InvalidFrame);
        }
        let mut envelope = json!({ "version": ENVELOPE_VERSION, "rid": rid, "id": id, "method": method, "params": params });
        if watch {
            envelope["watch"] = Value::Bool(true);
        }
        let frames = self
            .seal(&serde_json::to_vec(&envelope).expect("json"), now)
            .map_err(|_| RequestFailure::TooLarge)?;
        if watch {
            self.watches.insert(rid, false);
        } else {
            self.pending.insert(rid, method.to_owned());
        }
        Ok((rid, frames))
    }

    /// Forgets a request that timed out (a late answer is dropped).
    pub fn forget(&mut self, rid: u32) {
        self.pending.remove(&rid);
    }

    /// Stops a watch and returns the `cancel` frames to send.
    pub fn cancel_watch(&mut self, rid: u32, now: Instant) -> Vec<Vec<u8>> {
        if self.watches.remove(&rid).is_none() || self.ended {
            return Vec::new();
        }
        self.seal(
            &serde_json::to_vec(&json!({ "rid": rid, "cancel": true })).expect("json"),
            now,
        )
        .unwrap_or_default()
    }

    /// `{t: "presence", version, target}`: what the app shows, so the desktop skips a push for it. Fire and forget.
    pub fn presence(&mut self, target: Option<(&str, &str)>, now: Instant) -> Vec<Vec<u8>> {
        if !self.confirmed() {
            return Vec::new();
        }
        let target = match target {
            Some((kind, id))
                if (kind == "session" || kind == "mono") && !id.is_empty() && id.len() <= 256 =>
            {
                json!({ "kind": kind, "id": id })
            }
            _ => Value::Null,
        };
        self.seal(
            &serde_json::to_vec(
                &json!({ "t": "presence", "version": ENVELOPE_VERSION, "target": target }),
            )
            .expect("json"),
            now,
        )
        .unwrap_or_default()
    }

    fn seal(&mut self, bytes: &[u8], now: Instant) -> Result<Vec<Vec<u8>>, ()> {
        let crypto = self.crypto.as_mut().ok_or(())?;
        let bodies = crypto.seal(bytes, now).map_err(|_| ())?;
        bodies
            .iter()
            .map(|body| {
                encode_frame(FrameType::Transport, self.channel, &self.device_id, body)
                    .map_err(|_| ())
            })
            .collect()
    }

    /// Ends the session: BYE to the desktop unless the relay is gone.
    pub fn close(&mut self, reason: EndReason, send_bye: bool) -> Output {
        let mut out = Output::default();
        self.finish(reason, send_bye, &mut out);
        out
    }

    fn finish(&mut self, reason: EndReason, send_bye: bool, out: &mut Output) {
        if self.ended {
            return;
        }
        self.ended = true;
        if send_bye {
            if let Ok(frame) = encode_frame(FrameType::Bye, self.channel, &self.device_id, &[]) {
                out.frames.push(frame);
            }
        }
        self.handshake = None;
        self.crypto = None;
        for rid in self.pending.drain().map(|(rid, _)| rid).collect::<Vec<_>>() {
            out.events.push(Event::Response {
                rid,
                result: Err(RequestFailure::SessionEnded),
            });
        }
        for rid in self.watches.drain().map(|(rid, _)| rid).collect::<Vec<_>>() {
            out.events.push(Event::WatchClosed {
                rid,
                error: RequestFailure::SessionEnded,
            });
        }
        out.events.push(Event::Ended(reason));
    }

    /// Checks the reassembly timeout; call every few seconds.
    pub fn tick(&mut self, now: Instant) -> Output {
        let mut out = Output::default();
        if let Some(crypto) = &self.crypto {
            if crypto.check_timeouts(now).is_err() {
                self.finish(EndReason::ProtocolError, true, &mut out);
            }
        }
        out
    }

    pub fn on_frame(&mut self, frame: &Frame, now: Instant) -> Output {
        let mut out = Output::default();
        if self.ended {
            return out;
        }
        if frame.kind == FrameType::Ctrl {
            if let Ok(value) = serde_json::from_slice::<Value>(&frame.body) {
                if value.get("t").and_then(Value::as_str) == Some("presence") {
                    if let Some(desktop) = value.get("desktop").and_then(Value::as_str) {
                        out.events.push(Event::Presence {
                            online: desktop == "online",
                        });
                    }
                }
            }
            return out;
        }
        if frame.channel != self.channel {
            return out;
        }
        match frame.kind {
            FrameType::Error => {
                let code = serde_json::from_slice::<Value>(&frame.body)
                    .ok()
                    .and_then(|v| v.get("code")?.as_str().map(str::to_owned));
                if let Some(code) = code {
                    out.events.push(Event::RelayError { code });
                    if !self.ready {
                        self.finish(EndReason::RelayError, true, &mut out);
                    }
                }
            }
            FrameType::Bye => self.finish(EndReason::Bye, false, &mut out),
            FrameType::Hs2 => self.on_hs2(&frame.body, now, &mut out),
            FrameType::Transport => self.on_transport(&frame.body, now, &mut out),
            _ => {}
        }
        out
    }

    fn on_hs2(&mut self, body: &[u8], now: Instant, out: &mut Output) {
        if self.crypto.is_some() {
            return;
        }
        let Some(mut handshake) = self.handshake.take() else {
            return;
        };
        let Ok(payload) = handshake.read_hs2(body) else {
            return self.finish(EndReason::ProtocolError, true, out);
        };
        let proto = serde_json::from_slice::<Value>(&payload)
            .ok()
            .and_then(|v| v.get("proto")?.as_u64());
        match proto {
            Some(p) if p > PROTOCOL_VERSION => {
                return self.finish(EndReason::UnsupportedProto, true, out)
            }
            Some(p) if (1..PROTOCOL_VERSION).contains(&p) => {
                return self.finish(EndReason::DesktopProtoOlder, true, out)
            }
            Some(PROTOCOL_VERSION) => {}
            _ => return self.finish(EndReason::ProtocolError, true, out),
        }
        match handshake.into_transport() {
            Ok(transport) => {
                self.crypto = Some(SecureChannel::with_schedule(
                    transport,
                    now,
                    self.rekey_after_messages,
                    REKEY_AFTER,
                ))
            }
            Err(_) => self.finish(EndReason::ProtocolError, true, out),
        }
    }

    fn on_transport(&mut self, body: &[u8], now: Instant, out: &mut Output) {
        let Some(crypto) = self.crypto.as_mut() else {
            return;
        };
        let message = match crypto.open(body, now) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return,
            Err(crate::channel::ChannelError::Noise(_)) => {
                return self.finish(EndReason::DecryptFailed, true, out)
            }
            Err(_) => return self.finish(EndReason::ProtocolError, true, out),
        };
        let Ok(message) = serde_json::from_slice::<Value>(&message) else {
            return self.finish(EndReason::ProtocolError, true, out);
        };
        if message.get("type").and_then(Value::as_str) == Some("state") {
            return self.on_state(message, out);
        }
        self.on_response(message, out);
    }

    fn on_state(&mut self, message: Value, out: &mut Output) {
        let valid = matches!(
            message.get("state").and_then(Value::as_str),
            Some("pending" | "confirmed" | "revoked")
        );
        if !valid {
            return self.finish(EndReason::ProtocolError, true, out);
        }
        if message
            .get("proto")
            .and_then(Value::as_u64)
            .is_some_and(|p| p > PROTOCOL_VERSION)
        {
            return self.finish(EndReason::UnsupportedProto, true, out);
        }
        self.state = message.clone();
        self.ready = true;
        let revoked = message["state"] == "revoked";
        out.events.push(Event::State(message));
        if revoked {
            self.finish(EndReason::Revoked, false, out);
        }
    }

    fn on_response(&mut self, response: Value, out: &mut Output) {
        let Some(rid) = response
            .get("rid")
            .and_then(Value::as_u64)
            .and_then(|r| u32::try_from(r).ok())
        else {
            return self.finish(EndReason::ProtocolError, true, out);
        };
        let ok = response.get("ok").and_then(Value::as_bool);
        let failure = || RequestFailure::Desktop {
            message: response
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("The desktop refused the request")
                .to_owned(),
            code: response
                .get("code")
                .and_then(Value::as_str)
                .map(str::to_owned),
            retry_after: response.get("retryAfter").and_then(Value::as_u64),
        };
        if let Some(acked) = self.watches.get_mut(&rid) {
            match ok {
                Some(false) => {
                    self.watches.remove(&rid);
                    out.events.push(Event::WatchClosed {
                        rid,
                        error: failure(),
                    });
                }
                Some(true) if response.get("watching") == Some(&Value::Bool(true)) => {
                    if !*acked {
                        *acked = true;
                        out.events.push(Event::WatchAck { rid });
                    }
                }
                Some(true) if !*acked => {}
                Some(true) if response.get("heartbeat") == Some(&Value::Bool(true)) => {
                    out.events.push(Event::WatchHeartbeat { rid })
                }
                Some(true) => match response.get("result") {
                    Some(frame) if frame.is_object() => out.events.push(Event::WatchFrame {
                        rid,
                        frame: frame.clone(),
                    }),
                    _ => {
                        self.watches.remove(&rid);
                        out.events.push(Event::WatchClosed {
                            rid,
                            error: RequestFailure::InvalidFrame,
                        });
                    }
                },
                None => {}
            }
            return;
        }
        if self.pending.remove(&rid).is_none() {
            return; // late answer to a timed-out request
        }
        let result = match (ok, response.get("result")) {
            (Some(false), _) => Err(failure()),
            (Some(true), Some(result)) => Ok(result.clone()),
            _ => Err(RequestFailure::InvalidFrame),
        };
        out.events.push(Event::Response { rid, result });
    }
}
