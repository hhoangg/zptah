//! Socket Mode envelopes: what the listener receives over the WebSocket.
//!
//! Every envelope with an `envelope_id` is acknowledged by sending `{"envelope_id": ...}` back,
//! whatever its content, or Slack retries it.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A message someone posted, as the listener routes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Incoming {
    pub channel: String,
    /// `im` for a direct message, `channel`, `group` or `mpim` otherwise (may be empty).
    #[serde(default)]
    pub channel_type: String,
    #[serde(default)]
    pub user: String,
    /// Set when a bot (ours or another) posted it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    pub text: String,
    pub ts: String,
    /// The thread the message is in; `None` for a top-level message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_ts: Option<String>,
}

impl Incoming {
    /// The key messages are deduplicated by: the same message arrives as `message` and as
    /// `app_mention`, and Slack retries an envelope it did not see acknowledged.
    pub fn key(&self) -> String {
        format!("{}:{}", self.channel, self.ts)
    }
    /// The thread this message belongs to: its `thread_ts`, or its own `ts` for a top-level one.
    pub fn thread(&self) -> &str {
        self.thread_ts.as_deref().unwrap_or(&self.ts)
    }
}

/// What an envelope means for the listener.
#[derive(Debug, PartialEq, Eq)]
pub enum Kind {
    /// The connection is ready.
    Hello,
    /// Slack is about to close the connection: reconnect.
    Disconnect(String),
    /// A message to route.
    Message(Incoming),
    /// Anything else (edits, deletions, other events): acknowledged and ignored.
    Other,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Envelope {
    pub envelope_id: Option<String>,
    pub kind: Kind,
}

impl Envelope {
    /// The acknowledgement to send back, if the envelope needs one.
    pub fn ack(&self) -> Option<String> {
        self.envelope_id
            .as_ref()
            .map(|id| serde_json::json!({ "envelope_id": id }).to_string())
    }
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// Message subtypes that carry a new message. Edits, deletions, joins and the like are not
/// routed. Bot posts (`bot_message`, any `bot_id`) are parsed so `State::route` can tell Dot (a
/// Slack app, whose posts carry a `bot_id`) from every other bot, which it drops.
fn routed_subtype(subtype: &str) -> bool {
    matches!(
        subtype,
        "" | "thread_broadcast" | "file_share" | "bot_message"
    )
}

/// Parses one WebSocket text frame. `None` when it is not JSON.
pub fn parse(frame: &str) -> Option<Envelope> {
    let value: Value = serde_json::from_str(frame).ok()?;
    let envelope_id = value
        .get("envelope_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let kind = match value.get("type").and_then(Value::as_str) {
        Some("hello") => Kind::Hello,
        Some("disconnect") => Kind::Disconnect(text(&value, "reason")),
        Some("events_api") => value
            .pointer("/payload/event")
            .and_then(message)
            .map_or(Kind::Other, Kind::Message),
        _ => Kind::Other,
    };
    Some(Envelope { envelope_id, kind })
}

fn message(event: &Value) -> Option<Incoming> {
    let kind = event.get("type")?.as_str()?;
    if !matches!(kind, "message" | "app_mention") {
        return None;
    }
    if !routed_subtype(event.get("subtype").and_then(Value::as_str).unwrap_or("")) {
        return None;
    }
    let ts = text(event, "ts");
    let channel = text(event, "channel");
    if ts.is_empty() || channel.is_empty() {
        return None;
    }
    Some(Incoming {
        channel,
        channel_type: text(event, "channel_type"),
        user: text(event, "user"),
        bot_id: event
            .get("bot_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
        text: text(event, "text"),
        ts,
        thread_ts: event
            .get("thread_ts")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

/// A message read with the API (`conversations.replies`), as the listener would have got it.
pub fn from_history(message: &Value, channel: &str, thread: &str) -> Option<Incoming> {
    if !routed_subtype(&text(message, "subtype")) {
        return None;
    }
    let ts = text(message, "ts");
    (!ts.is_empty()).then(|| Incoming {
        channel: channel.to_owned(),
        channel_type: String::new(),
        user: text(message, "user"),
        bot_id: message
            .get("bot_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
        text: text(message, "text"),
        ts,
        thread_ts: Some(thread.to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_and_disconnect() {
        let hello = parse(r#"{"type":"hello","num_connections":1}"#).unwrap();
        assert_eq!(hello.kind, Kind::Hello);
        assert_eq!(hello.ack(), None);
        let bye = parse(r#"{"type":"disconnect","reason":"refresh_requested"}"#).unwrap();
        assert_eq!(bye.kind, Kind::Disconnect("refresh_requested".into()));
        assert!(parse("not json").is_none());
    }

    #[test]
    fn a_thread_reply_is_a_message_and_is_acked() {
        let frame = r#"{"envelope_id":"env-1","type":"events_api","accepts_response_payload":false,
          "payload":{"event":{"type":"message","channel":"C1","channel_type":"channel","user":"U2",
          "text":"done","ts":"1700000000.000200","thread_ts":"1700000000.000100"}}}"#;
        let envelope = parse(frame).unwrap();
        assert_eq!(envelope.ack().unwrap(), r#"{"envelope_id":"env-1"}"#);
        let Kind::Message(msg) = envelope.kind else {
            panic!("not a message")
        };
        assert_eq!(msg.thread(), "1700000000.000100");
        assert_eq!(msg.key(), "C1:1700000000.000200");
        assert_eq!(msg.user, "U2");
        assert_eq!(msg.bot_id, None);
    }

    #[test]
    fn edits_and_other_events_are_acked_but_not_routed() {
        let edit = r#"{"envelope_id":"e2","type":"events_api","payload":{"event":{"type":"message",
          "subtype":"message_changed","channel":"C1","ts":"1.2"}}}"#;
        let envelope = parse(edit).unwrap();
        assert_eq!(envelope.kind, Kind::Other);
        assert!(envelope.ack().is_some());
        let reaction = r#"{"envelope_id":"e3","type":"events_api","payload":{"event":{"type":"reaction_added"}}}"#;
        assert_eq!(parse(reaction).unwrap().kind, Kind::Other);
        let slash = r#"{"envelope_id":"e4","type":"slash_commands","payload":{}}"#;
        assert_eq!(parse(slash).unwrap().kind, Kind::Other);
    }

    #[test]
    fn a_mention_and_a_bot_post_keep_their_ids_for_the_sender_check() {
        let frame = r#"{"envelope_id":"e5","type":"events_api","payload":{"event":{"type":"app_mention",
          "channel":"C1","user":"U3","text":"<@UBOT> hi","ts":"5.1"}}}"#;
        let Kind::Message(msg) = parse(frame).unwrap().kind else {
            panic!()
        };
        assert_eq!(msg.thread_ts, None);
        assert_eq!(msg.thread(), "5.1");
        // Kept with its bot_id: `State::route` drops it unless the user is Dot.
        let bot = r#"{"envelope_id":"e6","type":"events_api","payload":{"event":{"type":"message",
          "subtype":"bot_message","channel":"D1","channel_type":"im","bot_id":"B9","text":"x","ts":"6.1"}}}"#;
        let Kind::Message(msg) = parse(bot).unwrap().kind else {
            panic!()
        };
        assert_eq!(msg.bot_id.as_deref(), Some("B9"));
        assert_eq!(msg.user, "");
    }
}
