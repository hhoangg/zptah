//! A Mono's audit trail on disk (see `mono::action_log`). One additive table, created on first
//! write, that only ever grows: triggers refuse every UPDATE and DELETE, so a row once written is
//! never changed or removed by the app.
use super::Store;
use crate::mono::action_log::{Entry, Filter};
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
         CREATE TRIGGER IF NOT EXISTS mono_actions_log_no_delete BEFORE DELETE ON mono_actions_log
           BEGIN SELECT RAISE(ABORT, 'mono_actions_log is append-only'); END;",
    )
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
        Ok(self.conn.last_insert_rowid())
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
    use crate::mono::autonomy::{Intent, Level};
    use serde_json::json;

    #[test]
    fn the_log_is_append_only() {
        let store = Store::open(std::path::Path::new(":memory:")).unwrap();
        let entry = Entry::new(
            1,
            "m1",
            3,
            "habits.add",
            &json!({}),
            Level::Act,
            &Intent::default(),
            None,
        )
        .with(1, Outcome::Done);
        store.mono_action_append(&entry).unwrap();
        for statement in [
            "UPDATE mono_actions_log SET outcome = 'declined'",
            "DELETE FROM mono_actions_log",
            "DELETE FROM mono_actions_log WHERE mono_id = 'm1'",
        ] {
            let error = store.conn.execute(statement, []).unwrap_err().to_string();
            assert!(error.contains("append-only"), "{statement}: {error}");
        }
        let filter = Filter {
            limit: 5,
            ..Filter::default()
        };
        let rows = store.mono_actions("m1", &filter).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].outcome, Outcome::Done);
    }
}
