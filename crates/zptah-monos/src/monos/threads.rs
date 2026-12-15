//! The Monos' per-thread state (spec 5, 6, 10.5, 14): which views are loaded, how each thread's
//! status and unread mark follow its view, the cached counts per Mono and the writes that keep
//! `mono_threads` current. Single and Threads Monos share all of it (V3): a Single Mono is a Mono
//! with one permanent thread, so its numbers are the same code with N = 1.
use super::*;
use monocode_core::mono::{
    ChatType, channel_main,
    threads::{
        self as store, LiveState, MonoThread, RootBody, RouteEvent, Target, ThreadCounts,
        ThreadSource, ThreadStatus,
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

/// Locks the store, and only then takes the queued ops. A reader that holds the lock finds an
/// op either still queued or already written, never neither (see `row_of_thread`).
pub fn lock_and_take<'a>(
    store: &'a Database,
    queue: &OpQueue,
) -> Result<
    (
        std::sync::MutexGuard<'a, monocode_core::store::Store>,
        Vec<ThreadOp>,
    ),
    String,
> {
    let db = locked(store)?;
    let taken = take_queued(queue);
    Ok((db, taken))
}

/// The row of a thread, read with the store locked by the caller: the database first, then the
/// writes still queued (a report thread made a moment ago is only there).
pub fn row_of_thread(
    db: &monocode_core::store::Store,
    queue: &OpQueue,
    thread: &str,
) -> Option<MonoThread> {
    let mut row = monocode_core::mono::threads::open(db)
        .and_then(|conn| monocode_core::mono::threads::get(&conn, thread).ok())
        .flatten();
    // The queued writes of the row, in order: its Insert when the database has none yet, then
    // the changes after it (a run's report, its session).
    for op in queue.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        match op {
            ThreadOp::Insert(queued) if queued.id == thread && row.is_none() => {
                row = Some(queued.clone());
            }
            ThreadOp::SetRoot {
                thread: id,
                text,
                body,
                ..
            } if id == thread => {
                if let Some(row) = row.as_mut() {
                    row.root_excerpt = monocode_core::mono::threads::excerpt(text);
                    row.root_body = Some(body.clone());
                    row.unread = true;
                }
            }
            ThreadOp::SetSession {
                thread: id,
                session,
            } if id == thread => {
                if let Some(row) = row.as_mut() {
                    row.session_id = Some(*session);
                }
            }
            ThreadOp::SetUnread { thread: id, unread } if id == thread => {
                if let Some(row) = row.as_mut() {
                    row.unread = *unread;
                }
            }
            _ => {}
        }
    }
    row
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
    /// A report thread's root body was replaced (a run finished).
    SetRoot {
        thread: String,
        text: String,
        body: String,
        /// Who the thread belongs to, to make a new root of the report if the row is gone.
        mono: String,
        source: ThreadSource,
        author: String,
        /// Report the root as lost (a new root thread) when the row is gone. False when the same
        /// report is also held as posts for the thread: `thread_gone` owns the recovery then, so
        /// the report is never made twice.
        recreate_if_lost: bool,
    },
    /// A report thread with no session was opened: it is read.
    SetUnread {
        thread: String,
        unread: bool,
    },
    /// A reply composer's pick for a thread without a session is stored (`Some`: the JSON text)
    /// or removed (`None`).
    SetReplyPick {
        thread: String,
        value: Option<String>,
    },
    /// A queued chat message of the main channel began its turn: it is no longer queued.
    ChatStart {
        thread: String,
    },
    /// A failed chat message of the main channel was sent again: it waits for its turn, carried
    /// by the outbox message `message`.
    ChatRequeue {
        thread: String,
        message: String,
    },
    /// The outbox message that carries a chat message changed (a failed turn put it back under a
    /// new id).
    ChatMessage {
        thread: String,
        message: String,
    },
    /// A chat message of the main channel was answered (or its turn failed).
    ChatFinish {
        thread: String,
        reply: String,
        status: ThreadStatus,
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
}

/// What the user chose in a composer for the session a thread is about to get (provider, model,
/// effort, access). It replaces the Mono's `chat_defaults` for that one session.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatChoice {
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: monocode_core::agent::AccessMode,
    /// The account id the session runs on; `None` leaves it to the project's own choice.
    pub account: Option<String>,
}
impl ChatChoice {
    /// The choice as the defaults a new session starts from.
    pub fn defaults(&self) -> monocode_core::mono::ChatDefaults {
        monocode_core::mono::ChatDefaults {
            harness: Some(self.harness.clone()),
            model: self.model.clone(),
            effort: self.effort.clone(),
            account: self.account.clone(),
            access: Some(self.access),
        }
    }
}

/// The model that stands in for a withdrawn one, and the effort to run it with.
pub struct ModelFallback {
    pub id: String,
    pub name: String,
    pub effort: Option<String>,
}

#[derive(Default)]
pub struct ThreadState {
    /// The catalog lookup of the settings page that was started last, so it runs once.
    pub discovered: Option<(Kind, monocode_core::accounts::Profile)>,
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
    /// The composer choice of a thread whose session is not made yet, by thread id.
    pub choices: HashMap<String, ChatChoice>,
    /// Threads open in a view (they stay loaded and count as seen).
    pub pinned: HashSet<i64>,
    /// The Mono of every thread session seen this run (kept after its view is unloaded).
    pub owners: HashMap<i64, String>,
    /// Threads a routed message went to before their view was loaded: marked unread on load.
    pub routed: HashMap<String, String>,
    /// Posts (cards, quiet results) waiting for a thread to be idle, by thread id, with its Mono.
    /// The source and author of each thread seen, for a post held for it.
    pub origins: HashMap<String, (String, ThreadSource, String)>,
    /// The session each loaded-once thread had, kept when its view is unloaded, so a report for
    /// a thread with a session is posted into it again.
    pub thread_sessions: HashMap<String, i64>,
    /// A habit or heartbeat run's session to the thread its report went to (7).
    pub run_threads: HashMap<i64, (String, String)>,
    /// Each Threads Mono's channel: filter, loaded pages and search hits (in memory only).
    pub channels: HashMap<String, super::channel::ChannelState>,
    /// The hidden main row of each Threads Mono (its id), by Mono id: the row that owns the
    /// session of the Mono's main channel. It is no thread of the channel.
    pub mains: HashMap<String, String>,
    /// The turn each main session is running, by session id.
    pub main_turns: HashMap<i64, super::main_channel::MainTurn>,
    /// The chat rows of the main channel that are not answered yet (this run), by row id.
    pub chat_rows: HashMap<String, MonoThread>,
    /// The chat row of an outbox message whose id is not the row's own: a message put back after
    /// its turn failed has a new id, and its row is still the first try's. By message id.
    pub chat_aliases: HashMap<String, String>,
    /// The nudge to append to the result of an app call of a main turn, by session and request.
    pub nudges: HashMap<(i64, String), &'static str>,
    /// Added to the clock of the main turns, so a test can make a turn run long without waiting.
    pub clock_skew_ms: u64,
    /// Sessions the index said belong to no thread.
    foreign: RefCell<HashSet<i64>>,
    /// Sessions the index said belong to a thread, so a list does not ask the store again.
    indexed: RefCell<HashMap<i64, LiveThread>>,
    /// The background read of every session's thread finished: a session `indexed` does not
    /// hold belongs to no thread, so a lookup never reads the store on the UI thread.
    prefilled: std::cell::Cell<bool>,
}

/// What a Mono shows of its threads: the sidebar row and the dock read this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MonoSummary {
    /// "idle", "working" or "needs-you", as `mono_status` says it for one chat.
    pub state: &'static str,
    pub running: u64,
    pub needs_input: u64,
    pub failed: u64,
    /// Threads stopped by a usage limit.
    pub limited: u64,
    /// Unread threads (Threads) or unread replies (Single, today's number).
    pub unread: usize,
    /// What the row shows first, by priority waiting > failed > limit > unread (10.5, 10.6):
    /// "waiting", "failed", "limit", "unread" or "" when nothing needs the owner.
    pub attention: &'static str,
}
impl MonoSummary {
    pub fn attention_of(waiting: bool, failed: bool, limited: bool, unread: bool) -> &'static str {
        if waiting {
            "waiting"
        } else if failed {
            "failed"
        } else if limited {
            "limit"
        } else if unread {
            "unread"
        } else {
            ""
        }
    }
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
        ThreadStatus::Limit => apply(&mut counts.limited),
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
    /// Whether a failed report holds back what is posted into this thread (6.2.1). A report
    /// failure belongs to one thread, keyed by the session id of that thread (a Single Mono's
    /// permanent thread included).
    pub fn reports_blocked(&self, _mono: &str, session: i64) -> bool {
        self.failed_reports.contains(&session.to_string())
    }
    /// A report could not be posted into the thread of `session`.
    pub fn report_failed_thread(&mut self, session: i64) {
        let seat = self.seat_of_session(session);
        let before = self.failed_report_seats();
        let new = self.failed_reports.insert(session.to_string());
        self.observe_failed_reports();
        // A second failing thread of a seat that already shows a failure is still a newer
        // failure: the dot comes back even after the first was acknowledged.
        if new && let Some(seat) = seat.filter(|seat| before.contains(seat)) {
            self.failed_seen.borrow_mut().bump(&seat);
        }
    }
    /// The Mono that owns a thread's session: a Threads Mono's thread, or a Single Mono's own.
    fn seat_of_session(&self, session: i64) -> Option<String> {
        self.threads
            .owners
            .get(&session)
            .cloned()
            .or_else(|| self.roster.of_session(session).map(|m| m.id.clone()))
    }
    /// The seats (Mono ids) that have a failed report: a thread's key stands for its Mono, so
    /// the Agent Dock keeps its one dot per seat.
    pub(super) fn failed_report_seats(&self) -> HashSet<String> {
        self.failed_reports
            .iter()
            .filter_map(|key| self.seat_of_session(key.parse::<i64>().ok()?))
            .collect()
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
        // No check of the Monos' chat types: a session the index holds belongs to a Mono whatever
        // type the roster reads it as (a roster rewritten by an older build). A user without
        // Threads pays one memory lookup, and `foreign` keeps a miss from reaching the store twice.
        if self.threads.foreign.borrow().contains(&session) {
            return None;
        }
        if let Some(known) = self.threads.indexed.borrow().get(&session) {
            return Some(known.clone());
        }
        if self.threads.prefilled.get() {
            return None;
        }
        // Only until `prefill_thread_sessions` finishes (a few milliseconds after start): a sync
        // caller (a tool call naming its caller, a list drawing) cannot wait for the answer.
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
    /// Every known session of a Threads Mono's rows (its threads and its main channel), with the
    /// Mono that owns it: the loaded views and the store's index (complete once prefilled).
    pub fn thread_session_owners(&self) -> Vec<(i64, String)> {
        let mut found: HashMap<i64, String> = self
            .threads
            .indexed
            .borrow()
            .iter()
            .map(|(session, live)| (*session, live.mono.clone()))
            .collect();
        for (session, live) in &self.threads.live {
            if live.thread.is_some() {
                found.insert(*session, live.mono.clone());
            }
        }
        found.into_iter().collect()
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
                let failed = chat.is_some_and(|c| {
                    self.threads
                        .meta
                        .get(&c.summary.id)
                        .is_some_and(|m| m.status == ThreadStatus::Failed)
                });
                let limited = chat.is_some_and(|c| c.mono_usage_limited());
                MonoSummary {
                    state,
                    running: (state == "working") as u64,
                    needs_input: (state == "needs-you") as u64,
                    failed: failed as u64,
                    limited: limited as u64,
                    unread,
                    attention: MonoSummary::attention_of(
                        chat.is_some_and(|c| c.needs_approval()),
                        failed,
                        limited,
                        unread > 0,
                    ),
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
                    limited: counts.limited,
                    unread: counts.unread as usize,
                    attention: MonoSummary::attention_of(
                        counts.needs_input > 0,
                        counts.failed > 0,
                        counts.limited > 0,
                        counts.unread > 0,
                    ),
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

    /// Reads which thread every session belongs to on the background executor, once at start.
    /// Afterwards `thread_of_session` answers from memory and never locks the store.
    pub fn prefill_thread_sessions(&mut self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let work = cx.background_executor().spawn(async move {
            let db = locked(&store).ok()?;
            let conn = store::open(&db)?;
            store::session_index(&conn).ok()
        });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            let _ = this.update(cx, |this, _| {
                let Some(found) = found else {
                    // The store could not be read: lookups keep reading it on a miss.
                    return;
                };
                let mut indexed = this.threads.indexed.borrow_mut();
                for (session, mono, thread) in found {
                    indexed.entry(session).or_insert(LiveThread {
                        mono,
                        thread: Some(thread),
                    });
                }
                drop(indexed);
                this.threads.foreign.borrow_mut().clear();
                this.threads.prefilled.set(true);
            });
        })
        .detach();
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
            if mono.chat_type == ChatType::Threads
                && let Ok(Some(main)) = store::main_of(&conn, &mono.id)
            {
                self.threads.mains.insert(mono.id.clone(), main.id);
                if let Ok(aliases) = store::chat_aliases(&conn, &mono.id) {
                    self.threads.chat_aliases.extend(aliases);
                }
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
        cx: &mut Context<Self>,
    ) {
        self.threads.owners.insert(session, live.mono.clone());
        if let (Some(thread), Some(row)) = (&live.thread, row)
            && row.source == ThreadSource::Main
        {
            self.threads.mains.insert(live.mono.clone(), thread.clone());
        }
        if let (Some(thread), Some(row)) = (&live.thread, row) {
            self.threads.origins.insert(
                thread.clone(),
                (live.mono.clone(), row.source, row.author.clone()),
            );
        }
        if let Some(thread) = &live.thread {
            self.threads.thread_sessions.insert(thread.clone(), session);
        }
        // A session looked up before its row was written is not foreign any more.
        self.threads.foreign.borrow_mut().remove(&session);
        // Kept after the view is unloaded, so the lookup stays in memory once the store was read.
        if live.thread.is_some() {
            self.threads
                .indexed
                .borrow_mut()
                .insert(session, live.clone());
        }
        self.threads.live.insert(session, live);
        if let std::collections::hash_map::Entry::Vacant(slot) = self.threads.meta.entry(session) {
            let mut meta = row.map_or_else(ThreadMeta::default, ThreadMeta::of_row);
            // A Single Mono's own unread mark is what the phone reads (5.2).
            if let Some(seen) = mono_seen {
                meta.seen_rows = seen;
            }
            slot.insert(meta);
        }
        // A message routed here before the view was loaded marks the thread unread now.
        let routed = self
            .threads
            .live
            .get(&session)
            .and_then(|l| l.thread.clone())
            .is_some_and(|thread| self.threads.routed.remove(&thread).is_some());
        if routed {
            self.thread_mark_unread(session, cx);
        }
    }

    /// A message was routed to the thread (7): it is unread until opened, whatever the Mono
    /// answers. A Single Mono keeps counting its unread replies as it always did.
    pub(super) fn thread_routed(
        &mut self,
        mono: &str,
        thread: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let Some(thread) = thread else {
            return;
        };
        if self.roster.get(mono).map(|m| m.chat_type) != Some(ChatType::Threads) {
            return;
        }
        let session = self
            .threads
            .live
            .iter()
            .find(|(_, l)| l.thread.as_deref() == Some(thread))
            .map(|(session, _)| *session);
        match session {
            Some(session) => self.thread_mark_unread(session, cx),
            None => {
                self.threads
                    .routed
                    .insert(thread.to_owned(), mono.to_owned());
            }
        }
    }

    /// Marks a loaded thread unread unless the user is looking at it.
    fn thread_mark_unread(&mut self, session: i64, cx: &mut Context<Self>) {
        let Some(live) = self.threads.live.get(&session).cloned() else {
            return;
        };
        if self.thread_seen_now(session, &live) {
            return;
        }
        let before = self.threads.meta.get(&session).copied().unwrap_or_default();
        if before.unread {
            return;
        }
        let mut meta = before;
        meta.unread = true;
        self.threads.meta.insert(session, meta);
        let counts = self.threads.counts.entry(live.mono.clone()).or_default();
        shift(counts, before.status, before.unread, false);
        shift(counts, meta.status, meta.unread, true);
        let activity = Some(monocode_core::time::now_ms());
        self.channel_live(&live, &meta, activity, cx);
        self.push_thread_op(ThreadOp::Live(LiveState {
            session,
            status: meta.status,
            unread: true,
            seen_rows: meta.seen_rows as u64,
            reply_count: meta.replies,
            activity_at: activity,
        }));
    }

    /// Tells the channel of the Mono about a live change of one of its threads.
    fn channel_live(
        &mut self,
        live: &LiveThread,
        meta: &ThreadMeta,
        activity: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if let Some(thread) = &live.thread {
            self.channel_apply_live(&live.mono, thread, meta, activity, cx);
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
        // The main channel session is no thread: it keeps no status, unread mark or count of its
        // own. It only moves the chat row of the turn it is running (`main_channel`).
        if self.is_main_session(session) {
            return self.main_observe(session, cx);
        }
        let Some(view) = self.chats.get(&session).cloned() else {
            return false;
        };
        let seen = self.thread_seen_now(session, &live);
        let single = self.roster.get(&live.mono).map(|m| m.chat_type) == Some(ChatType::Single);
        let view = view.read(cx);
        // A view whose history is not read yet (just loaded, or let go) has no rows: that says
        // nothing about its replies, so what was known stays.
        let ready = view.mono_history_ready();
        let rows = view.mono_rows(cx);
        let row_count = rows.len();
        let counted = rows.iter().filter(|r| is_reply(r)).count() as u64;
        let state = view.mono_status();
        let needs_input = view.needs_approval();
        let limited = view.mono_usage_limited();
        let before = self.threads.meta.get(&session).copied().unwrap_or_default();
        let replies = if ready {
            counted
        } else {
            counted.max(before.replies)
        };
        let mut meta = before;
        if let Some(failed) = turn_failed {
            meta.failed = failed;
        }
        if seen {
            if ready {
                meta.seen_rows = row_count;
            }
            meta.unread = false;
        } else if ready {
            // Sticky: a routed message or a report marks it unread before any reply exists.
            meta.unread = before.unread || rows.iter().skip(meta.seen_rows).any(is_reply);
        }
        meta.replies = replies;
        let running = self.inflight.contains_key(&session);
        // A usage limit is a state of its own, not a question (10.6).
        meta.status = match state {
            _ if needs_input => ThreadStatus::NeedsInput,
            _ if limited => ThreadStatus::Limit,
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
        self.channel_live(&live, &meta, activity, cx);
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
        let ready = view.read(cx).mono_history_ready();
        let count = view.read(cx).mono_rows(cx).len();
        let before = self.threads.meta.get(&session).copied().unwrap_or_default();
        let mut meta = before;
        if ready {
            meta.seen_rows = count;
        }
        meta.unread = false;
        if meta != before {
            self.threads.meta.insert(session, meta);
            let counts = self.threads.counts.entry(live.mono.clone()).or_default();
            shift(counts, before.status, before.unread, false);
            shift(counts, meta.status, meta.unread, true);
            self.channel_live(&live, &meta, None, cx);
            self.push_thread_op(ThreadOp::Live(LiveState {
                session,
                status: meta.status,
                unread: false,
                seen_rows: meta.seen_rows as u64,
                reply_count: meta.replies,
                activity_at: None,
            }));
        }
        if let Some(mono) = self.roster.get_mut(&live.mono)
            && mono.chat_type == ChatType::Single
            && ready
        {
            mono.seen_rows = count;
        }
    }

    /// A report thread that has no session was opened: it is read, as a thread with a session is
    /// when its view is shown. The row, the counts, the channel and the store follow.
    pub(super) fn mark_report_seen(&mut self, mono: &str, thread: &str, cx: &mut Context<Self>) {
        let Some(row) = self.thread_row(mono, thread) else {
            return;
        };
        if row.session_id.is_some() || !row.unread {
            return;
        }
        let counts = self.threads.counts.entry(mono.to_owned()).or_default();
        shift(counts, row.status, true, false);
        shift(counts, row.status, false, true);
        let meta = ThreadMeta {
            unread: false,
            ..ThreadMeta::of_row(&row)
        };
        self.channel_apply_live(mono, thread, &meta, None, cx);
        self.push_thread_op(ThreadOp::SetUnread {
            thread: thread.to_owned(),
            unread: false,
        });
        self.changed(cx);
    }

    /// Test support: a run finished and its report fills the thread it made.
    #[cfg(any(test, feature = "test-support"))]
    pub fn finish_run_root_for_test(
        &mut self,
        mono: &str,
        thread: &str,
        body: RootBody,
        cx: &mut Context<Self>,
    ) {
        self.finish_run_root(mono, thread, body, cx);
    }

    /// Test support: makes a root thread for a report.
    #[cfg(any(test, feature = "test-support"))]
    pub fn create_report_thread_for_test(
        &mut self,
        mono: &str,
        source: ThreadSource,
        author: &str,
        body: RootBody,
        cx: &mut Context<Self>,
    ) -> String {
        self.create_report_thread(mono, source, author, body, cx)
    }

    /// Keeps a thread loaded while a view shows it (and counts it as seen).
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
        if let Some(live) = self.threads.live.remove(&session)
            && let Some(thread) = live.thread
        {
            self.thread_ui.view_asked.remove(&thread);
        }
        self.threads.subs.remove(&session);
        self.threads.pinned.remove(&session);
        // A main session that goes (unloaded, or its Mono deleted) leaves no turn or nudge.
        self.threads.main_turns.remove(&session);
        self.threads
            .nudges
            .retain(|(owner, _), _| *owner != session);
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
        // The view held rows the reply index may not have yet: the thread is indexed once more
        // in the background before it goes, so a search finds its latest replies.
        if let Some(thread) = &live.thread
            && !self.is_main_session(session)
        {
            self.index_thread_session(&live.mono, thread, cx);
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
        cx: &mut Context<Self>,
    ) -> String {
        self.create_thread_with(mono, source, author, text, None, cx)
    }

    /// `create_thread` whose session starts with the composer's choice instead of the Mono's
    /// defaults.
    pub(super) fn create_thread_with(
        &mut self,
        mono: &str,
        source: ThreadSource,
        author: &str,
        text: &str,
        choice: Option<ChatChoice>,
        cx: &mut Context<Self>,
    ) -> String {
        self.create_thread_in(
            mono,
            source,
            author,
            text,
            choice,
            ThreadStatus::Running,
            cx,
        )
    }

    /// [`Self::create_thread_with`] whose row starts in `status`: a thread that has no turn to
    /// run yet is not `Running`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn create_thread_in(
        &mut self,
        mono: &str,
        source: ThreadSource,
        author: &str,
        text: &str,
        choice: Option<ChatChoice>,
        status: ThreadStatus,
        cx: &mut Context<Self>,
    ) -> String {
        let row = MonoThread::new(
            mono,
            source,
            author,
            text,
            status,
            monocode_core::time::now_ms(),
        );
        let id = row.id.clone();
        let title: String = text.chars().take(TITLE_CHARS).collect();
        self.channel_insert(&row, cx);
        self.threads
            .fresh
            .insert(id.clone(), NewThread { row, title });
        if let Some(choice) = choice {
            self.threads.choices.insert(id.clone(), choice);
        }
        self.open_thread(mono, OpenThread::Thread(id.clone()), cx);
        id
    }

    /// Makes the root post of a report: a thread with no session until someone replies (6). It
    /// counts as unread until opened (10.6). Returns the thread id.
    pub(super) fn create_report_thread(
        &mut self,
        mono: &str,
        source: ThreadSource,
        author: &str,
        body: RootBody,
        cx: &mut Context<Self>,
    ) -> String {
        // A report is text from other sessions: it must not carry the header of a command from
        // the Chief, exactly as the permanent thread of a Single Mono guarantees.
        let mut body = body;
        body.text = monocode_core::mono::chief::neutralize_chief_header(&body.text);
        for card in &mut body.cards {
            *card = monocode_core::mono::chief::neutralize_chief_header(card);
        }
        let mut row = MonoThread::new(
            mono,
            source,
            author,
            &body.text,
            ThreadStatus::Quiet,
            monocode_core::time::now_ms(),
        );
        row.unread = true;
        row.root_body = Some(body.to_json());
        let id = row.id.clone();
        self.threads.origins.insert(
            id.clone(),
            (mono.to_owned(), row.source, row.author.clone()),
        );
        let counts = self.threads.counts.entry(mono.to_owned()).or_default();
        shift(counts, row.status, row.unread, true);
        self.channel_insert(&row, cx);
        self.push_thread_op(ThreadOp::Insert(row));
        self.flush_thread_ops(cx);
        id
    }

    /// Where a report of a Mono lands (7). A Threads Mono gets a new root thread named by its
    /// source, with the run info, and the thread id comes back. A Single Mono gets `None`: its
    /// caller posts into the permanent thread as it always did.
    pub(super) fn route_report(
        &mut self,
        mono: &str,
        event: RouteEvent,
        body: RootBody,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let chat_type = self.roster.get(mono)?.chat_type;
        if chat_type != ChatType::Threads {
            return None;
        }
        match store::resolve_target(chat_type, None, &event) {
            Target::NewRoot { source, author } => {
                Some(self.create_report_thread(mono, source, &author, body, cx))
            }
            Target::Existing(thread) => Some(thread),
            // Only a message of the main composer resolves to the main channel.
            Target::NeedsSingle | Target::Main => None,
        }
    }

    /// The thread a habit or heartbeat run reports to, made at the first event of the run that
    /// needs a home (a browser card, a launch) so everything of the run lands in one place; the
    /// final report fills it. `None` for a Single Mono, or when `run` is no running run.
    pub(super) fn run_home(&mut self, run: i64, cx: &mut Context<Self>) -> Option<String> {
        if let Some((_, thread)) = self.threads.run_threads.get(&run) {
            return Some(thread.clone());
        }
        let running = self.running.get(&run)?;
        let (mono, started) = (running.mono.clone(), running.started);
        let event = if running.habit == monocode_core::mono::heartbeat::RUN_ID {
            RouteEvent::Heartbeat
        } else {
            RouteEvent::Habit {
                name: running.name.clone(),
            }
        };
        let schedule = running.schedule.clone();
        let body = RootBody {
            text: "Running now.".into(),
            run: Some(monocode_core::mono::threads::RunInfo {
                started_ms: started,
                finished_ms: monocode_core::time::now_ms(),
                schedule,
                run_number: None,
            }),
            cards: Vec::new(),
            ..RootBody::default()
        };
        let thread = self.route_report(&mono, event, body, cx)?;
        self.threads
            .run_threads
            .insert(run, (mono.clone(), thread.clone()));
        // What the run started before it had a home reports there too.
        if let Some(m) = self.roster.get_mut(&mono) {
            for launch in m
                .launches
                .iter_mut()
                .filter(|l| l.thread.is_none() && (l.origin_turn >> 32) as i64 == run)
            {
                launch.thread = Some(thread.clone());
            }
        }
        Some(thread)
    }

    /// A run finished: its report becomes the root of the thread it made, and the view of that
    /// thread (when loaded) gets the report as a post.
    pub(super) fn finish_run_root(
        &mut self,
        mono: &str,
        thread: &str,
        mut body: RootBody,
        cx: &mut Context<Self>,
    ) {
        body.text = monocode_core::mono::chief::neutralize_chief_header(&body.text);
        for card in &mut body.cards {
            *card = monocode_core::mono::chief::neutralize_chief_header(card);
        }
        // The root takes the final report (the sidebar excerpt and a later seed read it).
        let (source, author) = self
            .threads
            .origins
            .get(thread)
            .map(|(_, source, author)| (*source, author.clone()))
            .unwrap_or((ThreadSource::You, "You".into()));
        let session = self
            .session_of_thread(thread)
            .or_else(|| self.threads.thread_sessions.get(thread).copied());
        // A thread whose view is being made (its session is not attached yet) takes the report as
        // posts too: the seed may already have been built from the old root.
        let creating =
            self.loading_chats.contains(thread) || self.threads.fresh.contains_key(thread);
        let held = session.is_some() || creating;
        self.push_thread_op(ThreadOp::SetRoot {
            thread: thread.to_owned(),
            text: body.text.clone(),
            body: body.to_json(),
            mono: mono.to_owned(),
            source,
            author,
            recreate_if_lost: !held,
        });
        if creating && session.is_none() {
            self.hold_post_of_run(
                mono,
                thread,
                "assistant",
                body.text.clone(),
                body.run.clone(),
                cx,
            );
            for card in body.cards {
                self.hold_post(mono, thread, "mono-card", card, cx);
            }
            self.thread_routed(mono, Some(thread), cx);
            self.dispatch(mono, cx);
        } else if let Some(session) = session {
            // The thread already has a session, loaded or not: the report is also a post into
            // it, so the transcript and the provider read it (a held post loads the view).
            self.hold_post_of_run(
                mono,
                thread,
                "assistant",
                body.text.clone(),
                body.run.clone(),
                cx,
            );
            for card in body.cards {
                self.hold_post(mono, thread, "mono-card", card, cx);
            }
            if self.session_of_thread(thread).is_some() {
                self.thread_mark_unread(session, cx);
            } else {
                self.thread_routed(mono, Some(thread), cx);
            }
            self.dispatch(mono, cx);
        } else {
            self.thread_routed(mono, Some(thread), cx);
        }
        self.flush_thread_ops(cx);
    }

    /// Puts a quiet post (a card, a remote update result) where the event lands: the thread that
    /// asked, else a new root post. A Single Mono's permanent thread takes it through its own
    /// lists, so `false` comes back for it.
    pub(super) fn post_to_thread(
        &mut self,
        mono: &str,
        event: RouteEvent,
        role: &'static str,
        text: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(chat_type) = self.roster.get(mono).map(|m| m.chat_type) else {
            return false;
        };
        if chat_type != ChatType::Threads {
            return false;
        }
        let event = self.divert_main(mono, event);
        match store::resolve_target(chat_type, None, &event) {
            Target::Existing(thread) => {
                let text = monocode_core::mono::chief::neutralize_chief_header(&text);
                self.hold_post(mono, &thread, role, text, cx);
                self.thread_routed(mono, Some(&thread), cx);
                self.dispatch(mono, cx);
            }
            Target::NewRoot { source, author } => {
                let body = RootBody {
                    text,
                    ..RootBody::default()
                };
                self.create_report_thread(mono, source, &author, body, cx);
            }
            Target::NeedsSingle | Target::Main => return false,
        }
        true
    }

    /// The loaded thread a run's report went to (the run is a habit or heartbeat session).
    pub(super) fn run_thread_session(&self, run: i64) -> Option<i64> {
        self.session_of_thread(&self.threads.run_threads.get(&run)?.1)
    }

    /// Why Compact is unavailable for this thread (the tooltip), or `None` when it can start
    /// (6.1): it needs a session whose view is loaded, idle and with no pending question.
    pub fn compact_thread_blocked(&self, thread: &str, cx: &App) -> Option<&'static str> {
        let Some(view) = self
            .session_of_thread(thread)
            .and_then(|session| self.chats.get(&session))
        else {
            return Some("Nothing to compact yet");
        };
        view.read(cx).compact_thread_blocked()
    }

    /// Compact thread (6.1): the Mono summarizes the thread and it goes on in a fresh provider
    /// session that starts from that summary. Does nothing while it is blocked.
    pub fn compact_thread(&mut self, thread: &str, cx: &mut Context<Self>) {
        if self.compact_thread_blocked(thread, cx).is_some() {
            return;
        }
        let Some(view) = self
            .session_of_thread(thread)
            .and_then(|session| self.chats.get(&session).cloned())
        else {
            return;
        };
        view.update(cx, |view, cx| view.compact_thread(cx));
    }

    /// The session of a thread whose view is loaded.
    pub fn session_of_thread(&self, thread: &str) -> Option<i64> {
        self.threads
            .live
            .iter()
            .find(|(_, l)| l.thread.as_deref() == Some(thread))
            .map(|(session, _)| *session)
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
        let event = self.divert_main(mono, event);
        match store::resolve_target(chat_type, single.as_deref(), &event) {
            Target::Existing(id) => Some((chat_type == ChatType::Threads).then_some(id)),
            Target::NeedsSingle => Some(None),
            // A message of the main composer goes to the main channel session; `enqueue_in`
            // records it as a chat row.
            Target::Main => Some(self.ensure_main_row(mono, None, cx)),
            Target::NewRoot { source, author } => {
                Some(Some(self.create_thread(mono, source, &author, text, cx)))
            }
        }
    }

    /// An event that names the hidden main row is made to name no thread. The main transcript is
    /// no page of the channel, so what lands in it (a card, a quiet result, a report, a reply from
    /// another Mono) is never seen: such an event goes where an event with no thread goes, a new
    /// root thread (7). A card made during a main turn is given the thread that turn opened (or
    /// made) before it gets here (`hold_card`), so it lands in that thread instead.
    pub(super) fn divert_main(&self, mono: &str, event: RouteEvent) -> RouteEvent {
        channel_main::divert_main(event, |thread| self.is_main_thread(mono, thread))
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
        // Posts waiting for a thread need its view too.
        for post in &m.held_posts {
            if !wanted.contains(&post.thread) {
                wanted.push(post.thread.clone());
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
    pub fn thread_gone(&mut self, mono: &str, thread: &str, cx: &mut Context<Self>) {
        // The main row is gone: the Mono gets a new one, and what waited for the old one goes
        // there (a thread is never made for the main channel).
        if self.is_main_thread(mono, thread) {
            self.threads.mains.remove(mono);
            let renewed = self.ensure_main_row(mono, None, cx);
            if let Some(m) = self.roster.get_mut(mono) {
                for message in m
                    .outbox
                    .iter_mut()
                    .filter(|q| q.thread.as_deref() == Some(thread))
                {
                    message.thread = renewed.clone();
                }
            }
            self.save(cx);
            self.dispatch(mono, cx);
            return;
        }
        // The posts held for it become root posts of the thread's source, one per lost report
        // (a report is a post with its own run info and the cards after it), each with the run
        // info of its report, the report text and every card (a card stays a card, never text).
        struct Lost {
            source: ThreadSource,
            author: String,
            body: RootBody,
            texts: Vec<String>,
        }
        let mut reports: Vec<Lost> = Vec::new();
        for post in self.take_held(thread) {
            let starts = post.role != "mono-card" && (post.run.is_some() || reports.is_empty());
            if starts || reports.is_empty() {
                reports.push(Lost {
                    source: post.source,
                    author: post.author.clone(),
                    body: RootBody {
                        run: post.run.clone(),
                        ..RootBody::default()
                    },
                    texts: Vec::new(),
                });
            }
            let Some(lost) = reports.last_mut() else {
                continue;
            };
            if post.role == "mono-card" {
                lost.body.cards.push(post.text);
            } else {
                lost.texts.push(post.text);
            }
        }
        for mut lost in reports {
            lost.body.text = if lost.texts.is_empty() {
                "Card".into()
            } else {
                lost.texts.join("\n\n")
            };
            self.create_report_thread(mono, lost.source, &lost.author, lost.body, cx);
        }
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
            // The lost thread's messages go to one new root thread, never to the main channel.
            ChatType::Threads => {
                Some(self.create_thread(mono, ThreadSource::You, "You", &text, cx))
            }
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

    /// Keeps a quiet post for the view of `thread`, saved with the Mono (it survives a restart).
    pub fn hold_post(
        &mut self,
        mono: &str,
        thread: &str,
        role: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        self.hold_post_of_run(mono, thread, role, text, None, cx);
    }

    /// [`Self::hold_post`] for a report that carries the run it came from.
    pub fn hold_post_of_run(
        &mut self,
        mono: &str,
        thread: &str,
        role: &str,
        text: String,
        run: Option<monocode_core::mono::threads::RunInfo>,
        cx: &mut Context<Self>,
    ) {
        let (source, author) = self
            .threads
            .origins
            .get(thread)
            .map(|(_, source, author)| (*source, author.clone()))
            .unwrap_or((ThreadSource::You, "You".into()));
        if let Some(m) = self.roster.get_mut(mono) {
            m.held_posts.push(monocode_core::mono::threads::HeldPost {
                thread: thread.to_owned(),
                role: role.to_owned(),
                text,
                source,
                author,
                run,
            });
        }
        self.save(cx);
    }

    /// Whether posts wait for the view of `thread`.
    pub(super) fn has_held(&self, thread: &str) -> bool {
        self.roster
            .monos
            .iter()
            .any(|m| m.held_posts.iter().any(|p| p.thread == thread))
    }

    /// Takes the posts waiting for `thread`, in order.
    pub(super) fn take_held(
        &mut self,
        thread: &str,
    ) -> Vec<monocode_core::mono::threads::HeldPost> {
        let mut taken = Vec::new();
        for m in &mut self.roster.monos {
            let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut m.held_posts)
                .into_iter()
                .partition(|p| p.thread == thread);
            m.held_posts = rest;
            taken.extend(mine);
        }
        taken
    }

    /// Drops the held posts of `row`'s thread that its seed already carries (the report text and
    /// cards of its root body), one post for each, so a report is posted exactly once.
    pub(super) fn drop_seeded_posts(&mut self, mono: &str, row: &MonoThread) {
        let Some(stored) = row.root_body.as_deref() else {
            return;
        };
        let body = RootBody::parse(stored);
        let clean = monocode_core::mono::chief::neutralize_chief_header;
        let Some(m) = self.roster.get_mut(mono) else {
            return;
        };
        let mut text_seeded = false;
        let mut cards: Vec<String> = body.cards.iter().map(|c| clean(c)).collect();
        let seed_text = clean(&body.text);
        m.held_posts.retain(|post| {
            if post.thread != row.id {
                return true;
            }
            if post.role == "assistant" && !text_seeded && post.text == seed_text {
                text_seeded = true;
                return false;
            }
            if post.role == "mono-card"
                && let Some(at) = cards.iter().position(|c| *c == post.text)
            {
                cards.remove(at);
                return false;
            }
            true
        });
    }

    /// Puts back, in front, the posts a view did not take.
    pub(super) fn restore_held(
        &mut self,
        mono: &str,
        posts: Vec<monocode_core::mono::threads::HeldPost>,
    ) {
        if let Some(m) = self.roster.get_mut(mono) {
            m.held_posts.splice(0..0, posts);
        }
    }

    /// A Mono left: its thread state goes.
    pub(super) fn forget_threads(&mut self, mono: &str) {
        self.threads.counts.remove(mono);
        self.threads.mains.remove(mono);
        self.threads.chat_rows.retain(|_, row| row.mono_id != mono);
        self.threads.routed.retain(|_, owner| owner != mono);
        self.threads
            .run_threads
            .retain(|_, (owner, _)| owner != mono);
        self.threads
            .origins
            .retain(|_, (owner, _, _)| owner != mono);
        let gone: Vec<String> = self
            .threads
            .live
            .values()
            .filter(|l| l.mono == mono)
            .filter_map(|l| l.thread.clone())
            .collect();
        self.threads.thread_sessions.retain(|thread, session| {
            !gone.contains(thread)
                && self.threads.owners.get(session).map(String::as_str) != Some(mono)
        });
        self.threads
            .indexed
            .borrow_mut()
            .retain(|_, found| found.mono != mono);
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
    /// The account a session made now starts on (a thread's: its composer's or its Mono's, as
    /// they are when it is made).
    pub account: Option<String>,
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
    /// Reports whose thread was deleted before they were written: (Mono, source, author, body).
    pub lost_roots: Vec<(String, ThreadSource, String, String)>,
    /// Why a write is waiting for the next save (busy database), if one is.
    pub error: Option<String>,
    /// The persisted ids of the thread sessions a delete removed: their indexed replies go once,
    /// after the store is unlocked.
    pub forgotten: Vec<String>,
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
        ThreadOp::SetUnread { thread, unread } => {
            store::set_unread(conn, thread, *unread)?;
        }
        ThreadOp::ChatStart { thread } => {
            store::start_chat(conn, thread, monocode_core::time::now_ms())?;
        }
        ThreadOp::ChatRequeue { thread, message } => {
            store::requeue_chat(conn, thread, message, monocode_core::time::now_ms())?;
        }
        ThreadOp::ChatMessage { thread, message } => {
            store::set_chat_message(conn, thread, message)?;
        }
        ThreadOp::ChatFinish {
            thread,
            reply,
            status,
        } => {
            store::finish_chat(conn, thread, reply, *status, monocode_core::time::now_ms())?;
        }
        ThreadOp::SetReplyPick { thread, value } => {
            let key = super::channel_ui::reply_pick_setting(thread);
            match value {
                Some(value) => db.save_setting(&key, value)?,
                None => db.delete_setting(&key)?,
            }
        }
        ThreadOp::SetRoot {
            thread,
            text,
            body,
            mono,
            source,
            author,
            recreate_if_lost,
        } => {
            if !store::set_root(conn, thread, text, body)? && *recreate_if_lost {
                applied
                    .lost_roots
                    .push((mono.clone(), *source, author.clone(), body.clone()));
            }
        }
        ThreadOp::DeleteMono {
            mono,
            sessions,
            delete_sessions,
        } => {
            let mut sessions = sessions.clone();
            // The replies' picks of its threads go with it (read before the rows go).
            for thread in store::thread_ids_of(conn, mono)? {
                let _ = db.delete_setting(&super::channel_ui::reply_pick_setting(&thread));
            }
            sessions.extend(store::delete_mono_rows(conn, mono)?);
            if *delete_sessions {
                // The hidden sessions behind the Mono's composers go with it.
                for key in super::channel_ui::SLOT_KEYS {
                    let setting = super::channel_ui::draft_setting(mono, key);
                    if let Ok(Some(saved)) = db.setting(&setting) {
                        sessions.extend(saved.parse::<i64>().ok());
                        let _ = db.delete_setting(&setting);
                    }
                }
            }
            sessions.sort_unstable();
            sessions.dedup();
            if *delete_sessions {
                applied.deleted.push((mono.clone(), sessions.clone()));
                for &session in &sessions {
                    // Read before the delete: a shared store forgets the id with the row.
                    let persisted = db.persisted_session_id(session).ok();
                    if db.delete(session).is_err() {
                        applied.undeleted.push(session);
                        continue;
                    }
                    // Its replies are in the search cache; the caller drops them in one go once
                    // the store is unlocked.
                    applied.forgotten.extend(persisted);
                    if let Some(checkpoints) = monocode_core::checkpoint::store() {
                        let _ = checkpoints.exclusive(|c| c.forget(&session.to_string()));
                    }
                }
            }
        }
    }
    Ok(())
}

/// What a draft conversation runs on, to compare it with a Threads Mono's chat settings.
struct RunsOn {
    provider: String,
    model: Option<String>,
    effort: Option<String>,
    access: monocode_core::agent::AccessMode,
    account: String,
    settled: bool,
    restoring: bool,
}
fn runs_on(view: &Conversation) -> RunsOn {
    RunsOn {
        provider: view.summary.provider.clone(),
        model: view.mono_model(),
        effort: view.settings.effort.clone(),
        access: view.settings.access,
        account: view.settings.account.id.clone(),
        settled: view.mono_settled() && !view.mono_account_switching(),
        restoring: view.needs_history_restore(),
    }
}

/// A Threads Mono's own chat settings (`chat_defaults`): model, effort, access and account. A new
/// thread starts with them as they are at that moment and keeps its own from then on. The
/// Mono's settings page and the channel's composer edit them; a thread's composer edits that
/// thread only, and a change of the Mono's values never touches an existing thread.
impl Monos {
    /// The harness and model a Threads Mono's threads use, from its settings or the app defaults.
    pub fn threads_choice(&self, mono: &str) -> Option<(Kind, Option<String>)> {
        let row = self
            .roster
            .get(mono)
            .filter(|m| m.chat_type == ChatType::Threads)?;
        let set = row.chat_defaults.clone().unwrap_or_default();
        let kind = set
            .harness
            .as_deref()
            .and_then(Kind::parse)
            .or_else(|| self.prefs.default_provider.as_deref().and_then(Kind::parse))
            .unwrap_or(Kind::Codex);
        let model = set
            .model
            .filter(|_| set.harness.as_deref().and_then(Kind::parse) == Some(kind))
            .or_else(|| self.prefs.default_models.get(kind.id()).cloned());
        Some((kind, model))
    }
    /// The model a new thread of a Threads Mono runs instead of the stored `model`, when the
    /// account's loaded catalog (hidden models counted) no longer has it and names a default; its
    /// effort is the stored one if the new model has it, else the model's own default. `None`
    /// when the model is listed or hidden, or the catalog is empty, failed or has no default.
    pub(super) fn threads_model_fallback(
        &self,
        kind: Kind,
        model: &str,
        effort: Option<&str>,
        account: Option<&str>,
        cx: &App,
    ) -> Option<ModelFallback> {
        let center = crate::accounts::get(cx)?.read(cx);
        let profile = match account {
            Some(id) if id == monocode_core::accounts::DEFAULT || center.book.exists(kind, id) => {
                center.profile(id)
            }
            _ => center.selected(kind, &super::chief::home_dir()),
        };
        let found = monocode_core::catalog::unlisted_fallback(kind, &profile, model)?;
        let effort = match effort {
            Some(effort)
                if found.efforts.is_empty() || found.efforts.iter().any(|e| e == effort) =>
            {
                Some(effort.to_owned())
            }
            _ => found.default_effort.clone(),
        };
        Some(ModelFallback {
            id: found.id,
            name: found.name,
            effort,
        })
    }
    /// A choice's model and effort, as the session it starts runs them (see
    /// `threads_model_fallback`).
    pub(super) fn resolve_choice_model(
        &self,
        harness: Option<&str>,
        model: &mut Option<String>,
        effort: &mut Option<String>,
        account: Option<&str>,
        cx: &App,
    ) {
        if let Some(kind) = harness.and_then(Kind::parse)
            && let Some(stored) = model.as_deref()
            && let Some(fallback) =
                self.threads_model_fallback(kind, stored, effort.as_deref(), account, cx)
        {
            *model = Some(fallback.id);
            *effort = fallback.effort;
        }
    }
    /// The effort a new thread of a Threads Mono starts with (a Mono's chat is low effort unless
    /// its settings say otherwise).
    pub fn threads_effort(&self, mono: &str) -> Option<String> {
        let row = self
            .roster
            .get(mono)
            .filter(|m| m.chat_type == ChatType::Threads)?;
        let set = row.chat_defaults.as_ref();
        Some(
            set.and_then(|d| d.effort.clone())
                .unwrap_or_else(|| "low".into()),
        )
    }
    /// What a new thread of a Threads Mono may do without asking.
    pub fn threads_access(&self, mono: &str) -> monocode_core::agent::AccessMode {
        self.roster
            .get(mono)
            .and_then(|m| m.chat_defaults.as_ref()?.access)
            .unwrap_or(monocode_core::agent::AccessMode::Auto)
    }
    /// Changes a Threads Mono's own chat settings and saves them. Only what is not a thread
    /// follows: the channel's drafts, which show them. A thread that exists keeps its own values.
    pub fn set_threads_defaults(
        &mut self,
        mono: &str,
        change: impl FnOnce(&mut monocode_core::mono::ChatDefaults),
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self
            .roster
            .get_mut(mono)
            .filter(|m| m.chat_type == ChatType::Threads)
        else {
            return;
        };
        let mut next = row.chat_defaults.clone().unwrap_or_default();
        change(&mut next);
        if row.chat_defaults.as_ref() == Some(&next) {
            return;
        }
        row.chat_defaults = Some(next.clone());
        self.save(cx);
        for view in self.draft_views(mono) {
            self.apply_defaults_to_draft(&view, &next, cx);
        }
        self.changed(cx);
    }
    /// Moves a draft composer to the Mono's values. The draft is a blank conversation that is
    /// never sent from, so every part takes effect at once. False when it could not now.
    pub(super) fn apply_defaults_to_draft(
        &mut self,
        view: &Entity<Conversation>,
        defaults: &monocode_core::mono::ChatDefaults,
        cx: &mut Context<Self>,
    ) -> bool {
        let now = runs_on(view.read(cx));
        if !now.settled || now.restoring {
            return false;
        }
        // A model the account withdrew shows as the one its threads will run.
        let mut resolved = defaults.clone();
        self.resolve_choice_model(
            defaults.harness.as_deref(),
            &mut resolved.model,
            &mut resolved.effort,
            defaults.account.as_deref(),
            cx,
        );
        let defaults = &resolved;
        if let Some(kind) = defaults.harness.as_deref().and_then(Kind::parse)
            && (now.provider != kind.id()
                || (defaults.model.is_some() && now.model != defaults.model))
        {
            let model = defaults.model.clone();
            if view
                .update(cx, |v, cx| v.mono_config(kind, model, HashMap::new(), cx))
                .is_err()
            {
                return false;
            }
        }
        let now = runs_on(view.read(cx));
        // An unset effort is the one `threads_effort` resolves: low.
        let effort = defaults.effort.as_deref().unwrap_or("low");
        if now.effort.as_deref().unwrap_or("") != effort {
            view.update(cx, |v, cx| v.mono_apply_effort(effort, cx));
        }
        if let Some(access) = defaults.access
            && now.access != access
        {
            view.update(cx, |v, cx| v.mono_apply_access(access, cx));
        }
        if let Some(center) = crate::accounts::get(cx) {
            let kind = Kind::from_id(&now.provider);
            // A Mono that names no account runs its threads on the one a new session of a
            // Single Mono gets (the one chosen for the folder, else the default one), as a
            // thread resolves it when it is made. The draft shows that, not what it resolved
            // when it was made.
            let wanted = match defaults.account.as_deref() {
                Some(id) => (id == monocode_core::accounts::DEFAULT
                    || center.read(cx).book.exists(kind, id))
                .then(|| center.read(cx).profile(id)),
                None => {
                    let cwd = view.read(cx).summary.cwd.clone();
                    Some(center.read(cx).selected(kind, &cwd))
                }
            };
            if let Some(profile) = wanted
                && now.account != profile.id
                && !view.update(cx, |v, cx| v.mono_pick_account(profile, cx))
            {
                // Not ready to change account now: asked again at its next change.
                return false;
            }
        }
        true
    }
    /// The model picked in a Threads Mono's settings. Another harness drops the account and
    /// effort that belonged to the old one; the same harness keeps them.
    pub fn pick_threads_model(
        &mut self,
        mono: &str,
        harness: Kind,
        model: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some((current, _)) = self.threads_choice(mono) else {
            return;
        };
        self.set_threads_defaults(
            mono,
            |d| {
                if current != harness {
                    d.account = None;
                    d.effort = None;
                }
                d.harness = Some(harness.id().to_owned());
                d.model = model;
            },
            cx,
        );
    }
    /// What the user picked in a channel composer is the Mono's own choice from then on: its
    /// settings page shows it and new threads start with it. Nothing else follows but the other
    /// channel composers. A reply draft of a thread keeps what it was given to that thread.
    pub(super) fn adopt_draft_choice(
        &mut self,
        mono: &str,
        view: &Entity<Conversation>,
        what: crate::conversation::Choice,
        cx: &mut Context<Self>,
    ) {
        use crate::conversation::Choice;
        if !self.is_threads(mono) {
            return;
        }
        let now = runs_on(view.read(cx));
        let resolved_effort = self.threads_effort(mono);
        // The draft's account as a choice (an account pick): `None` when it is what a Mono that
        // names none resolves to (the folder's choice, else the default account).
        let resolved = crate::accounts::get(cx).map(|center| {
            center
                .read(cx)
                .selected(Kind::from_id(&now.provider), &view.read(cx).summary.cwd)
                .id
        });
        let pinned_account =
            (resolved.as_deref() != Some(now.account.as_str())).then(|| now.account.clone());
        let stored = self
            .roster
            .get(mono)
            .and_then(|m| m.chat_defaults.clone())
            .unwrap_or_default();
        let standing_in = what == Choice::Model
            && stored.model.as_deref().is_some_and(|model| {
                stored.harness.as_deref() == Some(now.provider.as_str())
                    && self
                        .threads_model_fallback(
                            Kind::from_id(&now.provider),
                            model,
                            None,
                            stored.account.as_deref(),
                            cx,
                        )
                        .is_some_and(|f| Some(f.id) == now.model)
            });
        let Some(row) = self.roster.get_mut(mono) else {
            return;
        };
        let before = row.chat_defaults.clone().unwrap_or_default();
        // The effort the draft shows after a same-harness model pick (the pick resets it to the
        // model's preferred one) is the Mono's: re-applied to the draft below.
        let kept_effort = resolved_effort;
        let mut same_harness_pick = false;
        let mut next = before.clone();
        match what {
            Choice::Model => {
                // The draft showing the stand-in of a withdrawn stored model is not a pick.
                if standing_in {
                    return;
                }
                let moved = next.harness.as_deref() != Some(now.provider.as_str());
                next.harness = Some(now.provider.clone());
                next.model = now.model.clone();
                if moved {
                    // The effort and account that belonged to the old harness. A model pick
                    // is not an account choice: the draft's account may be stale, and pinning
                    // it would freeze it for every new thread. The Mono resolves it again.
                    next.effort = now.effort.clone();
                    next.account = None;
                } else {
                    same_harness_pick = true;
                    next.effort = kept_effort.clone();
                }
            }
            Choice::Effort => next.effort = now.effort.clone(),
            Choice::Access => next.access = Some(now.access),
            Choice::Account => {
                if before.account.is_some() || pinned_account.is_some() {
                    next.account = Some(now.account.clone());
                }
            }
        }
        let changed = next != before;
        if changed {
            row.chat_defaults = Some(next.clone());
            self.save(cx);
        }
        if same_harness_pick {
            self.apply_defaults_to_draft(view, &next, cx);
        }
        if !changed {
            return;
        }
        for other in self.draft_views(mono) {
            if other.entity_id() != view.entity_id() {
                self.apply_defaults_to_draft(&other, &next, cx);
            }
        }
        self.changed(cx);
    }
}
