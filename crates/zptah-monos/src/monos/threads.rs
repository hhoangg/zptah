//! The Monos' per-thread state (spec 5, 6, 10.5, 14): which views are loaded, how each thread's
//! status and unread mark follow its view, the cached counts per Mono and the writes that keep
//! `mono_threads` current. Single and Threads Monos share all of it (V3): a Single Mono is a Mono
//! with one permanent thread, so its numbers are the same code with N = 1.
use super::*;
use monocode_core::mono::{
    ChatType,
    threads::{
        self as store, LiveState, MonoThread, RouteEvent, Target, ThreadCounts, ThreadSource,
        ThreadStatus,
    },
};
use std::cell::RefCell;

/// Longest title of a thread's session (6).
const TITLE_CHARS: usize = 60;

/// A loaded thread view: its Mono and thread id. The id is `None` for a Single Mono before its
/// permanent row is known; every write of a thread with a session goes by session id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveThread {
    pub mono: String,
    pub thread: Option<String>,
}

/// What the app last knew of a thread, to tell what changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadMeta {
    pub status: ThreadStatus,
    pub unread: bool,
    pub seen_rows: usize,
    pub replies: u64,
    /// The latest turn failed (cleared when the next one starts).
    pub failed: bool,
}
impl Default for ThreadMeta {
    fn default() -> Self {
        Self {
            status: ThreadStatus::Done,
            unread: false,
            seen_rows: 0,
            replies: 0,
            failed: false,
        }
    }
}
impl ThreadMeta {
    pub(super) fn of_row(row: &MonoThread) -> Self {
        Self {
            status: row.status,
            unread: row.unread,
            seen_rows: row.seen_rows as usize,
            replies: row.reply_count,
            failed: row.status == ThreadStatus::Failed,
        }
    }
}

/// The error of opening a thread whose row no longer exists.
pub const THREAD_GONE: &str = "This thread no longer exists.";

/// The thread writes not yet applied, shared with the writer chain.
pub type OpQueue = std::sync::Arc<std::sync::Mutex<Vec<ThreadOp>>>;

/// Puts back, in front of what was queued since, the ops a write did not apply.
pub fn requeue(queue: &OpQueue, unapplied: Vec<ThreadOp>) {
    if !unapplied.is_empty() {
        queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .splice(0..0, unapplied);
    }
}

/// Takes every queued op (called in the writer chain, once the writes before it are done).
pub fn take_queued(queue: &OpQueue) -> Vec<ThreadOp> {
    std::mem::take(&mut *queue.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A write for the ordered writer chain of `save_reporting`.
pub enum ThreadOp {
    Insert(MonoThread),
    Live(LiveState),
    SetSession {
        thread: String,
        session: i64,
    },
    /// The Mono was deleted: its rows go, and the sessions they owned when `delete_sessions`
    /// (a Single Mono's chat session stays saved and hidden).
    DeleteMono {
        mono: String,
        sessions: Vec<i64>,
        delete_sessions: bool,
    },
}

/// A thread whose session is being made.
#[derive(Clone)]
pub struct NewThread {
    pub row: MonoThread,
    pub title: String,
    pub seed: Option<String>,
}

#[derive(Default)]
pub struct ThreadState {
    /// Session id to thread, for the loaded views.
    pub live: HashMap<i64, LiveThread>,
    pub meta: HashMap<i64, ThreadMeta>,
    /// Counts per Mono, adjusted in memory on every change (14.3).
    pub counts: HashMap<String, ThreadCounts>,
    /// The writes waiting for the writer chain. The chain drains it itself, after the writes
    /// before it, so a failed save cannot be overtaken by the ops a later save would carry.
    pub ops: OpQueue,
    pub subs: HashMap<i64, Vec<Subscription>>,
    /// Threads whose rows are not stored yet, by thread id.
    pub fresh: HashMap<String, NewThread>,
    /// Threads open in a view (they stay loaded and count as seen).
    pub pinned: HashSet<i64>,
    /// The Mono of every thread session seen this run (kept after its view is unloaded).
    pub owners: HashMap<i64, String>,
    /// Sessions the index said belong to no thread.
    foreign: RefCell<HashSet<i64>>,
    /// Sessions the index said belong to a thread, so a list does not ask the store again.
    indexed: RefCell<HashMap<i64, LiveThread>>,
}

/// What a Mono shows of its threads: the sidebar row and the dock read this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MonoSummary {
    /// "idle", "working" or "needs-you", as `mono_status` says it for one chat.
    pub state: &'static str,
    pub running: u64,
    pub needs_input: u64,
    pub failed: u64,
    /// Unread threads (Threads) or unread replies (Single, today's number).
    pub unread: usize,
}

/// Where a message goes: the thread it was written for.
pub fn belongs(mono: &Mono, thread: Option<&str>, message: &Message) -> bool {
    match mono.chat_type {
        ChatType::Single => {
            message.thread.is_none() || (thread.is_some() && message.thread.as_deref() == thread)
        }
        ChatType::Threads => message.thread.is_some() && message.thread.as_deref() == thread,
    }
}

/// An assistant row that counts as a reply, as the sidebar always counted them.
fn is_reply(row: &monocode_core::transcript::Row) -> bool {
    row.role == "assistant" && row.first && !row.text.trim().is_empty()
}

pub(super) fn shift(counts: &mut ThreadCounts, status: ThreadStatus, unread: bool, add: bool) {
    let apply = |n: &mut u64| {
        *n = if add { *n + 1 } else { n.saturating_sub(1) };
    };
    match status {
        ThreadStatus::Running => apply(&mut counts.running),
        ThreadStatus::NeedsInput => apply(&mut counts.needs_input),
        ThreadStatus::Failed => apply(&mut counts.failed),
        ThreadStatus::Done | ThreadStatus::Quiet => {}
    }
    if unread {
        apply(&mut counts.unread);
    }
}

impl Monos {
    /// The permanent thread's view of a Single Mono. A Threads Mono has none.
    pub fn single_chat(&self, mono: &str) -> Option<&Entity<Conversation>> {
        let mono = self.roster.get(mono)?;
        if mono.chat_type != ChatType::Single {
            return None;
        }
        self.chats.get(&mono.session_id?)
    }
    /// Every loaded view of a Mono's threads.
    pub fn views_of(&self, mono: &str) -> Vec<(i64, Entity<Conversation>)> {
        let mut views: Vec<_> = self
            .threads
            .live
            .iter()
            .filter(|(_, live)| live.mono == mono)
            .filter_map(|(session, _)| Some((*session, self.chats.get(session)?.clone())))
            .collect();
        views.sort_by_key(|(session, _)| *session);
        views
    }
    /// Whether any loaded thread of the Mono has a turn running.
    pub fn mono_busy(&self, mono: &str, cx: &App) -> bool {
        self.views_of(mono)
            .iter()
            .any(|(_, view)| view.read(cx).busy)
    }
    /// A message of the Mono being sent now, if any (one per running thread).
    pub fn mono_inflight(&self, mono: &str) -> Option<&Message> {
        let mut sessions: Vec<_> = self
            .threads
            .live
            .iter()
            .filter(|(_, live)| live.mono == mono)
            .map(|(session, _)| *session)
            .collect();
        sessions.sort_unstable();
        sessions
            .iter()
            .find_map(|session| self.inflight.get(session))
    }
    /// The thread a session belongs to: the loaded views first, a Single Mono's own session next,
    /// then the `session_id` index of the store (only a Threads Mono has threads beyond those).
    pub fn thread_of_session(&self, session: i64) -> Option<LiveThread> {
        if let Some(live) = self.threads.live.get(&session) {
            return Some(live.clone());
        }
        if let Some(mono) = self.roster.of_session(session) {
            return Some(LiveThread {
                mono: mono.id.clone(),
                thread: None,
            });
        }
        if !self
            .roster
            .monos
            .iter()
            .any(|m| m.chat_type == ChatType::Threads)
            || self.threads.foreign.borrow().contains(&session)
        {
            return None;
        }
        if let Some(known) = self.threads.indexed.borrow().get(&session) {
            return Some(known.clone());
        }
        let row = locked(&self.store)
            .ok()
            .and_then(|db| store::open(&db))
            .and_then(|conn| store::by_session(&conn, session).ok().flatten());
        match row {
            Some(row) => {
                let found = LiveThread {
                    mono: row.mono_id,
                    thread: Some(row.id),
                };
                self.threads
                    .indexed
                    .borrow_mut()
                    .insert(session, found.clone());
                Some(found)
            }
            None => {
                self.threads.foreign.borrow_mut().insert(session);
                None
            }
        }
    }
    /// The Mono that owns a session as a chat of its own: its permanent session or a thread's.
    pub fn mono_of_session(&self, session: i64) -> Option<&Mono> {
        self.roster
            .of_thread_session(session, |id| self.thread_of_session(id).map(|l| l.mono))
    }
    /// The counts of a Mono's threads (14.3).
    pub fn thread_counts(&self, mono: &str) -> ThreadCounts {
        self.threads.counts.get(mono).copied().unwrap_or_default()
    }
    /// What the sidebar row and the dock show of a Mono. A Single Mono shows today's numbers
    /// (its running state and its unread replies); a Threads Mono, its thread counts.
    pub fn mono_summary(&self, mono: &Mono, cx: &App) -> MonoSummary {
        let active = self.active.as_deref() == Some(&mono.id);
        match mono.chat_type {
            ChatType::Single => {
                let chat = self.single_chat(&mono.id).map(|c| c.read(cx));
                let state = match chat.map(|c| c.mono_status()) {
                    Some("needs-you") => "needs-you",
                    Some("working") => "working",
                    _ => "idle",
                };
                let unread = if active {
                    0
                } else {
                    chat.map_or(0, |c| {
                        c.mono_rows(cx)
                            .iter()
                            .skip(mono.seen_rows)
                            .filter(|r| is_reply(r))
                            .count()
                    })
                };
                MonoSummary {
                    state,
                    running: (state == "working") as u64,
                    needs_input: (state == "needs-you") as u64,
                    failed: 0,
                    unread,
                }
            }
            ChatType::Threads => {
                let counts = self.thread_counts(&mono.id);
                let state = if counts.needs_input > 0 {
                    "needs-you"
                } else if counts.running > 0 {
                    "working"
                } else {
                    "idle"
                };
                MonoSummary {
                    state,
                    running: counts.running,
                    needs_input: counts.needs_input,
                    failed: counts.failed,
                    unread: counts.unread as usize,
                }
            }
        }
    }

    /// Ids standing for the threads of a Mono whose latest turn failed (the dock's failed
    /// signal treats them like failed launches).
    pub(super) fn failed_thread_ids(&self, mono: &str) -> Vec<String> {
        self.threads
            .owners
            .iter()
            .filter(|(session, owner)| {
                owner.as_str() == mono
                    && self
                        .threads
                        .meta
                        .get(session)
                        .is_some_and(|meta| meta.status == ThreadStatus::Failed)
            })
            .map(|(session, _)| format!("thread:{session}"))
            .collect()
    }

    /// Reads the counts of every Mono from the store (at start, and after a Mono is added).
    pub fn load_thread_counts(&mut self) {
        let Ok(db) = locked(&self.store) else {
            return;
        };
        let Some(conn) = store::open(&db) else {
            return;
        };
        for mono in &self.roster.monos {
            if let Ok(counts) = store::counts(&conn, &mono.id) {
                self.threads.counts.insert(mono.id.clone(), counts);
            }
        }
    }

    /// Test support: a thread's view is let go, as when it goes idle.
    #[cfg(any(test, feature = "test-support"))]
    pub fn drop_thread_view_for_test(&mut self, session: i64) {
        self.drop_thread_view(session);
    }
    /// Test support: the Mono's permanent thread is not loaded any more.
    #[cfg(any(test, feature = "test-support"))]
    pub fn drop_chat_for_test(&mut self, mono: &str) {
        if let Some(session) = self.roster.get(mono).and_then(|m| m.session_id) {
            self.drop_thread_view(session);
        }
    }
    /// Test support: forget the route the Mono's permanent thread was last seen on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn forget_route_for_test(&mut self, mono: &str) {
        if let Some(session) = self.roster.get(mono).and_then(|m| m.session_id) {
            self.routes.remove(&session);
        }
    }
    /// Test support: the Mono's permanent thread is sending `message`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_inflight_for_test(&mut self, mono: impl AsRef<str>, message: Message) {
        if let Some(session) = self.roster.get(mono.as_ref()).and_then(|m| m.session_id) {
            self.inflight.insert(session, message);
        }
    }

    /// Writes the thread ops now (a save does it in the writer chain).
    fn thread_ops_pending(&self) -> bool {
        !self
            .threads
            .ops
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    /// Records the view of a thread that was just loaded or made.
    pub(super) fn thread_attach(
        &mut self,
        session: i64,
        live: LiveThread,
        row: Option<&MonoThread>,
        mono_seen: Option<usize>,
    ) {
        self.threads.owners.insert(session, live.mono.clone());
        // A session looked up before its row was written is not foreign any more.
        self.threads.foreign.borrow_mut().remove(&session);
        self.threads.live.insert(session, live);
        if let std::collections::hash_map::Entry::Vacant(slot) = self.threads.meta.entry(session) {
            let mut meta = row.map_or_else(ThreadMeta::default, ThreadMeta::of_row);
            // A Single Mono's own unread mark is what the phone reads (5.2).
            if let Some(seen) = mono_seen {
                meta.seen_rows = seen;
            }
            slot.insert(meta);
        }
    }

    /// Whether the user is looking at the thread now (a Single Mono is seen while it is the open
    /// one; a thread, while its page is open).
    fn thread_seen_now(&self, session: i64, live: &LiveThread) -> bool {
        match self.roster.get(&live.mono).map(|m| m.chat_type) {
            Some(ChatType::Single) => self.active.as_deref() == Some(live.mono.as_str()),
            _ => self.threads.pinned.contains(&session),
        }
    }

    /// Brings a thread's status, unread mark and counts in step with its view. `finished` says a
    /// turn just ended and whether it failed. Returns whether anything changed.
    pub(super) fn thread_observe(
        &mut self,
        session: i64,
        turn_failed: Option<bool>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(live) = self.threads.live.get(&session).cloned() else {
            return false;
        };
        let Some(view) = self.chats.get(&session).cloned() else {
            return false;
        };
        let seen = self.thread_seen_now(session, &live);
        let single = self.roster.get(&live.mono).map(|m| m.chat_type) == Some(ChatType::Single);
        let view = view.read(cx);
        let rows = view.mono_rows(cx);
        let row_count = rows.len();
        let replies = rows.iter().filter(|r| is_reply(r)).count() as u64;
        let state = view.mono_status();
        let before = self.threads.meta.get(&session).copied().unwrap_or_default();
        let mut meta = before;
        if let Some(failed) = turn_failed {
            meta.failed = failed;
        }
        if seen {
            meta.seen_rows = row_count;
            meta.unread = false;
        } else {
            meta.unread = rows.iter().skip(meta.seen_rows).any(is_reply);
        }
        meta.replies = replies;
        let running = self.inflight.contains_key(&session);
        meta.status = match state {
            "needs-you" => ThreadStatus::NeedsInput,
            "working" => ThreadStatus::Running,
            _ if running => ThreadStatus::Running,
            _ if meta.failed => ThreadStatus::Failed,
            _ if single || replies > 0 => ThreadStatus::Done,
            _ => ThreadStatus::Quiet,
        };
        if meta == before {
            return false;
        }
        self.threads.meta.insert(session, meta);
        let counts = self.threads.counts.entry(live.mono.clone()).or_default();
        shift(counts, before.status, before.unread, false);
        shift(counts, meta.status, meta.unread, true);
        // A Single Mono's own unread mark stays what the phone reads (5.2).
        if single && let Some(mono) = self.roster.get_mut(&live.mono) {
            mono.seen_rows = meta.seen_rows;
        }
        let activity = (meta.status != before.status || meta.replies != before.replies)
            .then(monocode_core::time::now_ms);
        self.push_thread_op(ThreadOp::Live(LiveState {
            session,
            status: meta.status,
            unread: meta.unread,
            seen_rows: meta.seen_rows as u64,
            reply_count: meta.replies,
            activity_at: activity,
        }));
        true
    }

    /// The user opened the thread: everything in it is read (10.3).
    pub fn thread_seen(&mut self, session: i64, cx: &mut Context<Self>) {
        let Some(live) = self.threads.live.get(&session).cloned() else {
            return;
        };
        let Some(view) = self.chats.get(&session).cloned() else {
            return;
        };
        let count = view.read(cx).mono_rows(cx).len();
        let before = self.threads.meta.get(&session).copied().unwrap_or_default();
        let mut meta = before;
        meta.seen_rows = count;
        meta.unread = false;
        if meta != before {
            self.threads.meta.insert(session, meta);
            let counts = self.threads.counts.entry(live.mono.clone()).or_default();
            shift(counts, before.status, before.unread, false);
            shift(counts, meta.status, meta.unread, true);
            self.push_thread_op(ThreadOp::Live(LiveState {
                session,
                status: meta.status,
                unread: false,
                seen_rows: count as u64,
                reply_count: meta.replies,
                activity_at: None,
            }));
        }
        if let Some(mono) = self.roster.get_mut(&live.mono)
            && mono.chat_type == ChatType::Single
        {
            mono.seen_rows = count;
        }
    }

    /// Keeps a thread loaded while a view shows it (and counts it as seen).
    #[cfg(any(test, feature = "test-support"))]
    pub fn pin_thread(&mut self, session: i64, cx: &mut Context<Self>) {
        self.threads.pinned.insert(session);
        self.thread_seen(session, cx);
        if self.thread_ops_pending() {
            self.save(cx);
        }
    }
    /// A view closed: an idle thread unloads now (14.6).
    pub fn unpin_thread(&mut self, session: i64, cx: &mut Context<Self>) {
        self.threads.pinned.remove(&session);
        self.unload_if_idle(session, cx);
    }

    /// A thread's last known state goes (its session is gone): its share of the counts too.
    pub(super) fn forget_thread_meta(&mut self, mono: &str, session: i64) {
        self.threads.owners.remove(&session);
        if let Some(meta) = self.threads.meta.remove(&session) {
            let counts = self.threads.counts.entry(mono.to_owned()).or_default();
            shift(counts, meta.status, meta.unread, false);
        }
    }

    /// Drops a thread's view, its subscriptions and what hangs on it. The counts and the last
    /// meta stay (the store knows the rest).
    pub(super) fn drop_thread_view(&mut self, session: i64) -> Option<Entity<Conversation>> {
        self.threads.live.remove(&session);
        self.threads.subs.remove(&session);
        self.threads.pinned.remove(&session);
        self.browser_ui.approval.forget_session(session);
        self.inflight.remove(&session);
        self.routes.remove(&session);
        self.chats.remove(&session)
    }

    /// 14.6: only a thread with a turn running, a question waiting or a view open keeps its
    /// conversation. A Single Mono's permanent thread stays loaded as it always did.
    pub(super) fn unload_if_idle(&mut self, session: i64, cx: &mut Context<Self>) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if self.keep_idle_threads {
            return false;
        }
        let Some(live) = self.threads.live.get(&session).cloned() else {
            return false;
        };
        let Some(mono) = self.roster.get(&live.mono) else {
            return false;
        };
        if mono.chat_type != ChatType::Threads
            || self.threads.pinned.contains(&session)
            || self.inflight.contains_key(&session)
            || mono
                .outbox
                .iter()
                .any(|m| belongs(mono, live.thread.as_deref(), m))
        {
            return false;
        }
        let Some(view) = self.chats.get(&session) else {
            return false;
        };
        let idle = {
            let view = view.read(cx);
            view.mono_settled() && view.mono_status() == "idle"
        };
        if !idle {
            return false;
        }
        self.drop_thread_view(session);
        true
    }

    /// Makes the row of a new thread and starts opening its session (6). The message waits in the
    /// outbox for the view. Returns the thread id.
    pub(super) fn create_thread(
        &mut self,
        mono: &str,
        source: ThreadSource,
        author: &str,
        text: &str,
        seed: Option<String>,
        cx: &mut Context<Self>,
    ) -> String {
        let mut row = MonoThread::new(
            mono,
            source,
            author,
            text,
            ThreadStatus::Running,
            monocode_core::time::now_ms(),
        );
        if let Some(seed) = &seed {
            row.root_body = Some(seed.clone());
        }
        let id = row.id.clone();
        let title: String = text.chars().take(TITLE_CHARS).collect();
        self.threads
            .fresh
            .insert(id.clone(), NewThread { row, title, seed });
        self.open_thread(mono, OpenThread::Thread(id.clone()), cx);
        id
    }

    /// Where an event of a Mono lands, through the one rule of the spec (7). A Threads Mono's
    /// new root threads are made here.
    pub(super) fn route_event(
        &mut self,
        mono: &str,
        event: RouteEvent,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Option<Option<String>> {
        let chat_type = self.roster.get(mono)?.chat_type;
        let single = (chat_type == ChatType::Single)
            .then(|| self.single_thread_id(mono))
            .flatten();
        match store::resolve_target(chat_type, single.as_deref(), &event) {
            Target::Existing(id) => Some((chat_type == ChatType::Threads).then_some(id)),
            Target::NeedsSingle => Some(None),
            Target::NewRoot { source, author } => Some(Some(
                self.create_thread(mono, source, &author, text, None, cx),
            )),
        }
    }

    /// The id of a Single Mono's permanent thread, when its view is loaded and knows it.
    pub fn single_thread_id(&self, mono: &str) -> Option<String> {
        let session = self.roster.get(mono)?.session_id?;
        self.threads.live.get(&session)?.thread.clone()
    }

    /// The threads of the Mono that have messages waiting but no view: they are loaded now.
    pub(super) fn ensure_threads_for_outbox(&mut self, mono: &str, cx: &mut Context<Self>) {
        let Some(m) = self.roster.get(mono) else {
            return;
        };
        if m.chat_type != ChatType::Threads {
            return;
        }
        let mut wanted: Vec<String> = Vec::new();
        for message in &m.outbox {
            if let Some(thread) = &message.thread
                && !wanted.contains(thread)
            {
                wanted.push(thread.clone());
            }
        }
        for thread in wanted {
            let loaded = self
                .threads
                .live
                .values()
                .any(|l| l.thread.as_deref() == Some(thread.as_str()));
            if !loaded && !self.loading_chats.contains(&thread) {
                self.open_thread(mono, OpenThread::Thread(thread), cx);
            }
        }
    }

    pub(super) fn push_thread_op(&self, op: ThreadOp) {
        self.threads
            .ops
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(op);
    }

    /// Saves when thread writes are waiting.
    pub(super) fn flush_thread_ops(&mut self, cx: &mut Context<Self>) {
        if self.thread_ops_pending() {
            self.save(cx);
        }
    }

    /// The thread a message was written for has no row any more: its queued messages are
    /// re-targeted (7). A Single Mono's go to the permanent thread, a Threads Mono's to one new
    /// root thread, so nothing opens the missing thread again.
    pub(super) fn thread_gone(&mut self, mono: &str, thread: &str, cx: &mut Context<Self>) {
        let Some(m) = self.roster.get(mono) else {
            return;
        };
        let chat_type = m.chat_type;
        let first = m
            .outbox
            .iter()
            .find(|q| q.thread.as_deref() == Some(thread))
            .map(|q| q.text.clone());
        let Some(text) = first else {
            return;
        };
        let target = match chat_type {
            ChatType::Single => None,
            ChatType::Threads => self
                .route_event(mono, RouteEvent::UserMain, &text, cx)
                .flatten(),
        };
        if let Some(m) = self.roster.get_mut(mono) {
            for message in m
                .outbox
                .iter_mut()
                .filter(|q| q.thread.as_deref() == Some(thread))
            {
                message.thread = target.clone();
            }
        }
        self.save(cx);
    }

    /// A Mono left: its thread state goes.
    pub(super) fn forget_threads(&mut self, mono: &str) {
        self.threads.counts.remove(mono);
        self.threads.indexed.borrow_mut().clear();
        let sessions: Vec<i64> = self
            .threads
            .live
            .iter()
            .filter(|(_, l)| l.mono == mono)
            .map(|(s, _)| *s)
            .collect();
        for session in sessions {
            self.drop_thread_view(session);
        }
        // What an unloaded thread of the Mono left behind goes too.
        let owned: Vec<i64> = self
            .threads
            .owners
            .iter()
            .filter(|(_, owner)| owner.as_str() == mono)
            .map(|(session, _)| *session)
            .collect();
        for session in owned {
            self.threads.owners.remove(&session);
            self.threads.meta.remove(&session);
        }
    }
}

/// What a thread's session load found.
pub struct Loaded {
    pub summary: Session,
    /// Set for a session made now.
    pub settings: Option<Settings>,
    pub delivered: Vec<String>,
    pub row: Option<MonoThread>,
}

/// What `open_thread` opens.
pub enum OpenThread {
    /// The permanent thread of a Single Mono (its `Mono.session_id`, made on first use).
    Single,
    /// A thread by id: an existing one, or one `create_thread` made.
    Thread(String),
}

/// What `apply_ops` did besides the rows.
#[derive(Default)]
pub struct Applied {
    /// Sessions a delete could not remove, so the caller keeps them hidden.
    pub undeleted: Vec<i64>,
    /// The deleted Monos with every thread session they owned, for the caller to stop.
    pub deleted: Vec<(String, Vec<i64>)>,
    /// Why a write is waiting for the next save (busy database), if one is.
    pub error: Option<String>,
}

/// Applies the writes in order on the connection of the store (called in the writer chain).
pub fn apply_ops(db: &mut monocode_core::store::Store, ops: &mut Vec<ThreadOp>) -> Applied {
    let mut applied = Applied::default();
    if ops.is_empty() {
        return applied;
    }
    let Some((conn, database)) = store::open_at(db) else {
        ops.clear();
        return applied;
    };
    if let Err(error) = store::ensure_schema_once(&conn, database) {
        applied.error = Some(error);
        return applied;
    }
    drain(ops, &mut applied, |op, applied| {
        apply_one(&conn, db, op, applied)
    });
    applied
}

/// Runs the ops in order. An op leaves the queue once it is applied, or once it can never be
/// (a constraint or other permanent failure is logged and dropped, so it cannot hold back every
/// later write). A transient failure (busy or locked database) keeps it and the ones after it
/// for the next save.
pub fn drain(
    ops: &mut Vec<ThreadOp>,
    applied: &mut Applied,
    mut run: impl FnMut(&ThreadOp, &mut Applied) -> Result<(), String>,
) {
    while let Some(op) = ops.first() {
        match run(op, applied) {
            Ok(()) => {}
            Err(error) if store::is_transient_message(&error) => {
                applied.error = Some(error);
                return;
            }
            Err(error) => {
                eprintln!("mono threads: dropped a write that cannot be applied: {error}")
            }
        }
        ops.remove(0);
    }
}

fn apply_one(
    conn: &store::Connection,
    db: &mut monocode_core::store::Store,
    op: &ThreadOp,
    applied: &mut Applied,
) -> Result<(), String> {
    match op {
        ThreadOp::Insert(row) => {
            if store::get(conn, &row.id)?.is_none() {
                store::insert(conn, row)?;
            }
        }
        ThreadOp::Live(live) => {
            store::apply_live(conn, live)?;
        }
        ThreadOp::SetSession { thread, session } => {
            store::set_session(conn, thread, Some(*session))?;
        }
        ThreadOp::DeleteMono {
            mono,
            sessions,
            delete_sessions,
        } => {
            let mut sessions = sessions.clone();
            sessions.extend(store::delete_mono_rows(conn, mono)?);
            sessions.sort_unstable();
            sessions.dedup();
            if *delete_sessions {
                applied.deleted.push((mono.clone(), sessions.clone()));
                for &session in &sessions {
                    if db.delete(session).is_err() {
                        applied.undeleted.push(session);
                        continue;
                    }
                    if let Some(checkpoints) = monocode_core::checkpoint::store() {
                        let _ = checkpoints.exclusive(|c| c.forget(&session.to_string()));
                    }
                }
            }
        }
    }
    Ok(())
}
