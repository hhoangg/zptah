//! A disposable transcript search cache beside the desktop database. Search
//! must not decode every saved transcript per keystroke, and the desktop schema
//! must never be altered, so searchable message text lives in a separate file
//! that is rebuilt whenever its version is unknown.
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

/// Bump when the schema or the indexed text derivation changes.
const VERSION: u64 = 3;

/// Stored in `user_version`. It folds in the crate version so that a change to
/// the transcript projection or `searchable_text` in a new release rebuilds
/// the cache instead of serving rows derived by the old code.
fn stamp() -> i64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in VERSION
        .to_le_bytes()
        .iter()
        .chain(env!("CARGO_PKG_VERSION").as_bytes())
    {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
    }
    // Positive and never 0, which marks a database without a schema.
    ((hash >> 33) as i64).max(1)
}

/// One searchable message of a session: its first row index, role and text.
pub struct Message {
    pub row_ix: usize,
    pub role: String,
    pub text: String,
}

/// What the cache knows about one session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doc {
    pub fingerprint: String,
    /// Some message exceeded the per-message cap when it was indexed.
    pub capped: bool,
    /// The Mono and thread a thread session belongs to (14.4); `None` for any other session. A
    /// replace without them keeps the ones already stored.
    pub mono_id: Option<String>,
    pub thread_id: Option<String>,
}

pub struct Index {
    pub(crate) conn: Connection,
}

fn sql<T>(result: rusqlite::Result<T>) -> Result<T, String> {
    result.map_err(|e| e.to_string())
}

/// The cache file for a database, or None for in-memory databases.
pub fn path_for(database: &Path) -> Option<PathBuf> {
    if database == Path::new(":memory:") {
        return None;
    }
    let name = database.file_name()?.to_string_lossy();
    Some(database.with_file_name(format!("{name}.search.sqlite3")))
}

/// A quoted FTS5 phrase; embedded quotes are doubled.
pub(crate) fn phrase(folded: &str) -> String {
    format!("\"{}\"", folded.replace('"', "\"\""))
}

/// The text the FTS column holds and queries are matched against: Rust's own
/// lowercasing, the same fold the literal check applies.
pub(crate) fn fold(text: &str) -> String {
    text.to_lowercase()
}

/// Trigram matching needs at least three characters of the folded query.
pub fn can_prefilter(query: &str) -> bool {
    fold(query).chars().count() >= 3
}

fn is_corrupt(error: &str) -> bool {
    let error = error.to_lowercase();
    ["not a database", "malformed", "corrupt"]
        .iter()
        .any(|needle| error.contains(needle))
}

impl Index {
    /// Open the cache, recreating it once if the file is damaged. A search
    /// cancelled through `cancel` also interrupts this connection's statements.
    pub fn open(database: &Path, cancel: Arc<AtomicBool>) -> Result<Self, String> {
        let path = path_for(database).ok_or("No search index for in-memory databases")?;
        match Self::open_at(&path, cancel.clone()) {
            Err(error) if is_corrupt(&error) => {
                eprintln!("monoptah: search index is damaged ({error}); rebuilding it");
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                for suffix in ["", "-wal", "-shm"] {
                    let _ = std::fs::remove_file(path.with_file_name(format!("{name}{suffix}")));
                }
                Self::open_at(&path, cancel)
            }
            result => result,
        }
    }

    fn open_at(path: &Path, cancel: Arc<AtomicBool>) -> Result<Self, String> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(path) {
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error.to_string()),
        }
        let conn = sql(Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE,
        ))?;
        sql(conn.busy_timeout(std::time::Duration::from_secs(5)))?;
        sql(conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;"))?;
        // The connection is dropped with the search that opened it, so the
        // handler never outlives its flag.
        sql(conn.progress_handler(2000, Some(move || cancel.load(Ordering::Acquire))))?;
        let index = Self { conn };
        index.ensure_schema()?;
        Ok(index)
    }

    fn ensure_schema(&self) -> Result<(), String> {
        let version = || -> Result<i64, String> {
            sql(self
                .conn
                .query_row("PRAGMA user_version", [], |row| row.get(0)))
        };
        if version()? == stamp() {
            return Ok(());
        }
        sql(self.conn.execute_batch("BEGIN IMMEDIATE"))?;
        let result = (|| {
            // Another window may have rebuilt the cache while this one waited.
            if version()? == stamp() {
                return Ok(());
            }
            sql(self.conn.execute_batch(&format!(
                "DROP TABLE IF EXISTS rows_fts;
                 DROP TABLE IF EXISTS rows;
                 DROP TABLE IF EXISTS docs;
                 CREATE TABLE docs(
                     session_id TEXT PRIMARY KEY,
                     fingerprint TEXT NOT NULL,
                     capped INTEGER NOT NULL,
                     mono_id TEXT,
                     thread_id TEXT
                 );
                 CREATE INDEX docs_mono_idx ON docs(mono_id) WHERE mono_id IS NOT NULL;
                 CREATE TABLE rows(
                     id INTEGER PRIMARY KEY,
                     session_id TEXT NOT NULL,
                     row_ix INTEGER NOT NULL,
                     role TEXT NOT NULL,
                     text TEXT NOT NULL,
                     folded TEXT NOT NULL
                 );
                 CREATE INDEX rows_session_idx ON rows(session_id, row_ix);
                 CREATE VIRTUAL TABLE rows_fts USING fts5(
                     folded, content='rows', content_rowid='id',
                     tokenize='trigram case_sensitive 1'
                 );
                 CREATE TRIGGER rows_ai AFTER INSERT ON rows BEGIN
                     INSERT INTO rows_fts(rowid, folded) VALUES (new.id, new.folded);
                 END;
                 CREATE TRIGGER rows_ad AFTER DELETE ON rows BEGIN
                     INSERT INTO rows_fts(rows_fts, rowid, folded)
                         VALUES ('delete', old.id, old.folded);
                 END;
                 PRAGMA user_version={};",
                stamp()
            )))
        })();
        match result {
            Ok(()) => sql(self.conn.execute_batch("COMMIT")),
            Err(error) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    }

    /// The stored doc of one session.
    pub fn doc(&self, session_id: &str) -> Result<Option<Doc>, String> {
        sql(self
            .conn
            .query_row(
                "SELECT fingerprint, capped, mono_id, thread_id FROM docs WHERE session_id=?1",
                [session_id],
                |row| {
                    Ok(Doc {
                        fingerprint: row.get(0)?,
                        capped: row.get(1)?,
                        mono_id: row.get(2)?,
                        thread_id: row.get(3)?,
                    })
                },
            )
            .optional())
    }

    /// The indexed sessions and their fingerprints.
    pub fn docs(&self) -> Result<HashMap<String, Doc>, String> {
        let mut query = sql(self
            .conn
            .prepare("SELECT session_id, fingerprint, capped, mono_id, thread_id FROM docs"))?;
        let rows = sql(query.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                Doc {
                    fingerprint: row.get(1)?,
                    capped: row.get(2)?,
                    mono_id: row.get(3)?,
                    thread_id: row.get(4)?,
                },
            ))
        }))?;
        sql(rows.collect())
    }

    /// Replace one session's messages in a single transaction.
    pub fn replace(&self, session_id: &str, doc: &Doc, messages: &[Message]) -> Result<(), String> {
        sql(self.conn.execute_batch("BEGIN IMMEDIATE"))?;
        let result = (|| {
            sql(self
                .conn
                .execute("DELETE FROM rows WHERE session_id=?1", [session_id]))?;
            let mut insert = sql(self.conn.prepare(
                "INSERT INTO rows(session_id,row_ix,role,text,folded) VALUES(?1,?2,?3,?4,?5)",
            ))?;
            for message in messages {
                sql(insert.execute(params![
                    session_id,
                    message.row_ix as i64,
                    message.role,
                    message.text,
                    fold(&message.text)
                ]))?;
            }
            sql(self.conn.execute(
                "INSERT INTO docs(session_id,fingerprint,capped,mono_id,thread_id) VALUES(?1,?2,?3,?4,?5)
                 ON CONFLICT(session_id) DO UPDATE SET fingerprint=?2, capped=?3,
                     mono_id=COALESCE(?4, mono_id), thread_id=COALESCE(?5, thread_id)",
                params![
                    session_id,
                    doc.fingerprint,
                    doc.capped,
                    doc.mono_id,
                    doc.thread_id
                ],
            ))?;
            Ok(())
        })();
        match result {
            Ok(()) => sql(self.conn.execute_batch("COMMIT")),
            Err(error) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    }

    /// Drop every session not in `keep`, except the replies of a Mono thread: they are indexed
    /// by the thread pass, not by the global search, which would otherwise delete them. Those
    /// are removed with their thread (`remove`) and, for any that was missed, by the thread pass
    /// (`thread_docs`).
    pub fn retain(&self, keep: &HashSet<String>) -> Result<(), String> {
        let stale: Vec<String> = self
            .docs()?
            .into_iter()
            .filter(|(id, doc)| !keep.contains(id) && doc.thread_id.is_none())
            .map(|(id, _)| id)
            .collect();
        self.remove(&stale)
    }

    /// Drop these sessions: their messages and their docs, each in its own transaction.
    pub fn remove(&self, sessions: &[String]) -> Result<(), String> {
        for stale in sessions {
            sql(self.conn.execute_batch("BEGIN IMMEDIATE"))?;
            let result = (|| {
                sql(self
                    .conn
                    .execute("DELETE FROM rows WHERE session_id=?1", [stale]))?;
                sql(self
                    .conn
                    .execute("DELETE FROM docs WHERE session_id=?1", [stale]))?;
                Ok::<_, String>(())
            })();
            match result {
                Ok(()) => sql(self.conn.execute_batch("COMMIT"))?,
                Err(error) => {
                    let _ = self.conn.execute_batch("ROLLBACK");
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// The Monos that have indexed thread replies, with their `(session id)` docs.
    pub fn thread_doc_owners(&self) -> Result<Vec<(String, String)>, String> {
        let mut query = sql(self.conn.prepare(
            "SELECT mono_id, session_id FROM docs WHERE mono_id IS NOT NULL AND thread_id IS NOT NULL",
        ))?;
        let rows = sql(query.query_map([], |row| Ok((row.get(0)?, row.get(1)?))))?;
        sql(rows.collect())
    }

    /// The indexed replies of the threads of one Mono, as `(session id, thread id)`.
    pub fn thread_docs(&self, mono_id: &str) -> Result<Vec<(String, String)>, String> {
        let mut query = sql(self.conn.prepare(
            "SELECT session_id, thread_id FROM docs WHERE mono_id=?1 AND thread_id IS NOT NULL",
        ))?;
        let rows = sql(query.query_map([mono_id], |row| Ok((row.get(0)?, row.get(1)?))))?;
        sql(rows.collect())
    }

    /// Ids of the messages whose folded text contains the folded query, as
    /// `(row, id)` per session in row order. Text is fetched later with
    /// `text`, so a common query does not copy the corpus. Only valid when
    /// `can_prefilter(query)`; callers must still verify with the literal check.
    pub fn candidates(&self, query: &str) -> Result<HashMap<String, Vec<(usize, i64)>>, String> {
        let mut out: HashMap<String, Vec<(usize, i64)>> = HashMap::new();
        let mut statement = sql(self.conn.prepare(
            "SELECT session_id,row_ix,id FROM rows
             WHERE id IN (SELECT rowid FROM rows_fts WHERE rows_fts MATCH ?1)",
        ))?;
        let mut rows = sql(statement.query([phrase(&fold(query))]))?;
        while let Some(row) = sql(rows.next())? {
            out.entry(sql(row.get(0))?)
                .or_default()
                .push((sql(row.get::<_, i64>(1))? as usize, sql(row.get(2))?));
        }
        for list in out.values_mut() {
            list.sort_unstable();
        }
        Ok(out)
    }

    /// Limits [`Index::ranked`] and [`Index::count`] to these sessions (persisted ids), on this
    /// connection only.
    pub fn set_scope(&self, sessions: &[String]) -> Result<(), String> {
        sql(self.conn.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS recall_scope(session_id TEXT PRIMARY KEY);
             DELETE FROM temp.recall_scope;",
        ))?;
        let mut insert = sql(self
            .conn
            .prepare("INSERT OR IGNORE INTO temp.recall_scope(session_id) VALUES(?1)"))?;
        for id in sessions {
            sql(insert.execute([id]))?;
        }
        Ok(())
    }

    /// The rows of the scoped sessions that match an FTS5 `expression`, best bm25 rank first:
    /// `(session_id, row_ix, role, text)`. Call [`Index::set_scope`] first.
    pub fn ranked(
        &self,
        expression: &str,
        limit: usize,
    ) -> Result<Vec<(String, usize, String, String)>, String> {
        let mut statement = sql(self.conn.prepare(
            "SELECT r.session_id, r.row_ix, r.role, r.text
             FROM rows_fts JOIN rows r ON r.id = rows_fts.rowid
             WHERE rows_fts MATCH ?1
               AND r.session_id IN (SELECT session_id FROM temp.recall_scope)
             ORDER BY bm25(rows_fts), r.id DESC
             LIMIT ?2",
        ))?;
        let rows = sql(
            statement.query_map(params![expression, limit as i64], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)? as usize,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            }),
        )?;
        sql(rows.collect())
    }

    /// How many rows of the scoped sessions match an FTS5 `expression`.
    pub fn count(&self, expression: &str) -> Result<usize, String> {
        sql(self.conn.query_row(
            "SELECT count(*) FROM rows_fts JOIN rows r ON r.id = rows_fts.rowid
             WHERE rows_fts MATCH ?1
               AND r.session_id IN (SELECT session_id FROM temp.recall_scope)",
            [expression],
            |row| row.get::<_, i64>(0),
        ))
        .map(|n| n.max(0) as usize)
    }

    pub fn text(&self, id: i64) -> Result<String, String> {
        sql(self
            .conn
            .query_row("SELECT text FROM rows WHERE id=?1", [id], |row| row.get(0)))
    }

    /// Every indexed message of one session, in row order.
    pub fn session_messages(&self, session_id: &str) -> Result<Vec<(usize, String)>, String> {
        let mut statement = sql(self
            .conn
            .prepare("SELECT row_ix,text FROM rows WHERE session_id=?1 ORDER BY row_ix"))?;
        let rows = sql(statement.query_map([session_id], |row| {
            Ok((row.get::<_, i64>(0)? as usize, row.get(1)?))
        }))?;
        sql(rows.collect())
    }
}
