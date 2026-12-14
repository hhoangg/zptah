//! The main channel of a Threads Mono: one long-lived session that answers the user's top-level
//! messages as plain chat messages, and opens threads (sessions of their own) for real work.
//!
//! The session hangs on the hidden `main` row (`ThreadSource::Main`), which is a thread to every
//! piece of machinery that loads, queues and compacts a thread session, and is no thread to the
//! channel (it is never listed or counted). Each message the user writes for it is a `chat` row
//! with the message's own id in its id (`chat_id_of`), so the row of a message is known at any
//! time without a map: it is `Running` while its turn runs (`Quiet` and queued while an earlier
//! turn still runs), and it carries the agent's answer once the turn ends.
//!
//! What the channel renders (for the UI): a chat row is a `MonoThread` of source `Chat`. Its
//! user text is `root_excerpt` (`RootBody::text` has it whole), its answer is `RootBody::reply`
//! (`None` until answered), it is queued while `RootBody::queued`, and `status` is `Running`,
//! `NeedsInput`, `Limit`, `Done` or `Failed`.
use super::*;
use monocode_core::mono::{
    ChatType,
    bridge::Call,
    channel_main::{self, ChannelHost, ChatWrite},
    threads::{self as store, MonoThread, ThreadSource, ThreadStatus},
};
use monocode_core::transcript::Row;
use serde_json::{Value, json};

pub use channel_main::MainTurn;

/// The id of the chat row of the message `message` (an outbox message of the main session).
pub fn chat_id_of(message: &str) -> String {
    store::chat_id_of(message)
}

impl Monos {
    /// The id of the hidden main row of a Threads Mono, once it has one.
    pub fn main_thread_id(&self, mono: &str) -> Option<&str> {
        self.threads.mains.get(mono).map(String::as_str)
    }

    /// Whether `thread` is the main row of `mono`.
    pub(super) fn is_main_thread(&self, mono: &str, thread: &str) -> bool {
        self.threads
            .mains
            .get(mono)
            .is_some_and(|main| main == thread)
    }

    /// Whether `session` is the session of a main channel.
    pub fn is_main_session(&self, session: i64) -> bool {
        self.threads.live.get(&session).is_some_and(|live| {
            live.thread
                .as_deref()
                .is_some_and(|thread| self.is_main_thread(&live.mono, thread))
        })
    }

    /// The session of the main channel of a Threads Mono, while it is loaded.
    pub fn main_session(&self, mono: &str) -> Option<i64> {
        self.session_of_thread(self.main_thread_id(mono)?)
    }

    /// The clock of the main turns (ms): the wall clock, plus what a test skewed it by.
    pub(super) fn clock_ms(&self) -> u64 {
        monocode_core::time::now_ms().saturating_add(self.threads.clock_skew_ms)
    }

    /// Test support: the clock of the main turns runs `ms` ahead, so a turn runs long without
    /// waiting.
    #[cfg(any(test, feature = "test-support"))]
    pub fn skew_clock_for_test(&mut self, ms: u64) {
        self.threads.clock_skew_ms = self.threads.clock_skew_ms.saturating_add(ms);
    }

    /// The hidden main row of a Threads Mono, made now when it does not exist yet: its session
    /// is made when the first message is sent (like a thread's), from `choice` or else the
    /// Mono's own chat defaults. The row is stored with the session. `None` for a Single Mono.
    pub(super) fn ensure_main_row(
        &mut self,
        mono: &str,
        choice: Option<threads::ChatChoice>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let entry = self.roster.get(mono)?;
        if entry.chat_type != ChatType::Threads {
            return None;
        }
        if let Some(main) = self.threads.mains.get(mono) {
            return Some(main.clone());
        }
        let title = format!("{} channel", entry.label());
        let row = MonoThread::new(
            mono,
            ThreadSource::Main,
            "You",
            "",
            ThreadStatus::Done,
            self.clock_ms(),
        );
        let id = row.id.clone();
        self.threads.mains.insert(mono.to_owned(), id.clone());
        self.threads
            .fresh
            .insert(id.clone(), threads::NewThread { row, title });
        if let Some(choice) = choice {
            self.threads.choices.insert(id.clone(), choice);
        }
        let _ = cx;
        Some(id)
    }

    /// A user's message for the main channel was queued: it gets its chat row (see
    /// `channel_main::chat_enqueued`).
    pub(super) fn chat_enqueued(
        &mut self,
        mono: &str,
        thread: &str,
        message: &str,
        text: &str,
        attachments: &[String],
        cx: &mut Context<Self>,
    ) {
        let mut host = MainHost::new(self, cx);
        channel_main::chat_enqueued(&mut host, mono, thread, message, text, attachments);
    }

    /// The main session starts the turn for `message`: its chat row stops being queued, and the
    /// turn is watched.
    pub(super) fn main_turn_started(
        &mut self,
        session: i64,
        message: &Message,
        rows_before: usize,
        cx: &mut Context<Self>,
    ) {
        let mut host = MainHost::new(self, cx);
        channel_main::main_turn_started(&mut host, session, message, rows_before);
    }

    /// The turn of `old` failed and its message was put back in the outbox as `new`: the row of
    /// the first try follows it, so the answer of the retried turn is stored in that row.
    pub(super) fn main_requeued(&mut self, mono: &str, old: &str, new: &str) {
        channel_main::main_requeued(self, mono, old, new);
    }

    /// Retry on a failed (or limited) chat message (see `channel_main::chat_retry`).
    pub fn chat_retry(&mut self, mono: &str, chat: &str, cx: &mut Context<Self>) {
        let mut host = MainHost::new(self, cx);
        channel_main::chat_retry(&mut host, mono, chat);
    }

    /// Dismiss on a failed (or limited) chat message (see `channel_main::chat_dismiss`).
    pub fn chat_dismiss(&mut self, mono: &str, chat: &str, cx: &mut Context<Self>) {
        let mut host = MainHost::new(self, cx);
        channel_main::chat_dismiss(&mut host, mono, chat);
    }

    /// The question of a chat row that needs input is asked in the main session: it opens, like
    /// a thread, where its approval and question cards can be answered.
    pub fn chat_open_session(&mut self, mono: &str, cx: &mut Context<Self>) {
        if let Some(main) = self.main_thread_id(mono).map(str::to_owned) {
            self.show_thread(&main, None, cx);
        }
    }

    /// The main session could not start the turn of `message` because its account is at its usage
    /// limit: the row of the message says so instead of "Working".
    pub(super) fn main_limited(&mut self, mono: &str, message: &Message, cx: &mut Context<Self>) {
        let mut host = MainHost::new(self, cx);
        channel_main::main_limited(&mut host, mono, message);
    }

    /// The main session's turn ended: the assistant's text of this turn becomes the answer of the
    /// chat row, with the status the turn ended in.
    pub(super) fn main_turn_finished(
        &mut self,
        session: i64,
        ok: bool,
        stopped: bool,
        cx: &mut Context<Self>,
    ) {
        let mut host = MainHost::new(self, cx);
        channel_main::main_turn_finished(&mut host, session, ok, stopped);
    }

    /// A main session's view changed during its turn: its chat row shows a question or a usage
    /// limit while there is one, and `Running` otherwise. Returns whether the row changed.
    pub(super) fn main_observe(&mut self, session: i64, cx: &mut Context<Self>) -> bool {
        let mut host = MainHost::new(self, cx);
        channel_main::main_observe(&mut host, session)
    }

    /// An app call of `session` counts toward its main turn: the nudge text comes back once (see
    /// `channel_main::main_nudge`).
    pub(super) fn main_nudge(&mut self, session: i64) -> Option<&'static str> {
        channel_main::main_nudge(self, session)
    }

    /// The thread a main turn put its work in, if it has one: the one the agent opened, else the
    /// one the app made for it.
    pub(super) fn main_turn_thread(&self, session: i64) -> Option<String> {
        channel_main::main_turn_thread(self, session)
    }

    /// The thread the work a main session starts reports to, never the main session itself (see
    /// `channel_main::main_launch_thread`).
    pub(super) fn main_launch_thread(
        &mut self,
        mono: &str,
        session: i64,
        title: &str,
        request: &str,
        create: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let mut host = MainHost::new(self, cx);
        channel_main::main_launch_thread(&mut host, mono, session, title, request, create)
    }

    /// What an app call of a main session returns besides its result: the thread the work it
    /// started reports to, and the nudge when its turn runs long.
    pub fn decorate_main_result(
        &mut self,
        call: &Call,
        result: Result<Value, String>,
    ) -> Result<Value, String> {
        let nudge = self
            .threads
            .nudges
            .remove(&(call.session, call.request_id.clone()));
        let reports_back = channel_main::reports_back(&call.action, &call.input);
        let attached = reports_back
            .then(|| self.main_turn_thread(call.session))
            .flatten();
        let Ok(value) = result else {
            return result;
        };
        Ok(channel_main::decorate_result(value, attached, nudge))
    }

    /// A `threads.*` app call of a Mono.
    pub(super) fn threads_call(&mut self, call: Call, mono: &Mono, cx: &mut Context<Self>) {
        if mono.chat_type != ChatType::Threads {
            self.finish_call(
                call,
                Err("Threads belong to a Threads Mono; this Mono has one chat".into()),
                cx,
            );
            return;
        }
        match call.action.as_str() {
            "threads.open" => {
                let result = self.threads_open(&mono.id, &call, cx);
                self.finish_call(call, result, cx);
            }
            "threads.send" => self.threads_send(call, mono.id.clone(), cx),
            _ => self.threads_read_call(call, mono.id.clone(), cx),
        }
    }

    /// `threads.open {title, brief}`: a `you` thread with a session of its own, whose first
    /// prompt is the brief. A main session that opens one does not need to be nudged any more,
    /// and the work it starts later in the turn reports into this thread.
    fn threads_open(
        &mut self,
        mono: &str,
        call: &Call,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let request = channel_main::open_request(&call.input)?;
        let thread = self.create_thread(mono, ThreadSource::You, "You", &request.title, cx);
        // The brief is the app's words to the thread, not ones the user typed.
        self.enqueue_in(
            mono,
            Some(thread.clone()),
            mono::new_id(),
            request.brief,
            Vec::new(),
            true,
            cx,
        );
        channel_main::thread_opened(self, call.session, &thread);
        Ok(json!({"threadId": thread, "title": request.title, "status": "running"}))
    }

    /// `threads.send {threadId, prompt}`: the prompt goes into the session of one of the Mono's
    /// threads (loaded when it is not). The thread must exist and be the Mono's; a chat message
    /// of the channel is no thread.
    fn threads_send(&mut self, call: Call, mono: String, cx: &mut Context<Self>) {
        let request = match channel_main::send_request(&call.input) {
            Ok(request) => request,
            Err(error) => {
                self.finish_call(call, Err(error), cx);
                return;
            }
        };
        let written = self.save_reporting(cx);
        let store = self.store.clone();
        let queue = self.threads.ops.clone();
        let thread = request.thread_id.clone();
        let owner = mono.clone();
        cx.spawn(async move |this, cx| {
            // The rows queued so far are on disk first, so a thread made a moment ago is found.
            let _ = written.recv().await;
            let found = cx.background_executor().spawn(async move {
                let db = locked(&store)?;
                let row = threads::row_of_thread(&db, &queue, &thread);
                match row {
                    Some(row) if row.mono_id == owner && row.source != ThreadSource::Main => {
                        Ok(row)
                    }
                    _ => Err("No thread of yours has that id. Run threads.list".to_owned()),
                }
            });
            let found = found.await;
            let _ = this.update(cx, |this, cx| {
                let result = found.and_then(|row| {
                    if row.source == ThreadSource::Chat {
                        return Err(
                            "That is a message of the channel, not a thread. Answer it in the channel"
                                .to_owned(),
                        );
                    }
                    this.enqueue_in(
                        &mono,
                        Some(row.id.clone()),
                        mono::new_id(),
                        request.prompt,
                        Vec::new(),
                        true,
                        cx,
                    );
                    Ok(json!({"sent": true, "threadId": row.id}))
                });
                this.finish_call(call, result, cx);
            });
        })
        .detach();
    }

    /// `threads.list` and `threads.read`: read from the store once the queued rows are written.
    fn threads_read_call(&mut self, call: Call, mono: String, cx: &mut Context<Self>) {
        let list = call.action == "threads.list";
        let parsed = if list {
            channel_main::list_request(&call.input).map(|r| (Some(r), None))
        } else {
            channel_main::read_request(&call.input).map(|r| (None, Some(r)))
        };
        let (list_request, read_request) = match parsed {
            Ok(parsed) => parsed,
            Err(error) => {
                self.finish_call(call, Err(error), cx);
                return;
            }
        };
        let written = self.save_reporting(cx);
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let _ = written.recv().await;
            let work = cx.background_executor().spawn(async move {
                let db = locked(&store)?;
                let conn = store::open(&db).ok_or("The thread store is unavailable")?;
                if let Some(request) = list_request {
                    return list_threads(&db, &conn, &mono, request);
                }
                match read_request {
                    Some(request) => read_thread(&db, &conn, &mono, &request),
                    None => Err("Unknown app action. Run app help".into()),
                }
            });
            let result = work.await;
            let _ = this.update(cx, |this, cx| this.finish_call(call, result, cx));
        })
        .detach();
    }
}

impl channel_main::ChannelState for Monos {
    fn now_ms(&self) -> u64 {
        self.clock_ms()
    }

    fn turns(&self) -> &HashMap<i64, MainTurn> {
        &self.threads.main_turns
    }

    fn turns_mut(&mut self) -> &mut HashMap<i64, MainTurn> {
        &mut self.threads.main_turns
    }

    fn chat_rows(&self) -> &HashMap<String, MonoThread> {
        &self.threads.chat_rows
    }

    fn aliases(&self) -> &HashMap<String, String> {
        &self.threads.chat_aliases
    }

    fn aliases_mut(&mut self) -> &mut HashMap<String, String> {
        &mut self.threads.chat_aliases
    }

    fn find_row(&self, mono: &str, id: &str) -> Option<MonoThread> {
        self.thread_row(mono, id)
    }

    /// Every loaded copy of the chat row `chat` names `message` as the message that carries it.
    fn point_chat_at(&mut self, mono: &str, chat: &str, message: &str) {
        let set = |row: &mut MonoThread| {
            if row.id == chat {
                row.source_ref = Some(message.to_owned());
            }
        };
        if let Some(row) = self.threads.chat_rows.get_mut(chat) {
            set(row);
        }
        if let Some(row) = self.thread_ui.rows.get_mut(chat) {
            set(row);
        }
        if let Some(state) = self.threads.channels.get_mut(mono) {
            state.loaded.iter_mut().for_each(set);
            state.hits.iter_mut().for_each(|hit| set(&mut hit.thread));
        }
    }

    fn write(&mut self, write: ChatWrite) {
        self.push_thread_op(match write {
            ChatWrite::Insert(row) => threads::ThreadOp::Insert(row),
            ChatWrite::Start { chat } => threads::ThreadOp::ChatStart { thread: chat },
            ChatWrite::Message { chat, message } => threads::ThreadOp::ChatMessage {
                thread: chat,
                message,
            },
            ChatWrite::Requeue { chat, message } => threads::ThreadOp::ChatRequeue {
                thread: chat,
                message,
            },
            ChatWrite::Finish {
                chat,
                reply,
                status,
            } => threads::ThreadOp::ChatFinish {
                thread: chat,
                reply,
                status,
            },
        });
    }
}

/// The [`ChannelHost`] of a Threads Mono: the manager and the context its views are redrawn in.
/// The state it owns is reached through [`channel_main::ChannelState`] on `Monos`.
struct MainHost<'a, 'b> {
    monos: &'a mut Monos,
    cx: &'a mut Context<'b, Monos>,
}

impl<'a, 'b> MainHost<'a, 'b> {
    fn new(monos: &'a mut Monos, cx: &'a mut Context<'b, Monos>) -> Self {
        Self { monos, cx }
    }
}

impl channel_main::ChannelState for MainHost<'_, '_> {
    fn now_ms(&self) -> u64 {
        self.monos.now_ms()
    }

    fn turns(&self) -> &HashMap<i64, MainTurn> {
        self.monos.turns()
    }

    fn turns_mut(&mut self) -> &mut HashMap<i64, MainTurn> {
        self.monos.turns_mut()
    }

    fn chat_rows(&self) -> &HashMap<String, MonoThread> {
        self.monos.chat_rows()
    }

    fn aliases(&self) -> &HashMap<String, String> {
        self.monos.aliases()
    }

    fn aliases_mut(&mut self) -> &mut HashMap<String, String> {
        self.monos.aliases_mut()
    }

    fn find_row(&self, mono: &str, id: &str) -> Option<MonoThread> {
        self.monos.find_row(mono, id)
    }

    fn point_chat_at(&mut self, mono: &str, chat: &str, message: &str) {
        self.monos.point_chat_at(mono, chat, message);
    }

    fn write(&mut self, write: ChatWrite) {
        self.monos.write(write);
    }
}

impl ChannelHost for MainHost<'_, '_> {
    fn new_message_id(&mut self) -> String {
        mono::new_id()
    }

    fn mono_of_session(&self, session: i64) -> Option<String> {
        self.monos
            .threads
            .live
            .get(&session)
            .map(|live| live.mono.clone())
    }

    fn main_thread(&self, mono: &str) -> Option<String> {
        self.monos.main_thread_id(mono).map(str::to_owned)
    }

    /// Whether the main session of `thread` has a turn running or about to run.
    fn main_busy(&self, thread: &str) -> bool {
        let Some(session) = self.monos.session_of_thread(thread) else {
            return false;
        };
        self.monos.inflight.contains_key(&session)
            || self
                .monos
                .chats
                .get(&session)
                .is_some_and(|view| view.read(self.cx).busy)
    }

    fn running_message(&self, mono: &str) -> Option<String> {
        let session = self.monos.main_session(mono)?;
        self.monos
            .inflight
            .get(&session)
            .map(|sent| sent.id.clone())
    }

    fn with_view<R>(&self, session: i64, read: impl FnOnce(&[Row], bool, bool) -> R) -> Option<R> {
        let view = self.monos.chats.get(&session)?.read(self.cx);
        Some(read(
            view.mono_rows(self.cx),
            view.mono_usage_limited(),
            view.needs_approval(),
        ))
    }

    fn shift_count(&mut self, mono: &str, status: ThreadStatus, unread: bool, add: bool) {
        let counts = self
            .monos
            .threads
            .counts
            .entry(mono.to_owned())
            .or_default();
        threads::shift(counts, status, unread, add);
    }

    fn row_stored(&mut self, row: &MonoThread) {
        self.monos
            .threads
            .chat_rows
            .insert(row.id.clone(), row.clone());
        self.monos.channel_insert(row, self.cx);
    }

    fn row_changed(&mut self, row: &MonoThread, settled: bool) {
        if settled {
            self.monos.threads.chat_rows.remove(&row.id);
        } else {
            self.monos
                .threads
                .chat_rows
                .insert(row.id.clone(), row.clone());
        }
        self.monos.channel_chat_changed(row, self.cx);
    }

    fn flush_writes(&mut self) {
        self.monos.flush_thread_ops(self.cx);
    }

    fn outbox(&self, mono: &str) -> &[Message] {
        self.monos
            .roster
            .get(mono)
            .map_or(&[], |mono| mono.outbox.as_slice())
    }

    fn release_outbox(&mut self, mono: &str, message: &str) {
        self.monos.queue_changed(mono, message, false, self.cx);
    }

    fn discard_outbox(&mut self, mono: &str, message: &str) {
        self.monos.queue_changed(mono, message, true, self.cx);
    }

    fn send_again(
        &mut self,
        mono: &str,
        thread: &str,
        message: String,
        text: String,
        attachments: Vec<String>,
    ) {
        self.monos.enqueue_in(
            mono,
            Some(thread.to_owned()),
            message,
            text,
            attachments,
            false,
            self.cx,
        );
    }

    fn open_seeded_thread(&mut self, mono: &str, title: &str, seed: String) -> String {
        let thread = self.monos.create_thread_in(
            mono,
            ThreadSource::You,
            "You",
            title,
            None,
            ThreadStatus::Done,
            self.cx,
        );
        self.monos
            .hold_post(mono, &thread, "mono-system", seed, self.cx);
        thread
    }
}

/// How many threads of a list get their last reply read from the transcript (each read loads one).
const LAST_REPLY_READS: usize = 8;

/// The result of `threads.list`: the threads of the Mono (the channel's chat messages are not
/// threads, the store query leaves them out, the agent already has them in its own conversation),
/// newest activity first. A thread
/// that keeps its replies in a session gets the last one as an excerpt, for the newest few.
fn list_threads(
    db: &monocode_core::store::Store,
    conn: &store::Connection,
    mono: &str,
    request: channel_main::ListRequest,
) -> Result<Value, String> {
    let mut summaries = channel_main::thread_summaries(conn, mono, request.status, request.limit)?;
    let mut reads = 0;
    for summary in &mut summaries {
        if summary.last_reply_excerpt.is_some() || reads >= LAST_REPLY_READS {
            continue;
        }
        let Some(session) = store::get(conn, &summary.id)?.and_then(|row| row.session_id) else {
            continue;
        };
        reads += 1;
        if let Ok(transcript) = db.load(session) {
            let last = monocode_core::response::final_prose(&transcript.rows);
            if !last.trim().is_empty() {
                summary.last_reply_excerpt = Some(channel_main::clip(
                    &last,
                    channel_main::SUMMARY_EXCERPT_CHARS,
                ));
            }
        }
    }
    Ok(channel_main::to_json(&summaries))
}

/// The result of `threads.read`: the end of the thread's conversation, user and assistant text
/// only (a prompt the app sent to the thread reads as `System`), at most `max_chars` characters.
fn read_thread(
    db: &monocode_core::store::Store,
    conn: &store::Connection,
    mono: &str,
    request: &channel_main::ReadRequest,
) -> Result<Value, String> {
    let row = channel_main::owned_thread(conn, mono, &request.thread_id)?;
    let text = if row.source == ThreadSource::Chat {
        channel_main::chat_read_text(&row)
    } else if let Some(session) = row.session_id {
        channel_main::transcript_read_text(&db.load(session)?.rows)
    } else {
        channel_main::root_read_text(&row)
    };
    let (text, truncated) = channel_main::tail_chars(text, request.max_chars);
    Ok(json!({
        "threadId": row.id,
        "title": channel_main::read_title(&row),
        "status": row.status,
        "truncated": truncated,
        "text": text,
    }))
}
