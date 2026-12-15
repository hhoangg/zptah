//! Mono chat threads: the index of a Mono's channel (`mono_threads`), its keyset paging, counts,
//! text search and the migration that gives each Single Mono its permanent thread (spec 5.3).
//!
//! Only the index lives here. Transcripts stay in the session storage. Every function takes a
//! plain connection and an injected `now_ms`, so the module has no clock. The only process state is the set of databases whose schema is
//! ensured and the once-only log of claimed sessions.
use super::{ChatType, Mono};
pub use rusqlite::Connection;
use rusqlite::{params, params_from_iter, types::Value, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

mod find;
#[cfg(test)]
pub(crate) use find::rows_loaded as find_rows_loaded;
#[cfg(test)]
pub(crate) use find::statement_work as find_statement_work;
pub use find::{
    reply_excerpt, search_page, search_roots_page, thread_sessions, HitCursor, HitPage, ThreadHit,
};
mod target;
pub use target::{resolve_target, RouteEvent, Target};

/// Rows per page of the channel (13.2).
pub const PAGE_SIZE: usize = 100;
/// The excerpt kept for search and the channel row.
pub const EXCERPT_CHARS: usize = 500;
/// The most characters of a chat row's reply that are stored.
pub const CHAT_REPLY_MAX_CHARS: usize = 8000;
/// Executed where `BROWSER_TABLES` is: the native store and the shared mode's settings database.
/// The FTS table is an external-content table, so its triggers use the special `'delete'`
/// command to remove an entry.
pub(crate) const MONO_THREADS_TABLE: &str = "CREATE TABLE IF NOT EXISTS mono_threads(
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,
  mono_id TEXT NOT NULL,
  source TEXT NOT NULL,
  source_ref TEXT,
  author TEXT NOT NULL,
  root_excerpt TEXT NOT NULL,
  root_body TEXT,
  status TEXT NOT NULL,
  reply_count INTEGER NOT NULL DEFAULT 0,
  last_activity_at INTEGER NOT NULL,
  unread INTEGER NOT NULL DEFAULT 0,
  seen_rows INTEGER NOT NULL DEFAULT 0,
  session_id INTEGER,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS mono_threads_activity ON mono_threads(mono_id, last_activity_at DESC, id);
CREATE INDEX IF NOT EXISTS mono_threads_status ON mono_threads(mono_id, status);
CREATE INDEX IF NOT EXISTS mono_threads_unread ON mono_threads(mono_id) WHERE unread = 1;
CREATE UNIQUE INDEX IF NOT EXISTS mono_threads_session ON mono_threads(session_id) WHERE session_id IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS mono_threads_single ON mono_threads(mono_id) WHERE source = 'single';
CREATE UNIQUE INDEX IF NOT EXISTS mono_threads_main ON mono_threads(mono_id) WHERE source = 'main';
CREATE VIRTUAL TABLE IF NOT EXISTS mono_threads_fts USING fts5(
  root_excerpt, content='mono_threads', content_rowid='seq', tokenize='trigram case_sensitive 0'
);
CREATE TRIGGER IF NOT EXISTS mono_threads_fts_insert AFTER INSERT ON mono_threads BEGIN
  INSERT INTO mono_threads_fts(rowid, root_excerpt) VALUES (new.seq, new.root_excerpt);
END;
CREATE TRIGGER IF NOT EXISTS mono_threads_fts_delete AFTER DELETE ON mono_threads BEGIN
  INSERT INTO mono_threads_fts(mono_threads_fts, rowid, root_excerpt) VALUES ('delete', old.seq, old.root_excerpt);
END;
CREATE TRIGGER IF NOT EXISTS mono_threads_fts_update AFTER UPDATE OF root_excerpt ON mono_threads BEGIN
  INSERT INTO mono_threads_fts(mono_threads_fts, rowid, root_excerpt) VALUES ('delete', old.seq, old.root_excerpt);
  INSERT INTO mono_threads_fts(rowid, root_excerpt) VALUES (new.seq, new.root_excerpt);
END;";

pub fn new_thread_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThreadSource {
    /// The one permanent thread of a Single Mono.
    Single,
    /// The hidden row that owns a Threads Mono's main channel session (one per Mono). It is not a
    /// thread of the channel: paging, counts and search skip it, while session lookups keep it.
    Main,
    /// A plain chat message in the main channel of a Threads Mono, answered in place. The user's
    /// text is the root excerpt and the agent's reply is in [`RootBody::reply`].
    Chat,
    You,
    Habit,
    Heartbeat,
    Workflow,
    Mono,
}
impl ThreadSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Main => "main",
            Self::Chat => "chat",
            Self::You => "you",
            Self::Habit => "habit",
            Self::Heartbeat => "heartbeat",
            Self::Workflow => "workflow",
            Self::Mono => "mono",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "single" => Self::Single,
            "main" => Self::Main,
            "chat" => Self::Chat,
            "you" => Self::You,
            "habit" => Self::Habit,
            "heartbeat" => Self::Heartbeat,
            "workflow" => Self::Workflow,
            "mono" => Self::Mono,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadStatus {
    Running,
    NeedsInput,
    Failed,
    /// The thread's account hit its usage limit (not a question, not a failure).
    Limit,
    Done,
    Quiet,
}
impl ThreadStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::NeedsInput => "needs_input",
            Self::Failed => "failed",
            Self::Limit => "limit",
            Self::Done => "done",
            Self::Quiet => "quiet",
        }
    }
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "running" => Self::Running,
            "needs_input" => Self::NeedsInput,
            "failed" => Self::Failed,
            "limit" => Self::Limit,
            "done" => Self::Done,
            "quiet" => Self::Quiet,
            _ => return None,
        })
    }
}

/// When and how a scheduled report ran (stored inside `root_body`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunInfo {
    pub started_ms: u64,
    pub finished_ms: u64,
    pub schedule: Option<String>,
    pub run_number: Option<u64>,
}
impl RunInfo {
    /// The run as the channel and the seed row say it: `Ran 20:00 (every 8h), took 12 min` for a
    /// habit or heartbeat, `Run #14 finished 15:12 (started 14:20)` for a workflow. `clock`
    /// formats a time in ms.
    pub fn describe(&self, source: ThreadSource, clock: impl Fn(u64) -> String) -> String {
        if let (ThreadSource::Workflow, Some(number)) = (source, self.run_number) {
            return format!(
                "Run #{number} finished {} (started {})",
                clock(self.finished_ms),
                clock(self.started_ms)
            );
        }
        let took = self.finished_ms.saturating_sub(self.started_ms);
        let took = if took < 60_000 {
            format!("{} s", took / 1000)
        } else {
            format!("{} min", took / 60_000)
        };
        match &self.schedule {
            Some(schedule) => format!("Ran {} ({schedule}), took {took}", clock(self.started_ms)),
            None => format!("Ran {}, took {took}", clock(self.started_ms)),
        }
    }
    /// [`Self::describe`] with the local time zone.
    pub fn describe_local(&self, source: ThreadSource) -> String {
        self.describe(source, |ms| {
            chrono::DateTime::from_timestamp_millis(ms as i64)
                .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                .unwrap_or_default()
        })
    }
}

/// The JSON kept in `root_body` of a report thread.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RootBody {
    pub text: String,
    pub run: Option<RunInfo>,
    /// The `mono-card` rows of the report (each the card's JSON), shown under the report.
    pub cards: Vec<String>,
    /// The agent's direct answer of a [`ThreadSource::Chat`] row, capped at
    /// [`CHAT_REPLY_MAX_CHARS`]. `None` until the turn has answered.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// A chat message that waits for the agent's current turn to end.
    #[serde(skip_serializing_if = "is_false")]
    pub queued: bool,
    /// The files the user attached to a [`ThreadSource::Chat`] message, so a retry of a row whose
    /// message already left the outbox sends them again. Absent from the JSON when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
}
fn is_false(value: &bool) -> bool {
    !*value
}
impl RootBody {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| self.text.clone())
    }
    /// Reads a stored `root_body`. A body that is not this JSON (an older row, a plain text) is
    /// the report text itself.
    pub fn parse(stored: &str) -> Self {
        serde_json::from_str::<Self>(stored).unwrap_or_else(|_| Self {
            text: stored.to_owned(),
            ..Self::default()
        })
    }
}

/// One row of `mono_threads`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonoThread {
    pub id: String,
    pub mono_id: String,
    pub source: ThreadSource,
    pub source_ref: Option<String>,
    pub author: String,
    pub root_excerpt: String,
    pub root_body: Option<String>,
    pub status: ThreadStatus,
    pub reply_count: u64,
    pub last_activity_at: u64,
    pub unread: bool,
    pub seen_rows: u64,
    pub session_id: Option<i64>,
    pub created_at: u64,
}
impl MonoThread {
    /// A new thread with nothing but its root: no replies, unread only when `unread`.
    pub fn new(
        mono_id: &str,
        source: ThreadSource,
        author: &str,
        text: &str,
        status: ThreadStatus,
        now_ms: u64,
    ) -> Self {
        Self {
            id: new_thread_id(),
            mono_id: mono_id.into(),
            source,
            source_ref: None,
            author: author.into(),
            root_excerpt: excerpt(text),
            root_body: None,
            status,
            reply_count: 0,
            last_activity_at: now_ms,
            unread: false,
            seen_rows: 0,
            session_id: None,
            created_at: now_ms,
        }
    }
}

impl MonoThread {
    /// A plain chat message of the user in the main channel of a Threads Mono: author `You`,
    /// `text` as the root, no session. It is `Running` while the agent answers, or `Quiet` while
    /// `queued` (it waits for the turn in progress). Insert it with [`insert`], then close it with
    /// [`start_chat`] and [`finish_chat`].
    pub fn new_chat(mono_id: &str, text: &str, queued: bool, now_ms: u64) -> Self {
        Self::new_chat_with(mono_id, text, queued, Vec::new(), now_ms)
    }

    /// [`Self::new_chat`] for a message that carries `attachments` (file paths).
    pub fn new_chat_with(
        mono_id: &str,
        text: &str,
        queued: bool,
        attachments: Vec<String>,
        now_ms: u64,
    ) -> Self {
        let status = if queued {
            ThreadStatus::Quiet
        } else {
            ThreadStatus::Running
        };
        let mut row = Self::new(mono_id, ThreadSource::Chat, "You", text, status, now_ms);
        let body = RootBody {
            text: text.to_owned(),
            queued,
            attachments,
            ..RootBody::default()
        };
        row.root_body = Some(body.to_json());
        row
    }

    /// What the provider reads first when a report thread gets its session: the report with its
    /// author and run info (6), and the report's cards.
    pub fn seed(&self) -> Option<(String, Vec<String>)> {
        let body = RootBody::parse(self.root_body.as_deref()?);
        let head = match &body.run {
            Some(run) => format!(
                "[Report] {} \u{b7} {}",
                self.author,
                run.describe_local(self.source)
            ),
            None => format!("[Report] {}", self.author),
        };
        // Report text comes from other sessions: it never carries the header of a Chief command.
        let clean = super::chief::neutralize_chief_header;
        Some((
            clean(&format!("{head}\n\n{}", body.text)),
            body.cards.iter().map(|card| clean(card)).collect(),
        ))
    }
}

/// A quiet post (a card, a remote update result) waiting for the view of a Threads Mono's thread.
/// It is saved with the Mono, so it survives a restart; `source` and `author` are those of the
/// thread, to make its root again if the thread is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeldPost {
    pub thread: String,
    pub role: String,
    pub text: String,
    pub source: ThreadSource,
    pub author: String,
    /// The run a held report came from, so a thread that was deleted meanwhile is recreated
    /// with its run info.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunInfo>,
}

pub fn excerpt(text: &str) -> String {
    text.chars().take(EXCERPT_CHARS).collect()
}

/// Where the next older page starts: strictly after this `(last_activity_at, id)` in the
/// channel order (newest first, ties by id ascending).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadCursor {
    pub last_activity_at: u64,
    pub id: String,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadPage {
    pub threads: Vec<MonoThread>,
    /// `Some` when the page is full, so an older page may exist.
    pub next: Option<ThreadCursor>,
}
/// The SQL for "the row's source is `source`" as the channel's From filter reads it: `You` also
/// takes the plain chat messages the user wrote (`Chat`), which are the user's own posts.
pub(crate) fn source_clause(column: &str, source: ThreadSource, values: &mut Vec<Value>) -> String {
    if source == ThreadSource::You {
        return format!(" AND {column} IN ('you','chat')");
    }
    values.push(Value::from(source.as_str().to_owned()));
    format!(" AND {column}=?{}", values.len())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadFilter {
    pub status: Option<ThreadStatus>,
    pub unread_only: bool,
    pub source: Option<ThreadSource>,
    /// Leave out the plain chat messages of the main channel (`ThreadSource::Chat`): what the
    /// agent lists as threads.
    pub without_chat: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadCounts {
    pub running: u64,
    pub needs_input: u64,
    pub unread: u64,
    pub failed: u64,
    /// Threads stopped by a usage limit.
    pub limited: u64,
}

const COLUMNS: &str = "id,mono_id,source,source_ref,author,root_excerpt,root_body,status,\
    reply_count,last_activity_at,unread,seen_rows,session_id,created_at";

/// Ends the message of an error that a later try can get past (the database was busy or locked).
const TRANSIENT_MARK: &str = " [transient]";

/// Whether a later try of the same write can succeed: only a busy or locked database. A
/// constraint or any other failure repeats forever.
pub fn is_transient(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(failure, _)
            if matches!(
                failure.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
    )
}

/// The message of an error that [`is_transient_message`] reports as transient.
pub fn transient_message(message: &str) -> String {
    format!("{message}{TRANSIENT_MARK}")
}

/// [`is_transient`] for the message a store function of this module returned.
pub fn is_transient_message(message: &str) -> bool {
    message.ends_with(TRANSIENT_MARK)
}

pub(crate) fn sql<T>(result: rusqlite::Result<T>) -> Result<T, String> {
    result.map_err(|e| {
        if is_transient(&e) {
            transient_message(&e.to_string())
        } else {
            e.to_string()
        }
    })
}
pub(crate) fn int(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}
fn from_row(row: &Row) -> rusqlite::Result<MonoThread> {
    let bad = |what: &str, text: String| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("unknown thread {what}: {text}").into(),
        )
    };
    let source: String = row.get(2)?;
    let status: String = row.get(7)?;
    Ok(MonoThread {
        id: row.get(0)?,
        mono_id: row.get(1)?,
        source: ThreadSource::parse(&source).ok_or_else(|| bad("source", source.clone()))?,
        source_ref: row.get(3)?,
        author: row.get(4)?,
        root_excerpt: row.get(5)?,
        root_body: row.get(6)?,
        status: ThreadStatus::parse(&status).ok_or_else(|| bad("status", status.clone()))?,
        reply_count: row.get::<_, i64>(8)?.max(0) as u64,
        last_activity_at: row.get::<_, i64>(9)?.max(0) as u64,
        unread: row.get::<_, i64>(10)? != 0,
        seen_rows: row.get::<_, i64>(11)?.max(0) as u64,
        session_id: row.get(12)?,
        created_at: row.get::<_, i64>(13)?.max(0) as u64,
    })
}

/// Creates the tables, indexes, FTS table and triggers. Idempotent.
pub fn ensure_schema(conn: &Connection) -> Result<(), String> {
    sql(conn.execute_batch(MONO_THREADS_TABLE))
}

/// The one INSERT of a thread row.
fn insert_row(conn: &Connection, t: &MonoThread) -> Result<usize, String> {
    sql(conn.execute(
        &format!("INSERT INTO mono_threads({COLUMNS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)"),
        params![
            t.id,
            t.mono_id,
            t.source.as_str(),
            t.source_ref,
            t.author,
            t.root_excerpt,
            t.root_body,
            t.status.as_str(),
            int(t.reply_count),
            int(t.last_activity_at),
            t.unread as i64,
            int(t.seen_rows),
            t.session_id,
            int(t.created_at),
        ],
    ))
}

pub fn insert(conn: &Connection, t: &MonoThread) -> Result<(), String> {
    insert_row(conn, t).map(|_| ())
}

pub fn get(conn: &Connection, id: &str) -> Result<Option<MonoThread>, String> {
    sql(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM mono_threads WHERE id=?1"),
            [id],
            from_row,
        )
        .optional())
}

/// The Mono that owns `session`, whether it is a Single Mono's own session or the session of one
/// of its threads (looked up through the unique `session_id` index).
pub fn mono_of_thread_session<'a>(
    conn: &Connection,
    roster: &'a super::Roster,
    session: i64,
) -> Option<&'a Mono> {
    roster.of_thread_session(session, |id| {
        by_session(conn, id).ok().flatten().map(|t| t.mono_id)
    })
}

/// The thread that owns `session`, through the unique `session_id` index.
pub fn by_session(conn: &Connection, session: i64) -> Result<Option<MonoThread>, String> {
    sql(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM mono_threads WHERE session_id=?1"),
            [session],
            from_row,
        )
        .optional())
}

/// Sets the status and counts it as activity.
pub fn set_status(
    conn: &Connection,
    id: &str,
    status: ThreadStatus,
    now_ms: u64,
) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET status=?2, last_activity_at=?3 WHERE id=?1",
        params![id, status.as_str(), int(now_ms)],
    ))
    .map(|n| n > 0)
}

/// A new reply: one more reply, new activity and, when `unread`, the unread mark.
pub fn record_reply(
    conn: &Connection,
    id: &str,
    now_ms: u64,
    unread: bool,
) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET reply_count=reply_count+1, last_activity_at=?2,
         unread=CASE WHEN ?3 THEN 1 ELSE unread END WHERE id=?1",
        params![id, int(now_ms), unread],
    ))
    .map(|n| n > 0)
}

pub fn set_unread(conn: &Connection, id: &str, unread: bool) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET unread=?2 WHERE id=?1",
        params![id, unread as i64],
    ))
    .map(|n| n > 0)
}

/// The thread was opened: everything up to `seen_rows` is read.
pub fn mark_seen(conn: &Connection, id: &str, seen_rows: u64) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET unread=0, seen_rows=?2 WHERE id=?1",
        params![id, int(seen_rows)],
    ))
    .map(|n| n > 0)
}

pub fn set_reply_count(conn: &Connection, id: &str, count: u64) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET reply_count=?2 WHERE id=?1",
        params![id, int(count)],
    ))
    .map(|n| n > 0)
}

/// Attaches the session a report thread got on its first reply.
pub fn set_session(conn: &Connection, id: &str, session: Option<i64>) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET session_id=?2 WHERE id=?1",
        params![id, session],
    ))
    .map(|n| n > 0)
}

/// The live state of a thread that has a session, written by session id (the unique index), so the
/// writer needs neither the thread id nor a read first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveState {
    pub session: i64,
    pub status: ThreadStatus,
    pub unread: bool,
    pub seen_rows: u64,
    pub reply_count: u64,
    /// New activity at this time (a reply or a status change); `None` keeps `last_activity_at`.
    pub activity_at: Option<u64>,
}

/// Writes a [`LiveState`] to the row that owns its session. False when no row owns it.
pub fn apply_live(conn: &Connection, live: &LiveState) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET status=?2, unread=?3, seen_rows=?4, reply_count=?5,
         last_activity_at=COALESCE(?6, last_activity_at) WHERE session_id=?1",
        params![
            live.session,
            live.status.as_str(),
            live.unread as i64,
            int(live.seen_rows),
            int(live.reply_count),
            live.activity_at.map(int),
        ],
    ))
    .map(|n| n > 0)
}

/// Deletes every row of a Mono (it was deleted) and returns the sessions they owned.
pub fn delete_mono_rows(conn: &Connection, mono_id: &str) -> Result<Vec<i64>, String> {
    let mut stmt = sql(conn.prepare(
        "SELECT session_id FROM mono_threads WHERE mono_id=?1 AND session_id IS NOT NULL",
    ))?;
    let sessions = sql(stmt.query_map([mono_id], |row| row.get::<_, i64>(0)))?
        .collect::<rusqlite::Result<Vec<_>>>();
    let sessions = sql(sessions)?;
    drop(stmt);
    sql(conn.execute("DELETE FROM mono_threads WHERE mono_id=?1", [mono_id]))?;
    Ok(sessions)
}

/// The ids of every row of a Mono, the hidden main row included (for cleanup on delete).
pub fn thread_ids_of(conn: &Connection, mono_id: &str) -> Result<Vec<String>, String> {
    let mut stmt = sql(conn.prepare("SELECT id FROM mono_threads WHERE mono_id=?1"))?;
    let rows = sql(stmt.query_map([mono_id], |row| row.get::<_, String>(0)))?
        .collect::<rusqlite::Result<Vec<_>>>();
    sql(rows)
}

/// The sessions of every thread of a Mono.
pub fn sessions_of(conn: &Connection, mono_id: &str) -> Result<Vec<i64>, String> {
    let mut stmt = sql(conn.prepare(
        "SELECT session_id FROM mono_threads WHERE mono_id=?1 AND session_id IS NOT NULL",
    ))?;
    let rows = sql(stmt.query_map([mono_id], |row| row.get::<_, i64>(0)))?
        .collect::<rusqlite::Result<Vec<_>>>();
    sql(rows)
}

/// `(session, mono id, thread id)` of every thread that has a session: the index a UI keeps in
/// memory so it never asks the store which thread a session belongs to.
pub fn session_index(conn: &Connection) -> Result<Vec<(i64, String, String)>, String> {
    let mut stmt = sql(conn
        .prepare("SELECT session_id, mono_id, id FROM mono_threads WHERE session_id IS NOT NULL"))?;
    let rows = sql(stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))))?
        .collect::<rusqlite::Result<Vec<_>>>();
    sql(rows)
}

/// When the Mono's channel last moved (0 when it has no thread yet; the main row is no thread).
pub fn last_activity(conn: &Connection, mono_id: &str) -> Result<u64, String> {
    sql(conn.query_row(
        "SELECT COALESCE(MAX(last_activity_at),0) FROM mono_threads
         WHERE mono_id=?1 AND source<>'main'
         AND NOT (source='single' AND EXISTS (SELECT 1 FROM mono_threads WHERE mono_id=?1 AND source='main'))",
        [mono_id],
        |row| row.get::<_, i64>(0).map(|n| n.max(0) as u64),
    ))
}

pub fn set_excerpt(conn: &Connection, id: &str, text: &str) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET root_excerpt=?2 WHERE id=?1",
        params![id, excerpt(text)],
    ))
    .map(|n| n > 0)
}

/// Replaces the root body of a report thread (a run finished: its report fills the thread the
/// run made for a card or a launch) and its excerpt, and marks it unread again.
pub fn set_root(conn: &Connection, id: &str, text: &str, body: &str) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET root_excerpt=?2, root_body=?3, unread=1 WHERE id=?1",
        params![id, excerpt(text), body],
    ))
    .map(|n| n > 0)
}

/// Rewrites the body of a chat row and its status in one statement. False when the row is gone
/// or is not a chat row.
fn update_chat(
    conn: &Connection,
    id: &str,
    status: ThreadStatus,
    now_ms: u64,
    change: impl FnOnce(&mut RootBody),
) -> Result<bool, String> {
    let Some(row) = get(conn, id)?.filter(|row| row.source == ThreadSource::Chat) else {
        return Ok(false);
    };
    let mut body = row
        .root_body
        .as_deref()
        .map(RootBody::parse)
        .unwrap_or_else(|| RootBody {
            text: row.root_excerpt.clone(),
            ..RootBody::default()
        });
    change(&mut body);
    sql(conn.execute(
        "UPDATE mono_threads SET root_body=?2, status=?3, last_activity_at=?4,
         reply_count=?5 WHERE id=?1",
        params![
            id,
            body.to_json(),
            status.as_str(),
            int(now_ms),
            i64::from(body.reply.is_some())
        ],
    ))
    .map(|n| n > 0)
}

/// A queued chat row's turn began: it is no longer queued and becomes `Running`.
pub fn start_chat(conn: &Connection, id: &str, now_ms: u64) -> Result<bool, String> {
    update_chat(conn, id, ThreadStatus::Running, now_ms, |body| {
        body.queued = false
    })
}

/// A chat row waits for its turn again (the user retried it): `Quiet`, queued, with no answer.
/// `message` is the outbox message that carries it now.
pub fn requeue_chat(
    conn: &Connection,
    id: &str,
    message: &str,
    now_ms: u64,
) -> Result<bool, String> {
    let changed = update_chat(conn, id, ThreadStatus::Quiet, now_ms, |body| {
        body.queued = true;
        body.reply = None;
    })?;
    if changed {
        sql(conn.execute(
            "UPDATE mono_threads SET source_ref=?2 WHERE id=?1",
            params![id, message],
        ))?;
    }
    Ok(changed)
}

/// Points a chat row at the outbox message that carries it now (a failed turn put it back under
/// a new id).
pub fn set_chat_message(conn: &Connection, id: &str, message: &str) -> Result<bool, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET source_ref=?2 WHERE id=?1 AND source='chat'",
        params![id, message],
    ))
    .map(|n| n > 0)
}

/// A chat row was answered in the channel: stores `reply` (cut at [`CHAT_REPLY_MAX_CHARS`]), clears
/// `queued` and sets `status` (`Done` for an answer, `Failed` when the turn failed). A chat row
/// that is answered counts as one reply.
pub fn finish_chat(
    conn: &Connection,
    id: &str,
    reply: &str,
    status: ThreadStatus,
    now_ms: u64,
) -> Result<bool, String> {
    let reply: String = reply.chars().take(CHAT_REPLY_MAX_CHARS).collect();
    update_chat(conn, id, status, now_ms, |body| {
        body.queued = false;
        body.reply = Some(reply);
    })
}

pub fn delete(conn: &Connection, id: &str) -> Result<bool, String> {
    sql(conn.execute("DELETE FROM mono_threads WHERE id=?1", [id])).map(|n| n > 0)
}

/// One page of a Mono's channel, newest first, by keyset (13.2). No `OFFSET`.
pub fn page(
    conn: &Connection,
    mono_id: &str,
    filter: &ThreadFilter,
    after: Option<&ThreadCursor>,
) -> Result<ThreadPage, String> {
    let (query, values) = page_query(mono_id, filter, after);
    let mut stmt = sql(conn.prepare(&query))?;
    let rows = sql(stmt.query_map(params_from_iter(values), from_row))?;
    let threads = sql(rows.collect::<Result<Vec<_>, _>>())?;
    let next = (threads.len() == PAGE_SIZE)
        .then(|| threads.last())
        .flatten()
        .map(|t| ThreadCursor {
            last_activity_at: t.last_activity_at,
            id: t.id.clone(),
        });
    Ok(ThreadPage { threads, next })
}

/// The SQL and parameters of `page`, exposed so tests can ask SQLite for its plan.
pub(crate) fn page_query(
    mono_id: &str,
    filter: &ThreadFilter,
    after: Option<&ThreadCursor>,
) -> (String, Vec<Value>) {
    // The order matches the `mono_threads_activity` index (`last_activity_at DESC, id`), so the
    // page is an index range scan with no sort. A row-value compare would not use that index.
    let mut query =
        format!("SELECT {COLUMNS} FROM mono_threads WHERE mono_id=?1 AND source<>'main'");
    // A Mono with a main row is a Threads Mono: a permanent `single` row it may hold (written by a
    // build that read it as Single) is no thread and stays out of its channel.
    query.push_str(&format!(
        " AND NOT (source='single' AND EXISTS ({HAS_MAIN_ROW}))"
    ));
    let mut values = vec![Value::from(mono_id.to_owned())];
    if let Some(status) = filter.status {
        values.push(Value::from(status.as_str().to_owned()));
        query.push_str(&format!(" AND status=?{}", values.len()));
    }
    if filter.unread_only {
        query.push_str(" AND unread=1");
    }
    if let Some(source) = filter.source {
        query.push_str(&source_clause("source", source, &mut values));
    }
    if filter.without_chat {
        query.push_str(" AND source<>'chat'");
    }
    if let Some(cursor) = after {
        values.push(Value::from(int(cursor.last_activity_at)));
        let at = values.len();
        values.push(Value::from(cursor.id.clone()));
        let id = values.len();
        query.push_str(&format!(
            " AND (last_activity_at<?{at} OR (last_activity_at=?{at} AND id>?{id}))"
        ));
    }
    query.push_str(&format!(
        " ORDER BY last_activity_at DESC, id ASC LIMIT {PAGE_SIZE}"
    ));
    (query, values)
}

/// Whether `?1` has a main row, which only a Threads Mono has.
const HAS_MAIN_ROW: &str = "SELECT 1 FROM mono_threads WHERE mono_id=?1 AND source='main'";
pub(crate) const COUNT_BY_STATUS: &str =
    "SELECT status, COUNT(*) FROM mono_threads WHERE mono_id=?1 GROUP BY status";
pub(crate) const COUNT_UNREAD: &str =
    "SELECT COUNT(*) FROM mono_threads WHERE mono_id=?1 AND unread=1";
#[cfg(test)]
pub(crate) const BY_SESSION: &str = "SELECT id FROM mono_threads WHERE session_id=?1";

/// Running, needs-input, unread and failed counts from indexed queries (13.3).
pub fn counts(conn: &Connection, mono_id: &str) -> Result<ThreadCounts, String> {
    let mut counts = ThreadCounts::default();
    let mut stmt = sql(conn.prepare(COUNT_BY_STATUS))?;
    let rows = sql(stmt.query_map([mono_id], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?.max(0) as u64,
        ))
    }))?;
    for row in rows {
        let (status, n) = sql(row)?;
        match ThreadStatus::parse(&status) {
            Some(ThreadStatus::Running) => counts.running = n,
            Some(ThreadStatus::NeedsInput) => counts.needs_input = n,
            Some(ThreadStatus::Failed) => counts.failed = n,
            Some(ThreadStatus::Limit) => counts.limited = n,
            _ => {}
        }
    }
    counts.unread = sql(conn.query_row(COUNT_UNREAD, [mono_id], |row| {
        row.get::<_, i64>(0).map(|n| n.max(0) as u64)
    }))?;
    // The indexed queries above are covering, so they cannot see the source: take the hidden
    // main row (one lookup through its unique index) back out.
    if let Some(main) = main_of(conn, mono_id)? {
        // A permanent `single` row a Threads Mono may hold (written by a build that read it as
        // Single) is no thread either.
        if let Some(stray) = single_of(conn, mono_id)? {
            take_out(&mut counts, &stray);
        }
        take_out(&mut counts, &main);
    }
    Ok(counts)
}

/// Takes a row the indexed count queries counted back out of `counts`.
fn take_out(counts: &mut ThreadCounts, row: &MonoThread) {
    let slot = match row.status {
        ThreadStatus::Running => Some(&mut counts.running),
        ThreadStatus::NeedsInput => Some(&mut counts.needs_input),
        ThreadStatus::Failed => Some(&mut counts.failed),
        ThreadStatus::Limit => Some(&mut counts.limited),
        _ => None,
    };
    if let Some(slot) = slot {
        *slot = slot.saturating_sub(1);
    }
    if row.unread {
        counts.unread = counts.unread.saturating_sub(1);
    }
}

pub(crate) const SEARCH: &str =
    "SELECT t.id FROM mono_threads_fts f JOIN mono_threads t ON t.seq=f.rowid
     WHERE mono_threads_fts MATCH ?1 AND t.mono_id=?2 AND t.source<>'main'
     ORDER BY bm25(mono_threads_fts), t.last_activity_at DESC, t.id LIMIT ?3";

/// Threads of `mono_id` whose root excerpt contains `text`, case-insensitive, best match first.
/// A text under three characters cannot use the trigram index, so it falls back to `LIKE`.
#[allow(clippy::let_and_return)] // the binding drops the statement borrow before the block ends
pub fn search(
    conn: &Connection,
    mono_id: &str,
    text: &str,
    limit: usize,
) -> Result<Vec<MonoThread>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let ids: Vec<String> = if text.chars().count() >= 3 {
        // One quoted phrase: user text must never be read as FTS syntax.
        let phrase = format!("\"{}\"", text.replace('"', "\"\""));
        let mut stmt = sql(conn.prepare(SEARCH))?;
        let rows = sql(stmt.query_map(params![phrase, mono_id, limit], |r| r.get(0)))?;
        let ids = sql(rows.collect::<Result<Vec<String>, _>>())?;
        ids
    } else {
        let like = format!(
            "%{}%",
            text.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut stmt = sql(conn.prepare(
            "SELECT id FROM mono_threads WHERE mono_id=?1 AND source<>'main' AND root_excerpt LIKE ?2 ESCAPE '\\'
             ORDER BY last_activity_at DESC, id LIMIT ?3",
        ))?;
        let rows = sql(stmt.query_map(params![mono_id, like, limit], |r| r.get(0)))?;
        let ids = sql(rows.collect::<Result<Vec<String>, _>>())?;
        ids
    };
    let mut found = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(thread) = get(conn, &id)? {
            found.push(thread);
        }
    }
    Ok(found)
}

/// No harness process survives a restart: every `running` row becomes `done` (5.1). Returns how
/// many rows changed. A chat row of the main channel is not settled here: it has no answer to
/// become `done` with, so [`settle_chat_rows`] fails it instead.
pub fn reset_running(conn: &Connection) -> Result<usize, String> {
    sql(conn.execute(
        "UPDATE mono_threads SET status='done' WHERE status='running' AND source<>'chat'",
        [],
    ))
}

/// What a chat row says when a restart cut its turn short.
pub const CHAT_INTERRUPTED: &str = "This was interrupted when the app closed.";

/// The id of the chat row of the outbox message `message`.
pub fn chat_id_of(message: &str) -> String {
    format!("chat-{message}")
}

/// A restart ends every turn and every question: a chat row still `running`, queued,
/// `needs_input` or `limit` that is not waiting in a saved outbox (`waiting` holds the ids of the
/// outbox messages, whose rows keep their state and are delivered again) becomes `failed` with
/// [`CHAT_INTERRUPTED`] as its answer, so it can be retried or dismissed. Returns how many rows
/// changed.
pub fn settle_chat_rows(
    conn: &Connection,
    waiting: &std::collections::HashSet<String>,
    now_ms: u64,
) -> Result<usize, String> {
    let mut stmt = sql(conn.prepare(
        "SELECT id, source_ref FROM mono_threads WHERE source='chat'
         AND status IN ('running','quiet','needs_input','limit')",
    ))?;
    let open = sql(stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
    }))?;
    let open = sql(open.collect::<Result<Vec<_>, _>>())?;
    let mut settled = 0;
    for (id, message) in open {
        if message.is_some_and(|message| waiting.contains(&message)) {
            continue;
        }
        if update_chat(conn, &id, ThreadStatus::Failed, now_ms, |body| {
            body.queued = false;
            if body
                .reply
                .as_deref()
                .is_none_or(|reply| reply.trim().is_empty())
            {
                body.reply = Some(CHAT_INTERRUPTED.to_owned());
            }
        })? {
            settled += 1;
        }
    }
    Ok(settled)
}

/// The (message, chat row) pairs of a Mono whose row id is not that of its message: a message
/// that was sent again after its turn failed kept the row of the first try.
pub fn chat_aliases(conn: &Connection, mono_id: &str) -> Result<Vec<(String, String)>, String> {
    let mut stmt = sql(conn.prepare(
        "SELECT source_ref, id FROM mono_threads WHERE mono_id=?1 AND source='chat'
         AND source_ref IS NOT NULL",
    ))?;
    let rows = sql(stmt.query_map([mono_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }))?;
    let rows = sql(rows.collect::<Result<Vec<_>, _>>())?;
    Ok(rows
        .into_iter()
        .filter(|(message, chat)| *chat != chat_id_of(message))
        .collect())
}

/// The permanent thread of a Single Mono (5.1), through the unique `mono_threads_single` index.
pub fn single_of(conn: &Connection, mono_id: &str) -> Result<Option<MonoThread>, String> {
    sql(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM mono_threads WHERE mono_id=?1 AND source='single'"),
            [mono_id],
            from_row,
        )
        .optional())
}

/// The hidden main row of a Threads Mono: it owns the session of the Mono's main channel. It is
/// found through the unique `mono_threads_main` index and is never listed as a thread.
pub fn main_of(conn: &Connection, mono_id: &str) -> Result<Option<MonoThread>, String> {
    sql(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM mono_threads WHERE mono_id=?1 AND source='main'"),
            [mono_id],
            from_row,
        )
        .optional())
}

/// Gives a Threads Mono its hidden main row when it has none: author `You`, no root, status
/// `Done`, no session (the app attaches the main session with [`set_session`] once it exists).
/// Idempotent; a Single Mono gets nothing. Returns the row and whether it was created.
pub fn ensure_main(
    conn: &Connection,
    mono: &Mono,
    now_ms: u64,
) -> Result<Option<(MonoThread, bool)>, String> {
    if mono.chat_type != ChatType::Threads {
        return Ok(None);
    }
    if let Some(existing) = main_of(conn, &mono.id)? {
        return Ok(Some((existing, false)));
    }
    let row = MonoThread::new(
        &mono.id,
        ThreadSource::Main,
        "You",
        "",
        ThreadStatus::Done,
        now_ms,
    );
    insert_row(conn, &row)?;
    Ok(Some((row, true)))
}

/// Logs a claimed session once per (Mono, session) per process, not on every roster save.
fn log_claimed_once(mono_id: &str, session: i64, without_session: bool) {
    static SEEN: Mutex<Option<HashSet<(String, i64)>>> = Mutex::new(None);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen
        .get_or_insert_with(HashSet::new)
        .insert((mono_id.to_owned(), session))
    {
        return;
    }
    let tail = if without_session {
        "; creating its single row without a session"
    } else {
        ""
    };
    eprintln!("mono threads: session {session} of Mono {mono_id} belongs to another row{tail}");
}

/// Gives a Single Mono its permanent thread when it has none (5.3 step 3): `session_id` and
/// `seen_rows` come from the Mono, status `done`. Idempotent, and a Threads Mono gets nothing.
/// When the Mono's session is already claimed by another row, the new row gets no session and
/// the case is logged. When the row exists with a different session, it is pointed at the Mono's
/// session (`seen_rows` follows the Mono, `unread` is cleared and `status` becomes `done`: a new
/// conversation, as after a reset). Returns true when a row was created.
pub fn ensure_single(conn: &Connection, mono: &Mono, now_ms: u64) -> Result<bool, String> {
    if mono.chat_type != ChatType::Single {
        return Ok(false);
    }
    if let Some(existing) = single_of(conn, &mono.id)? {
        if existing.session_id != mono.session_id {
            if let Some(session) = mono.session_id {
                if by_session(conn, session)?.is_some_and(|owner| owner.id != existing.id) {
                    log_claimed_once(&mono.id, session, false);
                    return Ok(false);
                }
            }
            sql(conn.execute(
                "UPDATE mono_threads SET session_id=?2, seen_rows=?3, unread=0, status='done' WHERE id=?1",
                params![existing.id, mono.session_id, int(mono.seen_rows as u64)],
            ))?;
        }
        return Ok(false);
    }
    let mut row = MonoThread::new(
        &mono.id,
        ThreadSource::Single,
        "You",
        "",
        ThreadStatus::Done,
        now_ms,
    );
    row.seen_rows = mono.seen_rows as u64;
    row.session_id = match mono.session_id {
        Some(session) if by_session(conn, session)?.is_some() => {
            log_claimed_once(&mono.id, session, true);
            None
        }
        other => other,
    };
    insert_row(conn, &row).map(|_| true)
}

/// Opens the database the store keeps its app tables in, creating nothing when it has none
/// (an in-memory store).
pub fn open(store: &crate::store::Store) -> Option<Connection> {
    open_at(store).map(|(conn, _)| conn)
}

pub fn open_at(store: &crate::store::Store) -> Option<(Connection, PathBuf)> {
    let dir = store.data_dir()?;
    let database = crate::accounts::database_for(dir)?;
    let conn =
        Connection::open_with_flags(&database, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).ok()?;
    conn.busy_timeout(std::time::Duration::from_secs(5)).ok()?;
    Some((conn, database))
}

/// Databases whose schema this process already ensured (by path), so a roster save does not run
/// the DDL batch again.
static SCHEMA_READY: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

pub fn ensure_schema_once(conn: &Connection, database: PathBuf) -> Result<(), String> {
    let mut ready = SCHEMA_READY.lock().unwrap_or_else(|e| e.into_inner());
    let ready = ready.get_or_insert_with(HashSet::new);
    if ready.contains(&database) {
        return Ok(());
    }
    ensure_schema(conn)?;
    ready.insert(database);
    Ok(())
}

/// Keeps every Single Mono's permanent row in step with `Mono.session_id` (5.1): called in the
/// same write step as the roster save, so a session `ensure_chat` or a reset creates is on both.
pub fn sync_singles(
    store: &crate::store::Store,
    monos: &[Mono],
    now_ms: u64,
) -> Result<(), String> {
    let Some((conn, database)) = open_at(store) else {
        return Ok(());
    };
    ensure_schema_once(&conn, database)?;
    for mono in monos {
        ensure_single(&conn, mono, now_ms)?;
    }
    Ok(())
}

/// Whether the provider already took `message`: its thread's session marked it delivered, and
/// the outbox has not been pruned yet.
fn delivered_in_store(
    store: &crate::store::Store,
    conn: &Connection,
    message: &super::Message,
) -> bool {
    let Some(session) = message
        .thread
        .as_deref()
        .and_then(|thread| get(conn, thread).ok().flatten())
        .and_then(|row| row.session_id)
    else {
        return false;
    };
    store
        .setting(&format!("mono-delivered:{session}:{}", message.id))
        .ok()
        .flatten()
        .is_some()
}

/// The ids of the Monos that are Threads Monos according to the thread index: a Single Mono only
/// ever has its one `single` row (every other source is written for a Threads Mono, see
/// `target::resolve`), so any other row marks its Mono as Threads. Empty when the store has no
/// database or the query fails (logged).
pub fn threads_mono_ids(store: &crate::store::Store) -> HashSet<String> {
    let Some((conn, database)) = open_at(store) else {
        return HashSet::new();
    };
    let read = ensure_schema_once(&conn, database).and_then(|()| {
        let mut stmt =
            sql(conn.prepare("SELECT DISTINCT mono_id FROM mono_threads WHERE source<>'single'"))?;
        let rows = sql(stmt.query_map([], |row| row.get::<_, String>(0)))?;
        sql(rows.collect::<rusqlite::Result<HashSet<_>>>())
    });
    read.unwrap_or_else(|e| {
        eprintln!("mono threads: cannot read the Threads Monos: {e}");
        HashSet::new()
    })
}

/// The startup path (called by `Roster::load`): `running` rows become `done` and each Single Mono
/// gets its permanent thread. Failures are logged and never block a start.
pub(crate) fn startup(store: &crate::store::Store, monos: &[Mono], now_ms: u64) {
    let Some((conn, database)) = open_at(store) else {
        return;
    };
    if let Err(e) = ensure_schema_once(&conn, database) {
        eprintln!("mono threads: cannot create the schema: {e}");
        return;
    }
    if let Err(e) = reset_running(&conn) {
        eprintln!("mono threads: cannot settle running rows: {e}");
    }
    // A message the provider already took (`mono-delivered`) is only waiting to be pruned from
    // the outbox: it is not sent again, so its row was cut short and must be settled.
    let waiting = monos
        .iter()
        .flat_map(|mono| {
            mono.outbox
                .iter()
                .filter(|message| !delivered_in_store(store, &conn, message))
                .map(|message| message.id.clone())
        })
        .collect();
    if let Err(e) = settle_chat_rows(&conn, &waiting, now_ms) {
        eprintln!("mono threads: cannot settle chat rows: {e}");
    }
    for mono in monos {
        if let Err(e) = ensure_single(&conn, mono, now_ms) {
            eprintln!(
                "mono threads: cannot ensure the single row of {}: {e}",
                mono.id
            );
        }
    }
}

#[cfg(test)]
mod tests;
