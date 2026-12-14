//! The pure decisions of a main channel's life: which rows a turn produced, what status it ended
//! in, whether a new message must wait, how a chat row is built or updated, which events are
//! diverted away from the hidden main row, and how seeds and read results are worded.
//!
//! Everything here works on plain data (rows, strings, flags) and a clock value passed in, so an
//! app layer (the Threads Mono now, the Chief later) keeps only the adapter code that needs its own
//! state, views and the thread-op writer.
use super::{clip, TEXT_MAX_BYTES, TITLE_MAX_CHARS};
use crate::mono::threads::{
    MonoThread, RootBody, RouteEvent, ThreadSource, ThreadStatus, CHAT_REPLY_MAX_CHARS,
};
use crate::transcript::Row;
use serde_json::{json, Map, Value};

/// The tool rows of a main turn: those after the `start` rows the conversation had when it began.
pub fn main_tool_rows(rows: &[Row], start: usize) -> u32 {
    let from = start.min(rows.len());
    rows[from..]
        .iter()
        .filter(|row| row.role == "tool" && !is_compaction_row(row))
        .count() as u32
}

/// Whether a tool row is a context compaction: the provider's own housekeeping, not a call of
/// the agent, so it must not push the agent towards a thread.
pub fn is_compaction_row(row: &Row) -> bool {
    row.text.contains("contextCompaction")
        && serde_json::from_str::<crate::tool::ToolCall>(&row.text)
            .is_ok_and(|tool| tool.is_compaction())
}

/// The answer of a turn: the assistant's prose after the first `start` rows (tool rows left out),
/// cut at [`CHAT_REPLY_MAX_CHARS`].
pub fn turn_reply(rows: &[Row], start: usize) -> String {
    let from = start.min(rows.len());
    crate::response::prose(&rows[from..])
        .chars()
        .take(CHAT_REPLY_MAX_CHARS)
        .collect()
}

/// The status a finished main turn leaves its chat row in. A usage limit wins; a stopped turn is
/// the user's own choice, keeps what was said and is not a failure.
pub fn turn_status(limited: bool, ok: bool, stopped: bool) -> ThreadStatus {
    if limited {
        ThreadStatus::Limit
    } else if ok || stopped {
        ThreadStatus::Done
    } else {
        ThreadStatus::Failed
    }
}

/// The status a chat row shows while its turn runs: a question, a usage limit, or `Running`.
pub fn observed_status(needs_approval: bool, limited: bool) -> ThreadStatus {
    if needs_approval {
        ThreadStatus::NeedsInput
    } else if limited {
        ThreadStatus::Limit
    } else {
        ThreadStatus::Running
    }
}

/// Whether a chat row in `status` is dropped from the unsettled rows once its turn ended. A failed
/// or limited row stays: it is retried or dismissed from there.
pub fn settles_on(status: ThreadStatus) -> bool {
    status == ThreadStatus::Done
}

/// Whether an outbox message holds back the messages behind it. A failed message waits for Retry or
/// Dismiss and holds nothing back, and an internal one (the app's own words) is no chat message.
pub fn holds_queue(internal: bool, errored: bool) -> bool {
    !internal && !errored
}

/// Whether a new top-level message must wait for its turn: an earlier message still waits in the
/// outbox (`waiting`, see [`holds_queue`]) or a turn is running or about to run (`busy`). A
/// message never steers a running turn.
pub fn queued_behind(waiting: bool, busy: bool) -> bool {
    waiting || busy
}

/// The chat row of one message of the channel: `Quiet` and queued while it waits, `Running`
/// otherwise. `chat` is its id (see [`super::threads::chat_id_of`]); `message` is the outbox
/// message that carries it.
pub fn chat_row(
    mono: &str,
    chat: &str,
    message: &str,
    text: &str,
    attachments: &[String],
    queued: bool,
    now_ms: u64,
) -> MonoThread {
    let mut row = MonoThread::new_chat_with(mono, text, queued, attachments.to_vec(), now_ms);
    row.id = chat.to_owned();
    row.source_ref = Some(message.to_owned());
    row
}

/// The chat row made again for a turn whose row is missing, so its answer is never dropped: not
/// queued, in `status`.
pub fn recovered_chat_row(
    mono: &str,
    chat: &str,
    message: &str,
    text: &str,
    attachments: &[String],
    status: ThreadStatus,
    now_ms: u64,
) -> MonoThread {
    let mut row = chat_row(mono, chat, message, text, attachments, false, now_ms);
    row.status = status;
    row
}

/// `row` moved to `status` with `edit` applied to its body, stamped at `now_ms`. The caller moves
/// the counts from `row.status` to `status`.
pub fn updated_chat_row(
    row: &MonoThread,
    status: ThreadStatus,
    edit: impl FnOnce(&mut RootBody),
    now_ms: u64,
) -> MonoThread {
    let mut row = row.clone();
    let mut body = row
        .root_body
        .as_deref()
        .map(RootBody::parse)
        .unwrap_or_else(|| RootBody {
            text: row.root_excerpt.clone(),
            ..RootBody::default()
        });
    edit(&mut body);
    row.reply_count = u64::from(body.reply.is_some());
    row.root_body = Some(body.to_json());
    row.status = status;
    row.last_activity_at = now_ms;
    row
}

/// The outbox message of a chat row the user may retry or dismiss: it is a chat row that failed or
/// hit a usage limit. The message is the row's `source_ref`, else the one in its id.
pub fn settle_message(row: &MonoThread, chat: &str) -> Option<String> {
    if row.source != ThreadSource::Chat
        || !matches!(row.status, ThreadStatus::Failed | ThreadStatus::Limit)
    {
        return None;
    }
    row.source_ref
        .clone()
        .or_else(|| chat.strip_prefix("chat-").map(str::to_owned))
}

/// The outbox message that carries a retried row: the original while it is still in the outbox
/// (`in_outbox`), else `fresh`, a new id the text is sent again under.
pub fn retry_carrier(in_outbox: bool, message: String, fresh: String) -> String {
    if in_outbox {
        message
    } else {
        fresh
    }
}

/// An event that names the hidden main row is made to name no thread. The main transcript is no
/// page of the channel, so what lands in it (a card, a quiet result, a report, a reply from another
/// Mono) is never seen: such an event goes where an event with no thread goes, a new root thread.
/// `is_main` says whether a thread id is the main row of the event's Mono.
pub fn divert_main(event: RouteEvent, is_main: impl Fn(&str) -> bool) -> RouteEvent {
    let main = |thread: &Option<String>| thread.as_deref().is_some_and(&is_main);
    match event {
        RouteEvent::Completion { thread } if main(&thread) => {
            RouteEvent::Completion { thread: None }
        }
        RouteEvent::NeedsInput { thread } if main(&thread) => {
            RouteEvent::NeedsInput { thread: None }
        }
        RouteEvent::Card { thread } if main(&thread) => RouteEvent::Card { thread: None },
        RouteEvent::Remote { thread } if main(&thread) => RouteEvent::Remote { thread: None },
        RouteEvent::PeerReply { reply_thread } if main(&reply_thread) => {
            RouteEvent::PeerReply { reply_thread: None }
        }
        other => other,
    }
}

/// The title of a thread made for work the main session started: `title` on one line, or
/// "Delegated work" when empty, cut at [`TITLE_MAX_CHARS`].
pub fn launch_title(title: &str) -> String {
    let flat = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let flat = if flat.is_empty() {
        "Delegated work".to_owned()
    } else {
        flat
    };
    flat.chars().take(TITLE_MAX_CHARS).collect()
}

/// The first instruction of a thread made for work a main session started: the `user`'s message of
/// this turn (when there is one), then `request` (the `title` when empty), cut at
/// [`TEXT_MAX_BYTES`].
pub fn launch_seed(user: Option<&str>, title: &str, request: &str) -> String {
    let mut seed = String::new();
    if let Some(user) = user.filter(|text| !text.trim().is_empty()) {
        seed.push_str(&format!("The user wrote in the channel:\n{user}\n\n"));
    }
    let request = if request.trim().is_empty() {
        title
    } else {
        request.trim()
    };
    seed.push_str(&format!(
        "The main session started this work for it:\n{request}\n\nDo not start this work yourself. Its report arrives in this thread. Follow up on it here."
    ));
    let mut cut = String::new();
    for ch in seed.chars() {
        if cut.len() + ch.len_utf8() > TEXT_MAX_BYTES {
            break;
        }
        cut.push(ch);
    }
    cut
}

/// Whether the work an app call of a main session starts reports back later (so it reports into
/// the turn's thread): `sessions.start` unless it is a draft, and `sessions.send` only when asked,
/// both overridden by `notifyOnComplete`.
pub fn reports_back(action: &str, input: &Value) -> bool {
    let notify = input.get("notifyOnComplete").and_then(Value::as_bool);
    match action {
        "sessions.start" => {
            notify.unwrap_or_else(|| !input.get("draft").and_then(Value::as_bool).unwrap_or(false))
        }
        "sessions.send" => notify.unwrap_or(false),
        _ => false,
    }
}

/// `value` with what a main session's call returns besides its result: the `thread` its work
/// reports to and the `nudge`. A value that is not an object is kept as `result`.
pub fn decorate_result(value: Value, thread: Option<String>, nudge: Option<&str>) -> Value {
    if nudge.is_none() && thread.is_none() {
        return value;
    }
    let mut object = match value {
        Value::Object(object) => object,
        other => {
            let mut object = Map::new();
            object.insert("result".into(), other);
            object
        }
    };
    if let Some(thread) = thread {
        object.insert(
            "thread".into(),
            json!({
                "id": thread,
                "note": "Its report arrives in this thread, never in the channel.",
            }),
        );
    }
    if let Some(nudge) = nudge {
        object.insert("nudge".into(), nudge.into());
    }
    Value::Object(object)
}

/// What `threads.read` shows of a chat row of the channel: the user's text and the answer.
pub fn chat_read_text(row: &MonoThread) -> String {
    let body = row
        .root_body
        .as_deref()
        .map(RootBody::parse)
        .unwrap_or_default();
    let mut text = format!("User: {}", row.root_excerpt);
    if let Some(reply) = body.reply {
        text.push_str(&format!("\n\nAssistant: {reply}"));
    }
    text
}

/// What `threads.read` shows of a thread session: user, `System` (a prompt the app sent) and
/// assistant text only, an assistant message that arrived in pieces joined.
pub fn transcript_read_text(rows: &[Row]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for item in rows {
        let label = match item.role.as_str() {
            "user" => "User",
            "mono-system" => "System",
            "assistant" => "Assistant",
            _ => continue,
        };
        if item.text.trim().is_empty() {
            continue;
        }
        // An assistant message arrives in pieces: only its first starts a new part.
        match parts.last_mut() {
            Some(last)
                if item.role == "assistant" && !item.first && last.starts_with("Assistant: ") =>
            {
                last.push_str(&item.text)
            }
            _ => parts.push(format!("{label}: {}", item.text.trim_start())),
        }
    }
    parts.join("\n\n")
}

/// What `threads.read` shows of a thread that has no session: its root text.
pub fn root_read_text(row: &MonoThread) -> String {
    match row.root_body.as_deref().map(RootBody::parse) {
        Some(body) => body.text,
        None => row.root_excerpt.clone(),
    }
}

/// The end of `text`, at most `max_chars` characters, with an ellipsis in front when cut. The flag
/// says whether it was cut.
pub fn tail_chars(text: String, max_chars: usize) -> (String, bool) {
    let total = text.chars().count();
    if total <= max_chars {
        return (text, false);
    }
    let tail: String = text.chars().skip(total - max_chars).collect();
    (format!("\u{2026}{tail}"), true)
}

/// The title `threads.read` reports for a thread row.
pub fn read_title(row: &MonoThread) -> String {
    clip(&row.root_excerpt, TITLE_MAX_CHARS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::{ToolCall, ToolState};

    fn tool(name: &str) -> Row {
        let mut call = ToolCall::new("t", name);
        call.state = ToolState::Completed;
        Row {
            role: "tool".into(),
            text: serde_json::to_string(&call).unwrap(),
            first: true,
            sent_at: None,
        }
    }
    fn say(role: &str, text: &str, first: bool) -> Row {
        Row {
            role: role.into(),
            text: text.into(),
            first,
            sent_at: None,
        }
    }

    #[test]
    fn a_context_compaction_row_is_not_a_tool_call() {
        let rows = vec![tool("Bash"), tool("contextCompaction"), tool("Read")];
        assert_eq!(main_tool_rows(&rows, 0), 2);
        assert_eq!(main_tool_rows(&rows, 2), 1);
        assert_eq!(main_tool_rows(&rows, 99), 0);
    }

    #[test]
    fn the_reply_is_the_prose_after_the_start_row_and_is_cut() {
        let rows = vec![
            say("assistant", "old", true),
            say("user", "q", true),
            say("assistant", "new", true),
        ];
        assert_eq!(turn_reply(&rows, 2), "new");
        assert_eq!(turn_reply(&rows, 99), "");
        let long = vec![say(
            "assistant",
            &"x".repeat(CHAT_REPLY_MAX_CHARS + 5),
            true,
        )];
        assert_eq!(turn_reply(&long, 0).chars().count(), CHAT_REPLY_MAX_CHARS);
    }

    #[test]
    fn a_turn_ends_in_the_status_of_its_outcome() {
        assert_eq!(turn_status(true, true, false), ThreadStatus::Limit);
        assert_eq!(turn_status(false, true, false), ThreadStatus::Done);
        assert_eq!(turn_status(false, false, true), ThreadStatus::Done);
        assert_eq!(turn_status(false, false, false), ThreadStatus::Failed);
        assert!(settles_on(ThreadStatus::Done));
        assert!(!settles_on(ThreadStatus::Failed));
        assert!(!settles_on(ThreadStatus::Limit));
    }

    #[test]
    fn a_running_turn_shows_its_question_or_limit() {
        assert_eq!(observed_status(true, true), ThreadStatus::NeedsInput);
        assert_eq!(observed_status(false, true), ThreadStatus::Limit);
        assert_eq!(observed_status(false, false), ThreadStatus::Running);
    }

    #[test]
    fn a_message_waits_behind_a_busy_turn_or_a_waiting_message_only() {
        assert!(holds_queue(false, false));
        assert!(!holds_queue(true, false));
        assert!(!holds_queue(false, true));
        assert!(queued_behind(true, false));
        assert!(queued_behind(false, true));
        assert!(!queued_behind(false, false));
    }

    #[test]
    fn chat_rows_are_built_queued_or_recovered() {
        let files = vec!["a.png".to_owned()];
        let queued = chat_row("m", "chat-1", "1", "hi", &files, true, 10);
        assert_eq!(queued.id, "chat-1");
        assert_eq!(queued.source_ref.as_deref(), Some("1"));
        assert_eq!(queued.status, ThreadStatus::Quiet);
        let body = RootBody::parse(queued.root_body.as_deref().unwrap());
        assert!(body.queued);
        assert_eq!(body.attachments, files);
        let back = recovered_chat_row("m", "chat-1", "1", "hi", &files, ThreadStatus::Failed, 10);
        assert_eq!(back.status, ThreadStatus::Failed);
        assert!(!RootBody::parse(back.root_body.as_deref().unwrap()).queued);
    }

    #[test]
    fn an_update_edits_the_body_and_the_reply_count() {
        let row = chat_row("m", "chat-1", "1", "hi", &[], true, 10);
        let done = updated_chat_row(
            &row,
            ThreadStatus::Done,
            |body| {
                body.queued = false;
                body.reply = Some("ok".into());
            },
            99,
        );
        assert_eq!(done.status, ThreadStatus::Done);
        assert_eq!(done.reply_count, 1);
        assert_eq!(done.last_activity_at, 99);
        let body = RootBody::parse(done.root_body.as_deref().unwrap());
        assert_eq!((body.queued, body.reply.as_deref()), (false, Some("ok")));
        assert_eq!(row.status, ThreadStatus::Quiet);
    }

    #[test]
    fn only_a_failed_or_limited_chat_row_can_be_settled() {
        let mut row = chat_row("m", "chat-1", "1", "hi", &[], false, 1);
        assert_eq!(settle_message(&row, "chat-1"), None);
        row.status = ThreadStatus::Failed;
        assert_eq!(settle_message(&row, "chat-1").as_deref(), Some("1"));
        row.source_ref = None;
        assert_eq!(settle_message(&row, "chat-7").as_deref(), Some("7"));
        row.status = ThreadStatus::Limit;
        assert_eq!(settle_message(&row, "other"), None);
        row.source = ThreadSource::You;
        assert_eq!(settle_message(&row, "chat-7"), None);
        assert_eq!(retry_carrier(true, "a".into(), "b".into()), "a");
        assert_eq!(retry_carrier(false, "a".into(), "b".into()), "b");
    }

    #[test]
    fn events_naming_the_main_row_are_diverted_and_others_kept() {
        let is_main = |id: &str| id == "main";
        let named = Some("main".to_owned());
        assert_eq!(
            divert_main(
                RouteEvent::Card {
                    thread: named.clone()
                },
                is_main
            ),
            RouteEvent::Card { thread: None }
        );
        assert_eq!(
            divert_main(
                RouteEvent::Completion {
                    thread: named.clone()
                },
                is_main
            ),
            RouteEvent::Completion { thread: None }
        );
        assert_eq!(
            divert_main(
                RouteEvent::NeedsInput {
                    thread: named.clone()
                },
                is_main
            ),
            RouteEvent::NeedsInput { thread: None }
        );
        assert_eq!(
            divert_main(
                RouteEvent::Remote {
                    thread: named.clone()
                },
                is_main
            ),
            RouteEvent::Remote { thread: None }
        );
        assert_eq!(
            divert_main(
                RouteEvent::PeerReply {
                    reply_thread: named
                },
                is_main
            ),
            RouteEvent::PeerReply { reply_thread: None }
        );
        let other = RouteEvent::Card {
            thread: Some("t1".into()),
        };
        assert_eq!(divert_main(other.clone(), is_main), other);
        assert_eq!(
            divert_main(RouteEvent::UserThread("main".into()), is_main),
            RouteEvent::UserThread("main".into())
        );
    }

    #[test]
    fn a_launch_thread_gets_a_title_and_a_seed() {
        assert_eq!(launch_title("  a \n b "), "a b");
        assert_eq!(launch_title("  "), "Delegated work");
        assert_eq!(
            launch_title(&"x".repeat(TITLE_MAX_CHARS + 9))
                .chars()
                .count(),
            TITLE_MAX_CHARS
        );
        let seed = launch_seed(Some("do it"), "T", " the job ");
        assert!(seed.starts_with("The user wrote in the channel:\ndo it\n\n"));
        assert!(seed.contains("started this work for it:\nthe job\n\n"));
        assert!(launch_seed(Some("  "), "T", "").starts_with("The main session started"));
        assert!(launch_seed(None, "T", "").contains(":\nT\n\n"));
        assert!(launch_seed(None, "T", &"y".repeat(TEXT_MAX_BYTES * 2)).len() <= TEXT_MAX_BYTES);
    }

    #[test]
    fn work_that_reports_back_is_told_which_thread() {
        assert!(reports_back("sessions.start", &json!({})));
        assert!(!reports_back("sessions.start", &json!({"draft": true})));
        assert!(reports_back(
            "sessions.start",
            &json!({"draft": true, "notifyOnComplete": true})
        ));
        assert!(!reports_back(
            "sessions.start",
            &json!({"notifyOnComplete": false})
        ));
        assert!(!reports_back("sessions.send", &json!({})));
        assert!(reports_back(
            "sessions.send",
            &json!({"notifyOnComplete": true})
        ));
        assert!(!reports_back(
            "threads.open",
            &json!({"notifyOnComplete": true})
        ));
        assert_eq!(decorate_result(json!(1), None, None), json!(1));
        let wrapped = decorate_result(json!(1), Some("t".into()), Some("go"));
        assert_eq!(wrapped["result"], 1);
        assert_eq!(wrapped["thread"]["id"], "t");
        assert_eq!(wrapped["nudge"], "go");
        assert_eq!(
            decorate_result(json!({"a": 1}), None, Some("go")),
            json!({"a": 1, "nudge": "go"})
        );
    }

    #[test]
    fn read_text_joins_assistant_pieces_and_keeps_the_tail() {
        let rows = vec![
            say("user", "q", true),
            say("tool", "{}", true),
            say("assistant", "a", true),
            say("assistant", "b", false),
            say("mono-system", "s", true),
            say("assistant", " ", true),
        ];
        assert_eq!(
            transcript_read_text(&rows),
            "User: q\n\nAssistant: ab\n\nSystem: s"
        );
        assert_eq!(tail_chars("abcdef".into(), 3), ("\u{2026}def".into(), true));
        assert_eq!(tail_chars("abc".into(), 3), ("abc".into(), false));
        let mut chat = chat_row("m", "chat-1", "1", "hi", &[], false, 1);
        assert_eq!(chat_read_text(&chat), "User: hi");
        chat.root_body = Some(
            RootBody {
                text: "hi".into(),
                reply: Some("yo".into()),
                ..RootBody::default()
            }
            .to_json(),
        );
        assert_eq!(chat_read_text(&chat), "User: hi\n\nAssistant: yo");
        assert_eq!(root_read_text(&chat), "hi");
        chat.root_body = None;
        assert_eq!(root_read_text(&chat), "hi");
    }
}
