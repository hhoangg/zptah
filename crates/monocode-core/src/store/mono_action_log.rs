//! A Mono's audit trail on disk (see `mono::action_log`). One additive table, created on first
//! write. A trigger refuses every UPDATE, so a row once written is never changed. The store only
//! deletes in two ways: retention (rows older than [`MAX_AGE_MS`] and rows beyond [`MAX_ROWS`] per
//! Mono, applied on every append) and [`Store::mono_actions_forget`] when the Mono is deleted, so
//! the text it holds (pattern-masked only) neither grows forever nor outlives its Mono.
use super::Store;
use crate::mono::action_log::{Entry, Filter, MAX_AGE_MS, MAX_ROWS};
use rusqlite::{params, Connection};

fn sql(error: rusqlite::Error) -> String {
    error.to_string()
}

fn ensure_table(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS mono_actions_log (
           seq INTEGER PRIMARY KEY AUTOINCREMENT,
           mono_id TEXT NOT NULL,
           at INTEGER NOT NULL,
           class TEXT NOT NULL,
           outcome TEXT NOT NULL,
           json TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS mono_actions_log_mono_idx ON mono_actions_log (mono_id, seq);
         CREATE TRIGGER IF NOT EXISTS mono_actions_log_no_update BEFORE UPDATE ON mono_actions_log
           BEGIN SELECT RAISE(ABORT, 'mono_actions_log is append-only'); END;
         DROP TRIGGER IF EXISTS mono_actions_log_no_delete;",
    )
}

/// Appends one row to the action log of the database at `database` (the app's store, opened by
/// the browser gate on its own thread): the same insert and retention as
/// [`Store::mono_action_append`].
pub fn append_mono_action_at(database: &std::path::Path, entry: &Entry) -> Result<i64, String> {
    let conn = Connection::open(database).map_err(sql)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(sql)?;
    ensure_table(&conn).map_err(sql)?;
    let json = serde_json::to_string(entry).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO mono_actions_log (mono_id, at, class, outcome, json) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![entry.mono_id, entry.at as i64, entry.class, entry.outcome.id(), json],
    )
    .map_err(sql)?;
    let seq = conn.last_insert_rowid();
    let cutoff = entry.at.saturating_sub(MAX_AGE_MS) as i64;
    conn.execute(
        "DELETE FROM mono_actions_log WHERE mono_id = ?1 AND (at < ?2 OR seq <= COALESCE(
           (SELECT seq FROM mono_actions_log WHERE mono_id = ?1 ORDER BY seq DESC LIMIT 1 OFFSET ?3), 0))",
        params![entry.mono_id, cutoff, MAX_ROWS],
    )
    .map_err(sql)?;
    Ok(seq)
}

impl Store {
    /// Appends one row and returns its sequence number.
    pub fn mono_action_append(&self, entry: &Entry) -> Result<i64, String> {
        self.today_writable()?;
        ensure_table(&self.conn).map_err(sql)?;
        let json = serde_json::to_string(entry).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO mono_actions_log (mono_id, at, class, outcome, json) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![entry.mono_id, entry.at as i64, entry.class, entry.outcome.id(), json],
            )
            .map_err(sql)?;
        let seq = self.conn.last_insert_rowid();
        self.mono_actions_prune(&entry.mono_id, entry.at, MAX_AGE_MS, MAX_ROWS)?;
        Ok(seq)
    }

    /// Deletes the Mono's rows older than `max_age_ms` before `now_ms`, then everything beyond
    /// its newest `max_rows`. Returns how many went.
    pub fn mono_actions_prune(
        &self,
        mono_id: &str,
        now_ms: u64,
        max_age_ms: u64,
        max_rows: i64,
    ) -> Result<usize, String> {
        self.today_writable()?;
        ensure_table(&self.conn).map_err(sql)?;
        let cutoff = now_ms.saturating_sub(max_age_ms) as i64;
        self.conn
            .execute(
                "DELETE FROM mono_actions_log WHERE mono_id = ?1 AND (at < ?2 OR seq <= COALESCE(
                   (SELECT seq FROM mono_actions_log WHERE mono_id = ?1 ORDER BY seq DESC LIMIT 1 OFFSET ?3), 0))",
                params![mono_id, cutoff, max_rows],
            )
            .map_err(sql)
    }

    /// Deletes every row of a Mono that was deleted: nothing of it stays behind, unreadable.
    pub fn mono_actions_forget(&self, mono_id: &str) -> Result<usize, String> {
        self.today_writable()?;
        ensure_table(&self.conn).map_err(sql)?;
        self.conn
            .execute("DELETE FROM mono_actions_log WHERE mono_id = ?1", [mono_id])
            .map_err(sql)
    }

    /// The Mono's rows that match `filter`, newest first.
    pub fn mono_actions(&self, mono_id: &str, filter: &Filter) -> Result<Vec<Entry>, String> {
        if self.today_writable().is_ok() {
            ensure_table(&self.conn).map_err(sql)?;
        } else if !super::shared::has_table(&self.conn, "mono_actions_log")? {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare(
                "SELECT seq, json FROM mono_actions_log
                 WHERE mono_id = ?1 AND (?2 IS NULL OR class = ?2) AND (?3 IS NULL OR outcome = ?3)
                   AND (?4 IS NULL OR seq < ?4)
                 ORDER BY seq DESC LIMIT ?5",
            )
            .map_err(sql)?;
        let rows = stmt
            .query_map(
                params![
                    mono_id,
                    filter.class,
                    filter.outcome.map(|o| o.id()),
                    filter.before,
                    filter.limit as i64
                ],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .map_err(sql)?;
        let mut entries = Vec::new();
        for row in rows {
            let (seq, json) = row.map_err(sql)?;
            let mut entry: Entry = serde_json::from_str(&json).map_err(|e| e.to_string())?;
            entry.seq = seq;
            entries.push(entry);
        }
        Ok(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mono::action_log::Outcome;
    use crate::mono::autonomy::Intent;
    use serde_json::json;

    fn entry(mono: &str, at: u64) -> Entry {
        Entry::new(
            at,
            mono,
            3,
            "habits.add",
            &json!({}),
            &Intent::default(),
            None,
        )
        .with(at, Outcome::Done)
    }

    #[test]
    fn a_row_is_never_changed() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.mono_action_append(&entry("m1", 1)).unwrap();
        let error = store
            .conn
            .execute("UPDATE mono_actions_log SET outcome = 'declined'", [])
            .unwrap_err()
            .to_string();
        assert!(error.contains("append-only"), "{error}");
        let filter = Filter {
            limit: 5,
            ..Filter::default()
        };
        let rows = store.mono_actions("m1", &filter).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].outcome, Outcome::Done);
    }

    #[test]
    fn retention_drops_old_and_excess_rows_of_that_mono_only() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let day = 24 * 60 * 60 * 1000;
        let now = MAX_AGE_MS + 10 * day;
        store
            .mono_action_append(&entry("m1", now - MAX_AGE_MS - day))
            .unwrap();
        store
            .mono_action_append(&entry("m2", now - MAX_AGE_MS - day))
            .unwrap();
        // The next append of m1 ages out m1's old row; m2's stays until m2 writes.
        store.mono_action_append(&entry("m1", now)).unwrap();
        let all = Filter {
            limit: 50,
            ..Filter::default()
        };
        assert_eq!(store.mono_actions("m1", &all).unwrap().len(), 1);
        assert_eq!(store.mono_actions("m2", &all).unwrap().len(), 1);
        // A row cap keeps the newest rows.
        for n in 0..5 {
            store.mono_action_append(&entry("m3", now + n)).unwrap();
        }
        assert_eq!(
            store
                .mono_actions_prune("m3", now + 5, MAX_AGE_MS, 3)
                .unwrap(),
            2
        );
        let kept = store.mono_actions("m3", &all).unwrap();
        assert_eq!(
            kept.iter().map(|e| e.at).collect::<Vec<_>>(),
            [now + 4, now + 3, now + 2]
        );
    }

    #[test]
    fn deleting_a_mono_removes_its_rows_and_only_its_rows() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.mono_action_append(&entry("m1", 1)).unwrap();
        store.mono_action_append(&entry("m2", 2)).unwrap();
        assert_eq!(store.mono_actions_forget("m1").unwrap(), 1);
        let all = Filter {
            limit: 50,
            ..Filter::default()
        };
        assert!(store.mono_actions("m1", &all).unwrap().is_empty());
        assert_eq!(store.mono_actions("m2", &all).unwrap().len(), 1);
    }

    #[test]
    fn a_database_made_with_the_old_delete_trigger_can_still_be_pruned() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.mono_action_append(&entry("m1", 1)).unwrap();
        store
            .conn
            .execute_batch(
                "CREATE TRIGGER mono_actions_log_no_delete BEFORE DELETE ON mono_actions_log
                 BEGIN SELECT RAISE(ABORT, 'mono_actions_log is append-only'); END;",
            )
            .unwrap();
        assert_eq!(store.mono_actions_forget("m1").unwrap(), 1);
    }
}
