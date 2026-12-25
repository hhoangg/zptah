//! The core as a command-line process, for `ios/scripts/test-live.sh`: it drives the same `LinkClient` the app
//! uses, with JSON lines on stdin and stdout. An example, so it is never part of the library the app links.
//!
//! Commands carry an `id` and get one `{"id", "ok"}` or `{"id", "error", "code"}` line. Events have `event` and
//! `client`. Private keys stay in this process and the cookie is never printed. Only localhost servers are accepted.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use zptah_ios_core::client::Config;
use zptah_ios_core::ffi::{
    approval_can_allow, check_desktop_pin, generate_device_key, workspace_alerts, DeviceKey,
    LinkClient, LinkConfig, LinkError, LinkListener, LinkStatus, Transcript,
};

fn say(line: Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn text(command: &Value, key: &str) -> Result<String, String> {
    command[key]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{key} is missing"))
}

fn bytes(command: &Value, key: &str) -> Result<Vec<u8>, String> {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(text(command, key)?)
        .map_err(|e| format!("{key}: {e}"))
}

fn base64url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// Prints what the app's `LinkEvents` would get, and keeps the transcript of every watch like `ChatModel`.
struct Events {
    client: String,
    started: Instant,
    transcripts: Mutex<HashMap<u32, Arc<Transcript>>>,
}

impl Events {
    fn event(&self, name: &str, fields: Value) {
        let mut line = json!({
            "event": name,
            "client": self.client,
            "at": self.started.elapsed().as_millis() as u64,
        });
        for (key, value) in fields.as_object().into_iter().flatten() {
            line[key] = value.clone();
        }
        say(line);
    }
}

impl LinkListener for Events {
    fn on_status(&self, status: LinkStatus) {
        let fields = match status {
            LinkStatus::Connecting => json!({ "status": "connecting" }),
            LinkStatus::Pending => json!({ "status": "pending" }),
            LinkStatus::Confirmed { permission } => {
                json!({ "status": "confirmed", "permission": permission })
            }
            LinkStatus::Offline => json!({ "status": "offline" }),
            LinkStatus::Reconnecting { in_seconds } => {
                json!({ "status": "reconnecting", "inSeconds": in_seconds })
            }
            LinkStatus::NeedsLogin => json!({ "status": "needsLogin" }),
            LinkStatus::Stopped { reason, message } => {
                json!({ "status": "stopped", "reason": reason, "message": message })
            }
        };
        self.event("status", fields);
    }

    fn on_state(&self, state_json: String) {
        let state: Value = serde_json::from_str(&state_json).unwrap_or(Value::Null);
        self.event("state", json!({ "state": state }));
    }

    fn on_watch_frame(&self, rid: u32, frame_json: String) {
        let transcript = self
            .transcripts
            .lock()
            .unwrap()
            .entry(rid)
            .or_default()
            .clone();
        let parse = |text: String| serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
        let update = transcript.apply(frame_json.clone()).map(|update| {
            json!({
                "turns": parse(update.turns_json),
                "busy": update.busy,
                "older": update.older,
                "question": update.question_json.map(parse),
                "approvals": update.approvals_json.map(parse),
                "error": update.error,
            })
        });
        self.event(
            "frame",
            json!({ "rid": rid, "bytes": frame_json.len(), "frame": parse(frame_json), "update": update }),
        );
    }

    fn on_watch_closed(&self, rid: u32, error: Option<String>) {
        self.event("watchClosed", json!({ "rid": rid, "error": error }));
    }

    fn on_presence(&self, online: bool) {
        self.event("presence", json!({ "online": online }));
    }
}

fn answer(id: &Value, result: Result<Value, LinkError>) {
    match result {
        Ok(value) => say(json!({ "id": id, "ok": value })),
        Err(error) => {
            let code = match &error {
                LinkError::Desktop { code, .. } => code.clone(),
                other => Some(format!("{other:?}")),
            };
            say(json!({ "id": id, "error": error.to_string(), "code": code }));
        }
    }
}

#[derive(Default)]
struct Driver {
    keys: HashMap<String, DeviceKey>,
    clients: HashMap<String, Arc<LinkClient>>,
}

impl Driver {
    /// Runs one command. `None`: a task answers it later.
    fn run(&mut self, id: &Value, command: &Value) -> Result<Option<Value>, String> {
        let client = || -> Result<Arc<LinkClient>, String> {
            let name = text(command, "client")?;
            self.clients
                .get(&name)
                .cloned()
                .ok_or(format!("no client {name}"))
        };
        match text(command, "op")?.as_str() {
            "key" => {
                let key = generate_device_key();
                let shown = json!({ "publicKey": base64url(&key.public_key), "fingerprint": key.fingerprint });
                self.keys.insert(text(command, "key")?, key);
                Ok(Some(shown))
            }
            "pin" => {
                let pinned = match &command["pinned"] {
                    Value::Null => None,
                    _ => Some(bytes(command, "pinned")?),
                };
                let check = check_desktop_pin(
                    bytes(command, "publicKey")?,
                    text(command, "fingerprint")?,
                    pinned,
                );
                Ok(Some(json!(format!("{check:?}"))))
            }
            "canAllow" => Ok(Some(json!(approval_can_allow(
                command["approval"].to_string()
            )))),
            "alerts" => {
                let alerts =
                    workspace_alerts(command["previous"].to_string(), command["next"].to_string());
                let alerts: Vec<Value> = alerts
                    .into_iter()
                    .map(|a| json!({ "kind": format!("{:?}", a.kind), "target": a.target, "id": a.id }))
                    .collect();
                Ok(Some(json!(alerts)))
            }
            "connect" => {
                let base_url = text(command, "baseUrl")?;
                let host = url::Url::parse(&base_url)
                    .ok()
                    .and_then(|url| url.host_str().map(str::to_owned));
                if !matches!(host.as_deref(), Some("localhost" | "127.0.0.1")) {
                    return Err("this client only connects to localhost".into());
                }
                let name = text(command, "client")?;
                let key = self
                    .keys
                    .get(&text(command, "key")?)
                    .ok_or("no such device key")?;
                let config = LinkConfig {
                    base_url,
                    desktop_id: text(command, "desktopId")?,
                    device_id: text(command, "deviceId")?,
                    desktop_public_key: bytes(command, "desktopKey")?,
                    device_private_key: key.private_key.clone(),
                    device_name: "zptah on iPhone".into(),
                    user_agent: "zptah-ios/0.1 (live test)".into(),
                    session_cookie: text(command, "cookie")?,
                };
                let rekey_after = command["rekeyAfterMessages"].as_u64();
                let listener = Arc::new(Events {
                    client: name.clone(),
                    started: Instant::now(),
                    transcripts: Mutex::default(),
                });
                let link = match rekey_after {
                    None => LinkClient::connect(config, listener).map_err(|e| e.to_string())?,
                    Some(rekey_after_messages) => LinkClient::start(
                        Config {
                            base_url: config.base_url,
                            desktop_id: config.desktop_id,
                            device_id: config.device_id,
                            channel: 1,
                            desktop_public_key: config.desktop_public_key,
                            device_private_key: config.device_private_key.into(),
                            device_name: config.device_name,
                            user_agent: config.user_agent,
                            session_cookie: config.session_cookie.into(),
                            rekey_after_messages,
                        },
                        listener,
                    ),
                };
                if let Some(old) = self.clients.insert(name, link) {
                    old.close();
                }
                Ok(Some(Value::Null))
            }
            op @ ("request" | "watch") => {
                let (link, watch, id) = (client()?, op == "watch", id.clone());
                let (method, params) = (text(command, "method")?, command["params"].to_string());
                let command_id = command["commandId"].as_str().map(str::to_owned);
                tokio::spawn(async move {
                    let result = if watch {
                        link.watch(method, params).await.map(|rid| json!(rid))
                    } else {
                        link.request(method, params, command_id)
                            .await
                            .map(|text| serde_json::from_str(&text).unwrap_or(Value::Null))
                    };
                    answer(&id, result);
                });
                Ok(None)
            }
            "stopWatch" => {
                let rid = command["rid"].as_u64().ok_or("rid is missing")? as u32;
                client()?.stop_watch(rid);
                Ok(Some(Value::Null))
            }
            "presence" => {
                let field = |key: &str| command[key].as_str().map(str::to_owned);
                client()?.send_presence(field("kind"), field("target"));
                Ok(Some(Value::Null))
            }
            "wake" => {
                client()?.wake();
                Ok(Some(Value::Null))
            }
            "close" => {
                client()?.close();
                Ok(Some(Value::Null))
            }
            other => Err(format!("unknown op {other}")),
        }
    }
}

#[tokio::main]
async fn main() {
    let mut driver = Driver::default();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(command) = serde_json::from_str::<Value>(&line) else {
            say(json!({ "error": "not a JSON line" }));
            continue;
        };
        let id = command["id"].clone();
        match driver.run(&id, &command) {
            Ok(Some(value)) => say(json!({ "id": id, "ok": value })),
            Ok(None) => {}
            Err(error) => say(json!({ "id": id, "error": error, "code": "driver" })),
        }
    }
}
