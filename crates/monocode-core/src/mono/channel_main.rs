//! The main channel of a Threads Mono: the agent decides per message whether to answer in the
//! channel like a chat message or to open a thread and work inside it.
//!
//! This module is pure logic shared by every caller (a Threads Mono now, the Chief later): the
//! system prompt block for the main session, the validation of the `threads.*` app actions, the
//! thread summaries the agent reads, and the watch that nudges the agent to move long work into a
//! thread. It does no I/O beyond a plain connection and has no clock: callers pass `now_ms`.
//!
//! How an app wires it:
//! - Route a message from the main composer with `RouteEvent::UserMain`; for a Threads Mono it
//!   resolves to `Target::Main`. Ensure the hidden row with `threads::ensure_main`, record the
//!   message with `MonoThread::new_chat` and answer it with `threads::finish_chat`.
//! - Give the main session `instructions_for_role(.., SessionRole::Main)`.
//! - Per main turn keep a [`TurnWatch`]; call [`TurnWatch::record_call`] for every tool call and
//!   append a returned nudge to the call's result. Call [`TurnWatch::mark_thread_opened`] when the
//!   agent calls `threads.open`.
//! - Serve `threads.list` with [`list_request`] and [`thread_summaries`]; serve `threads.read`
//!   with [`read_request`] and [`owned_thread`] (the app reads the transcript); `threads.open`
//!   and `threads.send` with [`open_request`] and [`send_request`].
//!
//! # Reusing it for the Chief
//!
//! The Chief's main session and threads follow the same pattern, so it needs no new rules, only
//! the same shared pieces and a few hooks of its own.
//!
//! Shared pieces (this module, the pure lifecycle functions of `channel_main/lifecycle.rs`
//! re-exported here, and `threads`):
//! - Prompt and nudge: [`CHANNEL_RULE`], [`MAIN_QUICK_RULES`], [`MAIN_CHOICE_CARD_REFUSED`],
//!   [`TurnWatch`].
//! - The `threads.*` actions: [`ACTIONS`], [`fields`], [`validate`], the `*_request` parsers,
//!   [`thread_summaries`], [`owned_thread`], [`to_json`].
//! - Chat rows: [`chat_row`], [`recovered_chat_row`], [`updated_chat_row`], [`settle_message`],
//!   [`retry_carrier`], [`queued_behind`] with [`holds_queue`], and the row store in `threads`.
//! - Turn outcome: [`turn_reply`], [`turn_status`], [`observed_status`], [`settles_on`],
//!   [`main_tool_rows`].
//! - Routing: [`divert_main`] (events that name the hidden main row go to a new root thread).
//! - Launch and results: [`launch_title`], [`launch_seed`], [`reports_back`], [`decorate_result`],
//!   and the `threads.read` text builders ([`chat_read_text`], [`transcript_read_text`],
//!   [`root_read_text`], [`tail_chars`]).
//!
//! The sequencing driver (`channel_main/driver.rs`) runs the whole chat-row lifecycle once for
//! every app. The Chief implements one trait, [`ChannelHost`], and calls the driver's functions
//! at the same points the Threads Mono does:
//! - `chat_enqueued` when a user message for the main thread joins the outbox (the row is queued
//!   behind a busy session or a waiting message), `main_turn_started` and `main_turn_finished`
//!   around each main turn (a missing row is made again with `chat_recover`, the reply is
//!   written once, a failed or limited row stays for Retry), `main_observe` while the view
//!   changes, `main_limited` when a usage limit stops a turn from starting, `main_requeued` when
//!   a failed message is put back under a new id, and `chat_retry` and `chat_dismiss` for the
//!   two actions on a failed row.
//! - `main_nudge`, `thread_opened`, `main_turn_thread` and `main_launch_thread` for the nudge
//!   and for the thread that work started by the main session reports to.
//!
//! What the Chief implements ([`ChannelState`] and [`ChannelHost`]): the clock and message ids, the session to Mono
//! and main-thread lookups, whether the main session is busy and which message it runs, a
//! read of the main view's rows, usage-limit and approval state, the maps of turns, unsettled
//! chat rows and aliases, the cached counts, storing and changing a chat row (and redrawing its
//! channel), the durable [`ChatWrite`]s, the outbox, and making a seeded thread. All of it is
//! plain data, with no UI toolkit in the signatures.
//!
//! What it gets for free: every ordering rule above, the alias handling of a requeued message,
//! the recovery of a lost row from the message text, the one-time nudge, the settle and retry
//! rules, and the unit tests of the driver (`channel_main/driver/tests.rs`, which run it on an
//! in-memory host).
//!
//! What stays with the app: the UI (notifying views, the channel's revision and search refresh),
//! the transport of the outbox and the thread-op writer behind [`ChatWrite`].
use super::threads::{self, page, MonoThread, ThreadFilter, ThreadSource, ThreadStatus};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};

/// Tool calls in one main turn after which the agent is nudged to move the work into a thread.
pub const MAIN_NUDGE_TOOL_CALLS: u32 = 6;
/// Seconds a main turn may run before the agent is nudged to move the work into a thread.
pub const MAIN_NUDGE_SECS: u64 = 45;
/// The most summaries `threads.list` returns, and its default.
pub const LIST_LIMIT: usize = 30;
/// The most characters `threads.read` returns.
pub const READ_MAX_CHARS: usize = 6000;
/// The characters `threads.read` returns when `maxChars` is not given.
pub const READ_DEFAULT_CHARS: usize = 3000;
/// The longest last-reply excerpt of a thread summary.
pub const SUMMARY_EXCERPT_CHARS: usize = 200;
/// The longest thread title (`threads.open`) and summary title.
pub const TITLE_MAX_CHARS: usize = 120;
/// The most bytes of a `brief` or `prompt` (as `monos.send` takes).
pub const TEXT_MAX_BYTES: usize = 16_000;
/// The most characters of the JSON that `threads.list` returns.
pub const SUMMARIES_PAYLOAD_CHARS: usize = 12_000;

/// The actions this module owns.
pub const ACTIONS: [&str; 4] = [
    "threads.open",
    "threads.send",
    "threads.list",
    "threads.read",
];

/// Whether `action` is one of [`ACTIONS`].
pub fn is_action(action: &str) -> bool {
    ACTIONS.contains(&action)
}

/// The input fields of an action of this module (the allowlist `api::validate` checks).
pub fn fields(action: &str) -> Option<&'static str> {
    Some(match action {
        "threads.open" => "title brief",
        "threads.send" => "threadId prompt",
        "threads.list" => "status limit",
        "threads.read" => "threadId maxChars",
        _ => return None,
    })
}

/// The nudge the agent reads when a main turn runs long (see [`TurnWatch`]).
pub const NUDGE_TEXT: &str = "This turn is taking long for a channel reply. Move the remaining work into a thread: call threads.open with a title and a brief that carries everything the thread needs, say one short line in the channel (for example \"Looking into it in a thread\"), and end your turn.";

/// The "Be quick" rules of a Threads Mono's main session: the quick-work rules of every session,
/// fitted to a channel where long work goes to a thread.
pub const MAIN_QUICK_RULES: &str = "This is a live channel, so speed matters more than thoroughness. Think only as much as the message needs:\n- Greetings, thanks, small talk and simple questions: answer straight away in the channel in a sentence or two, with no deliberation and no tools.\n- Before any tool use, send one short, natural sentence saying what you are about to do (a greeting first when it fits the time of day or a long gap), so the user sees an answer at once. Don't plan out loud.\n- Do quick things yourself, such as a few commands, a short lookup or a read of thread summaries, then reply in the channel with the result.\n- Anything longer, such as reviewing PRs, investigating a failure or changing code, goes to a thread: open one with threads.open (see Channel and threads), say in one line what you started, and end your turn so the user can keep talking. The thread's agent starts any background sessions, not you.\n- Keep replies short. Skip preamble, don't restate the question, and don't explain what you are going to do beyond that one opening line.";

/// What `chat.card` answers a main session that posts a choices card.
pub const MAIN_CHOICE_CARD_REFUSED: &str = "A choices card cannot be posted from the channel: its answer would reach an agent that never asked. Ask the question in plain text in the channel (the user replies as a normal message), or open a thread with threads.open and ask there";

/// The system prompt block of a Threads Mono's main session only (thread sessions never get it).
pub const CHANNEL_RULE: &str = "## Channel and threads\nThis is the main channel of your chat, and you decide per message how to answer it.\n- Reply directly in the channel, as a plain chat message, to greetings, thanks and small talk, and to questions you can answer at once from your knowledge, your memory, the thread summaries (threads.list, threads.read) or a few quick reads, finished in this one turn.\n- Open a thread with threads.open {title,brief} for: delegated work (sessions.start), anything that reports back later, multi-step work, work that needs an approval or input from the user midway, a long answer, and a distinct topic the user will come back to. Put everything the thread needs in the brief; the thread does the work and its replies appear there.\n- After threads.open, say only one short line in the channel (for example \"Looking into it in a thread\") and end your turn. Do not repeat the work in the channel.\n- A follow-up about a thread that already exists goes into it with threads.send {threadId,prompt}, not into a new thread.\n- For \"how is everything going\" or a similar question, call threads.list, call threads.read for the threads that need detail, and report briefly in the channel.\n- If a reply in the channel is running long, stop and move the rest of the work into a thread.\n- Do not post a choices card (chat.card) in the channel: ask in plain text and the user replies as a normal message, or open a thread first and ask there.";

/// Watches one main turn and says, once, when the agent should move its work into a thread: after
/// [`MAIN_NUDGE_TOOL_CALLS`] tool calls or [`MAIN_NUDGE_SECS`] seconds, unless it already opened a
/// thread. It holds no clock: the caller passes `now_ms` to every call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnWatch {
    /// When the turn started (ms).
    pub started_ms: u64,
    /// App calls recorded so far ([`Self::record_call`]).
    pub tool_calls: u32,
    /// Tool rows of every kind the app has seen in the turn's transcript
    /// ([`Self::observe_tool_rows`]). App calls are tool rows too, so the turn's call count is the
    /// larger of the two, never their sum.
    pub tool_rows: u32,
    /// Whether the nudge was already given this turn.
    pub nudged: bool,
    /// Whether the agent opened a thread this turn.
    pub thread_opened: bool,
}

impl TurnWatch {
    /// A watch for a turn that starts at `started_ms`.
    pub fn new(started_ms: u64) -> Self {
        Self {
            started_ms,
            tool_calls: 0,
            tool_rows: 0,
            nudged: false,
            thread_opened: false,
        }
    }

    /// The agent called `threads.open`: no nudge follows.
    pub fn mark_thread_opened(&mut self) {
        self.thread_opened = true;
    }

    /// The turn's transcript holds `rows` tool rows (Bash, Read, app calls, ...) so far. Never
    /// goes down. This only counts: the agent can read the nudge only in the result of an app call
    /// ([`Self::record_call`]), so a long chain of other tools is nudged at the next app call, and
    /// a turn that never calls an app action is never nudged.
    pub fn observe_tool_rows(&mut self, rows: u32) {
        self.tool_rows = self.tool_rows.max(rows);
    }

    /// The tool calls of the turn: every tool row seen, or the app calls when more were counted.
    pub fn total_calls(&self) -> u32 {
        self.tool_calls.max(self.tool_rows)
    }

    /// Counts one app call at `now_ms`. Returns [`NUDGE_TEXT`] the first time the turn is over
    /// either threshold while no thread was opened, and `None` before and after.
    pub fn record_call(&mut self, now_ms: u64) -> Option<&'static str> {
        self.tool_calls = self.tool_calls.saturating_add(1);
        if self.nudged || self.thread_opened {
            return None;
        }
        let secs = now_ms.saturating_sub(self.started_ms) / 1000;
        if self.total_calls() >= MAIN_NUDGE_TOOL_CALLS || secs >= MAIN_NUDGE_SECS {
            self.nudged = true;
            return Some(NUDGE_TEXT);
        }
        None
    }
}

/// What the agent sees of one thread in `threads.list`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadSummary {
    pub id: String,
    /// The root text (the user's message of a chat row), cut at [`TITLE_MAX_CHARS`].
    pub title: String,
    pub source: ThreadSource,
    pub status: ThreadStatus,
    pub reply_count: u64,
    pub last_activity_at: u64,
    pub unread: bool,
    /// The stored answer of a chat row, cut at [`SUMMARY_EXCERPT_CHARS`]. Other threads keep their
    /// replies in the session transcript, so it is omitted there: read it with `threads.read`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_reply_excerpt: Option<String>,
}

/// `text` on one line, cut at `max` characters with an ellipsis.
pub fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

/// The summary of one thread row.
pub fn summarize(thread: &MonoThread) -> ThreadSummary {
    let reply = thread
        .root_body
        .as_deref()
        .map(threads::RootBody::parse)
        .and_then(|body| body.reply)
        .filter(|reply| !reply.trim().is_empty());
    ThreadSummary {
        id: thread.id.clone(),
        title: clip(&thread.root_excerpt, TITLE_MAX_CHARS),
        source: thread.source,
        status: thread.status,
        reply_count: thread.reply_count,
        last_activity_at: thread.last_activity_at,
        unread: thread.unread,
        last_reply_excerpt: reply.map(|reply| clip(&reply, SUMMARY_EXCERPT_CHARS)),
    }
}

/// Summaries of the threads of `mono_id`, newest activity first, at most `limit` (and
/// [`LIST_LIMIT`]), optionally only those in `status`. Neither the hidden main row nor the chat
/// messages of the channel are listed (the agent has them in its own conversation). The result also stops before its JSON would pass
/// [`SUMMARIES_PAYLOAD_CHARS`].
pub fn thread_summaries(
    conn: &Connection,
    mono_id: &str,
    status: Option<ThreadStatus>,
    limit: usize,
) -> Result<Vec<ThreadSummary>, String> {
    // The chat messages are left out in the query, so a long chat history cannot push the
    // threads out of the page before they are counted against the limit.
    let filter = ThreadFilter {
        status,
        without_chat: true,
        ..ThreadFilter::default()
    };
    let rows = page(conn, mono_id, &filter, None)?.threads;
    let mut out = Vec::new();
    let mut used = 0;
    for thread in rows.iter().take(limit.min(LIST_LIMIT)) {
        let summary = summarize(thread);
        let size = serde_json::to_string(&summary).map_or(0, |text| text.chars().count()) + 1;
        if used + size > SUMMARIES_PAYLOAD_CHARS {
            break;
        }
        used += size;
        out.push(summary);
    }
    Ok(out)
}

/// The result of `threads.list`: `{count, threads}`.
pub fn to_json(summaries: &[ThreadSummary]) -> Value {
    json!({"count": summaries.len(), "threads": summaries})
}

/// The row of `thread_id` when it is a thread of `mono_id` that the agent may address: it exists,
/// belongs to that Mono and is not the hidden main row.
pub fn owned_thread(
    conn: &Connection,
    mono_id: &str,
    thread_id: &str,
) -> Result<MonoThread, String> {
    threads::get(conn, thread_id)?
        .filter(|thread| thread.mono_id == mono_id && thread.source != ThreadSource::Main)
        .ok_or_else(|| "No thread of yours has that id. Run threads.list".to_owned())
}

/// A validated `threads.open` input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenRequest {
    pub title: String,
    pub brief: String,
}

/// A validated `threads.send` input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendRequest {
    pub thread_id: String,
    pub prompt: String,
}

/// A validated `threads.list` input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListRequest {
    pub status: Option<ThreadStatus>,
    pub limit: usize,
}

/// A validated `threads.read` input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadRequest {
    pub thread_id: String,
    pub max_chars: usize,
}

fn text_field(input: &Value, key: &str) -> Result<String, String> {
    let text = input
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .ok_or_else(|| format!("{key} must be a non-empty string"))?;
    Ok(text.to_owned())
}

fn body_field(input: &Value, key: &str) -> Result<String, String> {
    let text = text_field(input, key)?;
    if text.len() > TEXT_MAX_BYTES {
        return Err(format!("{key} is at most {TEXT_MAX_BYTES} bytes"));
    }
    Ok(text)
}

fn number_field(input: &Value, key: &str, max: usize, default: usize) -> Result<usize, String> {
    let Some(value) = input.get(key) else {
        return Ok(default);
    };
    value
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (1..=max).contains(n))
        .ok_or_else(|| format!("{key} must be a whole number from 1 to {max}"))
}

/// Checks and reads a `threads.open` input: a title of 1 to [`TITLE_MAX_CHARS`] characters and a
/// non-empty brief.
pub fn open_request(input: &Value) -> Result<OpenRequest, String> {
    let title = text_field(input, "title")?;
    if title.chars().count() > TITLE_MAX_CHARS {
        return Err(format!("title is at most {TITLE_MAX_CHARS} characters"));
    }
    Ok(OpenRequest {
        title,
        brief: body_field(input, "brief")?,
    })
}

/// Checks and reads a `threads.send` input.
pub fn send_request(input: &Value) -> Result<SendRequest, String> {
    Ok(SendRequest {
        thread_id: text_field(input, "threadId")?,
        prompt: body_field(input, "prompt")?,
    })
}

/// Checks and reads a `threads.list` input: `status` one of the thread statuses, `limit` 1 to
/// [`LIST_LIMIT`] (default [`LIST_LIMIT`]).
pub fn list_request(input: &Value) -> Result<ListRequest, String> {
    let status = match input.get("status") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .and_then(ThreadStatus::parse)
                .ok_or("status must be running, needs_input, failed, limit, done or quiet")?,
        ),
    };
    Ok(ListRequest {
        status,
        limit: number_field(input, "limit", LIST_LIMIT, LIST_LIMIT)?,
    })
}

/// Checks and reads a `threads.read` input: `maxChars` 1 to [`READ_MAX_CHARS`] (default
/// [`READ_DEFAULT_CHARS`]).
pub fn read_request(input: &Value) -> Result<ReadRequest, String> {
    Ok(ReadRequest {
        thread_id: text_field(input, "threadId")?,
        max_chars: number_field(input, "maxChars", READ_MAX_CHARS, READ_DEFAULT_CHARS)?,
    })
}

/// The check `api::validate` runs for an action of this module, after its field allowlist.
pub fn validate(action: &str, input: &Value) -> Result<(), String> {
    match action {
        "threads.open" => open_request(input).map(|_| ()),
        "threads.send" => send_request(input).map(|_| ()),
        "threads.list" => list_request(input).map(|_| ()),
        "threads.read" => read_request(input).map(|_| ()),
        _ => Err("Unknown app action. Run app help".into()),
    }
}

mod driver;
mod lifecycle;
pub use driver::*;
pub use lifecycle::*;

#[cfg(test)]
mod tests;
