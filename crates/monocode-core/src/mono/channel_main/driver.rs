//! The sequencing of a main channel's chat rows, shared by every app layer (a Threads Mono now,
//! the Chief later).
//!
//! [`lifecycle`](super::lifecycle) holds the pure decisions (which status, which row). This module
//! holds the order they are applied in: a message is queued and gets its chat row, its turn starts
//! and finishes, a failed turn is retried or dismissed, a lost row is made again, the nudge is
//! counted. The app layer implements [`ChannelHost`], a small set of effects over its own state,
//! views and store, and calls these functions. Nothing here knows about a UI toolkit: an app keeps
//! only what must redraw (notifying views, bumping a revision) inside its `ChannelHost`.
use super::{
    chat_row, holds_queue, launch_seed, launch_title, main_tool_rows, observed_status,
    queued_behind, recovered_chat_row, retry_carrier, settle_message, settles_on, turn_reply,
    turn_status, updated_chat_row, TurnWatch,
};
use crate::mono::threads::{self, MonoThread, RootBody, ThreadSource, ThreadStatus};
use crate::mono::Message;
use crate::transcript::Row;
use std::collections::HashMap;

/// The id of the chat row of the message `message` (an outbox message of the main session).
pub fn chat_id_of(message: &str) -> String {
    threads::chat_id_of(message)
}

/// What one turn of a main session has done so far.
pub struct MainTurn {
    /// Counts the app calls of the turn and says when the agent should move to a thread.
    pub watch: TurnWatch,
    /// How many rows the conversation had when the turn was sent: the answer is what the
    /// assistant says after them.
    pub start_rows: usize,
    /// The chat row the turn answers. `None` for a message the app wrote itself.
    pub chat: Option<String>,
    /// The outbox message the turn sends and its text: what makes a chat row again when the
    /// stored row is missing (see [`chat_recover`]).
    pub message: String,
    pub text: String,
    /// The files of the message, kept so a recovered row can send them again on Retry.
    pub attachments: Vec<String>,
    /// The thread the agent opened in this turn (`threads.open`).
    pub opened: Option<String>,
    /// The thread the app made for work this turn started without one.
    pub attached: Option<String>,
}

/// What a message sent to the main session carries: what makes its chat row again.
#[derive(Clone, Copy)]
pub struct Sent<'a> {
    pub message: &'a str,
    pub text: &'a str,
    pub attachments: &'a [String],
}

/// A durable write of a chat row. The host queues each one in order with its other writes.
#[derive(Clone, Debug, PartialEq)]
pub enum ChatWrite {
    /// A new chat row (the store skips a row that already exists).
    Insert(MonoThread),
    /// The row's turn began: it is no longer queued.
    Start { chat: String },
    /// The outbox message that carries the row changed (a failed turn put it back under a new id).
    Message { chat: String, message: String },
    /// The row was sent again and waits for its turn, carried by `message`.
    Requeue { chat: String, message: String },
    /// The row's turn ended (or it was dismissed) with `reply` in `status`.
    Finish {
        chat: String,
        reply: String,
        status: ThreadStatus,
    },
}

/// The part of [`ChannelHost`] that touches only the app's plain state: no view, no outbox, no
/// redraw. An app implements it on the type that owns that state, so the calls that need nothing
/// more ([`chat_of_message`], [`main_requeued`], [`main_nudge`], [`thread_opened`],
/// [`main_turn_thread`]) work on it directly.
pub trait ChannelState {
    /// The clock of the main turns (ms).
    fn now_ms(&self) -> u64;
    /// What the app keeps per running turn of a main session, by session.
    fn turns(&self) -> &HashMap<i64, MainTurn>;
    fn turns_mut(&mut self) -> &mut HashMap<i64, MainTurn>;
    /// The chat rows not settled yet, by row id.
    fn chat_rows(&self) -> &HashMap<String, MonoThread>;
    /// Message id to the chat row it answers, for a message put back under a new id.
    fn aliases(&self) -> &HashMap<String, String>;
    fn aliases_mut(&mut self) -> &mut HashMap<String, String>;
    /// The row `id` wherever the app has it loaded (the unsettled rows included).
    fn find_row(&self, mono: &str, id: &str) -> Option<MonoThread>;
    /// Every loaded copy of the chat row `chat` names `message` as the message that carries it.
    fn point_chat_at(&mut self, mono: &str, chat: &str, message: &str);
    /// Queues a durable write.
    fn write(&mut self, write: ChatWrite);
}

/// The effects the driver needs from an app layer on top of [`ChannelState`]. Everything else
/// (the decisions, the order, the bookkeeping of aliases and turns) is in this module.
pub trait ChannelHost: ChannelState {
    /// A fresh outbox message id.
    fn new_message_id(&mut self) -> String;

    /// The Mono of a loaded session, `None` when the session is not loaded.
    fn mono_of_session(&self, session: i64) -> Option<String>;
    /// The hidden main row of a Mono.
    fn main_thread(&self, mono: &str) -> Option<String>;
    /// Whether the main session of `thread` has a turn running or about to run.
    fn main_busy(&self, thread: &str) -> bool;
    /// The outbox message whose turn the Mono's main session is running now.
    fn running_message(&self, mono: &str) -> Option<String>;
    /// Reads the main session's view: its rows, whether it is at a usage limit and whether it
    /// waits for an approval. `None` when the session has no view.
    fn with_view<R>(&self, session: i64, read: impl FnOnce(&[Row], bool, bool) -> R) -> Option<R>;

    /// Moves the cached counts of a Mono by one row in `status`.
    fn shift_count(&mut self, mono: &str, status: ThreadStatus, unread: bool, add: bool);
    /// A new chat row: kept as an unsettled one and shown in the channel.
    fn row_stored(&mut self, row: &MonoThread);
    /// A chat row changed. `settled` drops it from the unsettled ones.
    fn row_changed(&mut self, row: &MonoThread, settled: bool);
    /// Makes the queued writes durable.
    fn flush_writes(&mut self);

    /// The messages waiting in the Mono's outbox, in order.
    fn outbox(&self, mono: &str) -> &[Message];
    /// A message waits for Retry no more: its error is cleared and it is delivered again.
    fn release_outbox(&mut self, mono: &str, message: &str);
    /// A message leaves the outbox.
    fn discard_outbox(&mut self, mono: &str, message: &str);
    /// Sends the user's `text` to the main thread as the message `message` (it keeps the chat row
    /// of the alias set for it).
    fn send_again(
        &mut self,
        mono: &str,
        thread: &str,
        message: String,
        text: String,
        attachments: Vec<String>,
    );
    /// Makes a `you` thread named `title` with nothing running, and holds `seed` in it as a quiet
    /// post (not a message: no turn is run for it).
    fn open_seeded_thread(&mut self, mono: &str, title: &str, seed: String) -> String;
}

/// The user's own text of a chat row.
pub fn chat_user_text(row: &MonoThread) -> String {
    match row.root_body.as_deref().map(RootBody::parse) {
        Some(body) if !body.text.is_empty() => body.text,
        _ => row.root_excerpt.clone(),
    }
}

/// The chat row of the outbox message `message`: its own, unless the message was put back after
/// its turn failed (then it carries the row of the first try).
pub fn chat_of_message<H: ChannelState>(host: &H, message: &str) -> String {
    host.aliases()
        .get(message)
        .cloned()
        .unwrap_or_else(|| chat_id_of(message))
}

/// A user's message for the main channel was queued: it gets its chat row. The row is `queued`
/// (status `Quiet`) while an earlier message of the channel is still being answered or waits for
/// its turn: a message never steers the running turn, it is delivered through the outbox when
/// that turn ends, and its row starts then.
pub fn chat_enqueued<H: ChannelHost>(
    host: &mut H,
    mono: &str,
    thread: &str,
    message: &str,
    text: &str,
    attachments: &[String],
) {
    let id = chat_of_message(host, message);
    if host.chat_rows().contains_key(&id) {
        return;
    }
    // A failed message waits for Retry or Dismiss and holds nothing back, so it is no one this
    // message queues behind.
    let waiting = host
        .outbox(mono)
        .iter()
        .any(|q| q.thread.as_deref() == Some(thread) && holds_queue(q.internal, q.error.is_some()));
    let queued = queued_behind(waiting, host.main_busy(thread));
    let row = chat_row(mono, &id, message, text, attachments, queued, host.now_ms());
    insert_row(host, row);
}

/// Counts, remembers, shows and queues the write of a new chat row.
fn insert_row<H: ChannelHost>(host: &mut H, row: MonoThread) {
    host.shift_count(&row.mono_id, row.status, row.unread, true);
    host.row_stored(&row);
    host.write(ChatWrite::Insert(row));
}

/// Makes the chat row `chat` of the message in `sent` from its text when no row exists for it, so
/// the answer of a turn is never dropped. The row of a message normally exists from
/// [`chat_enqueued`]. It is missing after a crash between the two separate writes of a retry that
/// carries the message in a new outbox id: the outbox has the carrier, but the alias (the
/// `source_ref` of the first try's row) did not reach the store, so after the restart nothing names
/// `chat-<carrier>`. The two writes are not atomic, so this does not rely on them: the row is made
/// here (the first try's row stays failed, to Retry or Dismiss). The store insert skips a row that
/// already exists, so this is safe to repeat.
pub fn chat_recover<H: ChannelHost>(
    host: &mut H,
    mono: &str,
    chat: &str,
    sent: Sent<'_>,
    status: ThreadStatus,
) {
    if host.chat_rows().contains_key(chat) || host.find_row(mono, chat).is_some() {
        return;
    }
    let row = recovered_chat_row(
        mono,
        chat,
        sent.message,
        sent.text,
        sent.attachments,
        status,
        host.now_ms(),
    );
    insert_row(host, row);
}

/// Moves a chat row to `status`, applying `edit` to its body: the in-memory row, the counts and
/// the channel follow. `finished` drops the row from the unsettled ones.
pub fn chat_update<H: ChannelHost>(
    host: &mut H,
    mono: &str,
    chat: &str,
    status: ThreadStatus,
    edit: impl FnOnce(&mut RootBody),
    finished: bool,
) {
    let row = host
        .chat_rows()
        .get(chat)
        .cloned()
        .or_else(|| host.find_row(mono, chat))
        .filter(|row| row.source == ThreadSource::Chat);
    let Some(row) = row else {
        return;
    };
    let before = row.status;
    let row = updated_chat_row(&row, status, edit, host.now_ms());
    host.shift_count(mono, before, row.unread, false);
    host.shift_count(mono, status, row.unread, true);
    host.row_changed(&row, finished);
}

/// The main session starts the turn for `message`: its chat row stops being queued, and the turn
/// is watched.
pub fn main_turn_started<H: ChannelHost>(
    host: &mut H,
    session: i64,
    message: &Message,
    rows_before: usize,
) {
    let Some(mono) = host.mono_of_session(session) else {
        return;
    };
    let chat = (!message.internal).then(|| chat_of_message(host, &message.id));
    if let Some(chat) = &chat {
        chat_recover(
            host,
            &mono,
            chat,
            Sent {
                message: &message.id,
                text: &message.text,
                attachments: &message.attachments,
            },
            ThreadStatus::Running,
        );
        chat_update(
            host,
            &mono,
            chat,
            ThreadStatus::Running,
            |body| body.queued = false,
            false,
        );
        host.write(ChatWrite::Start { chat: chat.clone() });
    }
    let watch = TurnWatch::new(host.now_ms());
    host.turns_mut().insert(
        session,
        MainTurn {
            watch,
            start_rows: rows_before,
            chat,
            message: message.id.clone(),
            text: message.text.clone(),
            attachments: message.attachments.clone(),
            opened: None,
            attached: None,
        },
    );
}

/// The turn of `old` failed and its message was put back in the outbox as `new`: the row of the
/// first try follows it, so the answer of the retried turn is stored in that row.
pub fn main_requeued<H: ChannelState>(host: &mut H, mono: &str, old: &str, new: &str) {
    let chat = chat_of_message(host, old);
    // The alias below is memory, and the row's stored `source_ref` follows through the queued
    // `Message` write, a separate write from the outbox save. A quit between the two is
    // tolerated: the turn of the carrier makes its row when it finds none ([`chat_recover`]).
    host.aliases_mut().remove(old);
    host.aliases_mut().insert(new.to_owned(), chat.clone());
    host.point_chat_at(mono, &chat, new);
    host.write(ChatWrite::Message {
        chat,
        message: new.to_owned(),
    });
}

/// The row and the outbox message of a chat row the user may retry or dismiss: it failed, or its
/// message waits in the outbox under a usage limit, and no turn of it is running.
fn chat_to_settle<H: ChannelHost>(
    host: &H,
    mono: &str,
    chat: &str,
) -> Option<(MonoThread, String)> {
    let row = host.find_row(mono, chat)?;
    let message = settle_message(&row, chat)?;
    let running = host.running_message(mono).is_some_and(|id| id == message);
    (!running).then_some((row, message))
}

/// Retry on a failed (or limited) chat message: it waits for its turn again, behind whatever the
/// main session is answering now. Its message is still in the outbox when its turn never started
/// (the error is cleared); otherwise the text is sent again as a new message that belongs to the
/// same row.
pub fn chat_retry<H: ChannelHost>(host: &mut H, mono: &str, chat: &str) {
    let Some((row, message)) = chat_to_settle(host, mono, chat) else {
        return;
    };
    let in_outbox = host.outbox(mono).iter().any(|q| q.id == message);
    let fresh = host.new_message_id();
    let carrier = retry_carrier(in_outbox, message, fresh);
    chat_update(
        host,
        mono,
        chat,
        ThreadStatus::Quiet,
        |body| {
            body.queued = true;
            body.reply = None;
        },
        false,
    );
    host.point_chat_at(mono, chat, &carrier);
    host.write(ChatWrite::Requeue {
        chat: chat.to_owned(),
        message: carrier.clone(),
    });
    if in_outbox {
        host.release_outbox(mono, &carrier);
    } else if let Some(main) = host.main_thread(mono) {
        // A row whose message already left the outbox (its turn was cut short by a restart): the
        // text and the attachments come from the row (`RootBody::attachments`).
        let text = chat_user_text(&row);
        let attachments = row
            .root_body
            .as_deref()
            .map(RootBody::parse)
            .map(|body| body.attachments)
            .unwrap_or_default();
        host.aliases_mut().insert(carrier.clone(), chat.to_owned());
        host.send_again(mono, &main, carrier, text, attachments);
    }
    host.flush_writes();
}

/// Dismiss on a failed (or limited) chat message: its message leaves the outbox and the row is
/// settled as done with no answer, so it no longer counts as failed.
pub fn chat_dismiss<H: ChannelHost>(host: &mut H, mono: &str, chat: &str) {
    let Some((_, message)) = chat_to_settle(host, mono, chat) else {
        return;
    };
    if host.outbox(mono).iter().any(|q| q.id == message) {
        host.discard_outbox(mono, &message);
    }
    host.aliases_mut().remove(&message);
    chat_update(
        host,
        mono,
        chat,
        ThreadStatus::Done,
        |body| {
            body.queued = false;
            body.reply = Some(String::new());
        },
        true,
    );
    host.write(ChatWrite::Finish {
        chat: chat.to_owned(),
        reply: String::new(),
        status: ThreadStatus::Done,
    });
    host.flush_writes();
}

/// The main session could not start the turn of `message` because its account is at its usage
/// limit: the row of the message says so instead of "Working".
pub fn main_limited<H: ChannelHost>(host: &mut H, mono: &str, message: &Message) {
    if message.internal {
        return;
    }
    let chat = chat_of_message(host, &message.id);
    let shown = host.find_row(mono, &chat).map(|row| row.status);
    if !matches!(shown, Some(ThreadStatus::Running | ThreadStatus::Quiet)) {
        return;
    }
    chat_update(
        host,
        mono,
        &chat,
        ThreadStatus::Limit,
        |body| body.queued = false,
        false,
    );
}

/// The main session's turn ended: the assistant's text of this turn (every assistant message after
/// the user's, tool rows left out, joined by a blank line) becomes the answer of the chat row,
/// with the status the turn ended in.
pub fn main_turn_finished<H: ChannelHost>(host: &mut H, session: i64, ok: bool, stopped: bool) {
    let Some(turn) = host.turns_mut().remove(&session) else {
        return;
    };
    let Some(chat) = turn.chat else {
        return;
    };
    let Some(mono) = host.mono_of_session(session) else {
        return;
    };
    let (reply, limited) = host
        .with_view(session, |rows, limited, _| {
            (turn_reply(rows, turn.start_rows), limited)
        })
        .unwrap_or_default();
    // A late answer is never dropped: no row for the message means one is made from its text.
    chat_recover(
        host,
        &mono,
        &chat,
        Sent {
            message: &turn.message,
            text: &turn.text,
            attachments: &turn.attachments,
        },
        ThreadStatus::Running,
    );
    // A stopped turn is the user's own choice: it keeps what was said and is not a failure.
    let status = turn_status(limited, ok, stopped);
    let stored = reply.clone();
    chat_update(
        host,
        &mono,
        &chat,
        status,
        |body| {
            body.queued = false;
            body.reply = Some(stored);
        },
        // A failed or limited row stays in memory: it is retried or dismissed from there.
        settles_on(status),
    );
    host.write(ChatWrite::Finish {
        chat,
        reply,
        status,
    });
}

/// A main session's view changed during its turn: its chat row shows a question or a usage limit
/// while there is one, and `Running` otherwise. Returns whether the row changed.
pub fn main_observe<H: ChannelHost>(host: &mut H, session: i64) -> bool {
    // Every tool row of the turn counts toward the nudge, not only the app calls.
    let start = host.turns().get(&session).map(|turn| turn.start_rows);
    if let Some(start) = start {
        let tools = host.with_view(session, |rows, _, _| main_tool_rows(rows, start));
        if let (Some(tools), Some(turn)) = (tools, host.turns_mut().get_mut(&session)) {
            turn.watch.observe_tool_rows(tools);
        }
    }
    let Some(chat) = host
        .turns()
        .get(&session)
        .and_then(|turn| turn.chat.clone())
    else {
        return false;
    };
    let Some(mono) = host.mono_of_session(session) else {
        return false;
    };
    let Some(status) = host.with_view(session, |_, limited, approval| {
        observed_status(approval, limited)
    }) else {
        return false;
    };
    let known = host.chat_rows().get(&chat).map(|row| row.status);
    if known.is_none_or(|known| known == status) {
        return false;
    }
    chat_update(host, &mono, &chat, status, |_| {}, false);
    true
}

/// An app call of `session` counts toward its main turn: the nudge text comes back once, when the
/// turn has made too many calls (every tool row seen by [`main_observe`] counts, not only app
/// calls) or run too long without a thread. Delivery limit: the agent can read the nudge only in
/// the result of an app call, so a turn that never calls an app action is not nudged (the app does
/// not steer a running turn).
pub fn main_nudge<H: ChannelState>(host: &mut H, session: i64) -> Option<&'static str> {
    let now = host.now_ms();
    host.turns_mut().get_mut(&session)?.watch.record_call(now)
}

/// The agent of `session` opened `thread` with `threads.open`: no nudge follows, and the work it
/// starts later in the turn reports into that thread.
pub fn thread_opened<H: ChannelState>(host: &mut H, session: i64, thread: &str) {
    if let Some(turn) = host.turns_mut().get_mut(&session) {
        turn.watch.mark_thread_opened();
        turn.opened = Some(thread.to_owned());
    }
}

/// The thread a main turn put its work in, if it has one: the one the agent opened, else the one
/// the app made for it.
pub fn main_turn_thread<H: ChannelState>(host: &H, session: i64) -> Option<String> {
    let turn = host.turns().get(&session)?;
    turn.opened.clone().or_else(|| turn.attached.clone())
}

/// The thread the work a main session starts reports to, never the main session itself: the thread
/// opened (or made) earlier in this turn, else, when `create`, a new `you` thread named `title`. A
/// thread made here is seeded, quietly (no turn): its agent is told what the user asked and what
/// the main session started (`request`), so the report that arrives later has something to answer
/// to.
pub fn main_launch_thread<H: ChannelHost>(
    host: &mut H,
    mono: &str,
    session: i64,
    title: &str,
    request: &str,
    create: bool,
) -> Option<String> {
    if let Some(thread) = main_turn_thread(host, session) {
        return Some(thread);
    }
    if !create {
        return None;
    }
    let title = launch_title(title);
    let user = host
        .turns()
        .get(&session)
        .and_then(|turn| turn.chat.as_deref())
        .and_then(|chat| host.chat_rows().get(chat))
        .map(chat_user_text);
    let seed = launch_seed(user.as_deref(), &title, request);
    // The seed is a quiet post, not a message: the work was already started by the main session,
    // so the thread's agent must not run a turn (and bill one) for it. Its first turn is the
    // report that arrives, which finds the seed before it.
    let thread = host.open_seeded_thread(mono, &title, seed);
    if let Some(turn) = host.turns_mut().get_mut(&session) {
        turn.attached = Some(thread.clone());
    }
    Some(thread)
}

#[cfg(test)]
mod tests;
