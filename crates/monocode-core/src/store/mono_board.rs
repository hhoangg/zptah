//! A Mono's task board on disk (see `mono::board`). Three additive tables, created on first use:
//! `mono_tasks` holds each item's identity and is written once; `mono_task_events` is
//! append-only; `mono_task_state` is a cache of the folded events, written in the same
//! transaction as the event and rebuildable from the events at any time.
use super::Store;
use crate::mono::board::{self, Change, Event, Item};
use rusqlite::{params, Connection, OptionalExtension};

fn sql(error: rusqlite::Error) -> String {
    error.to_string()
}

fn ensure_tables(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS mono_tasks (
           id TEXT PRIMARY KEY,
           mono_id TEXT NOT NULL,
           created_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS mono_tasks_mono_idx ON mono_tasks (mono_id);
         CREATE TABLE IF NOT EXISTS mono_task_events (
           seq INTEGER PRIMARY KEY AUTOINCREMENT,
           task_id TEXT NOT NULL,
           mono_id TEXT NOT NULL,
           at INTEGER NOT NULL,
           json TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS mono_task_events_task_idx ON mono_task_events (task_id, seq);
         CREATE TABLE IF NOT EXISTS mono_task_state (
           task_id TEXT PRIMARY KEY,
           mono_id TEXT NOT NULL,
           open INTEGER NOT NULL,
           updated_at INTEGER NOT NULL,
           json TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS mono_task_state_mono_idx ON mono_task_state (mono_id, open);",
    )
}

impl Store {
    /// `true` when the board's tables exist, creating them where the store can write. A
    /// read-only shared store never creates them, so it reads an empty board.
    fn mono_board_ready(&self) -> Result<bool, String> {
        if self.today_writable().is_ok() {
            ensure_tables(&self.conn).map_err(sql)?;
            return Ok(true);
        }
        super::shared::has_table(&self.conn, "mono_task_state")
    }

    /// The Mono's items from the cache, deleted ones left out; closed ones only with `closed`.
    /// Unsorted: see [`board::sort`].
    pub fn mono_board_items(&self, mono_id: &str, closed: bool) -> Result<Vec<Item>, String> {
        if !self.mono_board_ready()? {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare("SELECT json FROM mono_task_state WHERE mono_id = ?1 AND (open = 1 OR ?2)")
            .map_err(sql)?;
        let rows = stmt
            .query_map(params![mono_id, closed], |row| row.get::<_, String>(0))
            .map_err(sql)?;
        let mut items = Vec::new();
        for row in rows {
            let item: Item = serde_json::from_str(&row.map_err(sql)?).map_err(|e| e.to_string())?;
            if !item.deleted {
                items.push(item);
            }
        }
        Ok(items)
    }

    /// What the user's board shows: every open item and at most `closed_limit` of the newest
    /// closed ones (by last change), read in SQL so a long history is not loaded. Also the
    /// number of closed items the Mono has, deleted ones left out. Unsorted.
    pub fn mono_board_view(
        &self,
        mono_id: &str,
        closed_limit: usize,
    ) -> Result<(Vec<Item>, usize), String> {
        if !self.mono_board_ready()? {
            return Ok((Vec::new(), 0));
        }
        const NOT_DELETED: &str = "COALESCE(json_extract(json, '$.deleted'), 0) = 0";
        let mut items = self.mono_board_items(mono_id, false)?;
        let closed: i64 = self
            .conn
            .query_row(
                &format!("SELECT COUNT(*) FROM mono_task_state WHERE mono_id = ?1 AND open = 0 AND {NOT_DELETED}"),
                [mono_id],
                |row| row.get(0),
            )
            .map_err(sql)?;
        let mut stmt = self
            .conn
            .prepare(&format!(
                "SELECT json FROM mono_task_state WHERE mono_id = ?1 AND open = 0 AND {NOT_DELETED} ORDER BY updated_at DESC, task_id LIMIT ?2"
            ))
            .map_err(sql)?;
        let rows = stmt
            .query_map(params![mono_id, closed_limit as i64], |row| {
                row.get::<_, String>(0)
            })
            .map_err(sql)?;
        for row in rows {
            items.push(serde_json::from_str(&row.map_err(sql)?).map_err(|e| e.to_string())?);
        }
        Ok((items, usize::try_from(closed).unwrap_or(0)))
    }

    /// One item from the cache, deleted or not.
    pub fn mono_board_item(&self, id: &str) -> Result<Option<Item>, String> {
        if !self.mono_board_ready()? {
            return Ok(None);
        }
        self.conn
            .query_row(
                "SELECT json FROM mono_task_state WHERE task_id = ?1",
                [id],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(sql)?
            .map(|json| serde_json::from_str(&json).map_err(|e| e.to_string()))
            .transpose()
    }

    /// Appends one event and updates the cache in the same transaction. A `Created` event
    /// also writes the item's identity row; any other needs an item of the same Mono.
    pub fn mono_board_append(&self, event: &Event) -> Result<Item, String> {
        self.today_writable()?;
        ensure_tables(&self.conn).map_err(sql)?;
        self.today_tx(|tx| {
            let current = state(tx, &event.task_id)?;
            match (&event.change, &current) {
                (Change::Created { .. }, Some(_)) => {
                    return Err("A board item with this id already exists".into())
                }
                (Change::Created { .. }, None) => {
                    tx.execute(
                        "INSERT INTO mono_tasks (id, mono_id, created_at) VALUES (?1, ?2, ?3)",
                        params![event.task_id, event.mono_id, event.at as i64],
                    )
                    .map_err(sql)?;
                }
                (_, Some(item)) if item.mono_id == event.mono_id => {}
                _ => return Err("Board item not found".into()),
            }
            let json = serde_json::to_string(event).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO mono_task_events (task_id, mono_id, at, json) VALUES (?1, ?2, ?3, ?4)",
                params![event.task_id, event.mono_id, event.at as i64, json],
            )
            .map_err(sql)?;
            let item = board::apply(current, event).ok_or("Board item not found")?;
            write_state(tx, &item)?;
            Ok(item)
        })
    }

    /// Every event of one item, in the order they were appended.
    pub fn mono_board_events(&self, id: &str) -> Result<Vec<Event>, String> {
        if !self.mono_board_ready()? {
            return Ok(Vec::new());
        }
        events(&self.conn, Some(id))
    }

    /// Throws the cache away and folds every event again. The cache must always equal this.
    pub fn mono_board_rebuild(&self) -> Result<usize, String> {
        self.today_writable()?;
        ensure_tables(&self.conn).map_err(sql)?;
        self.today_tx(|tx| {
            let all = events(tx, None)?;
            tx.execute("DELETE FROM mono_task_state", []).map_err(sql)?;
            let mut items: std::collections::BTreeMap<String, Option<Item>> = Default::default();
            for event in &all {
                let entry = items.entry(event.task_id.clone()).or_default();
                *entry = board::apply(entry.take(), event);
            }
            let mut written = 0;
            for item in items.into_values().flatten() {
                write_state(tx, &item)?;
                written += 1;
            }
            Ok(written)
        })
    }
}

fn state(conn: &Connection, id: &str) -> Result<Option<Item>, String> {
    conn.query_row(
        "SELECT json FROM mono_task_state WHERE task_id = ?1",
        [id],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .map_err(sql)?
    .map(|json| serde_json::from_str(&json).map_err(|e| e.to_string()))
    .transpose()
}

fn write_state(conn: &Connection, item: &Item) -> Result<(), String> {
    let json = serde_json::to_string(item).map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO mono_task_state (task_id, mono_id, open, updated_at, json)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(task_id) DO UPDATE SET
           mono_id = excluded.mono_id, open = excluded.open,
           updated_at = excluded.updated_at, json = excluded.json",
        params![
            item.id,
            item.mono_id,
            item.open(),
            item.updated_at as i64,
            json
        ],
    )
    .map_err(sql)?;
    Ok(())
}

fn events(conn: &Connection, id: Option<&str>) -> Result<Vec<Event>, String> {
    let mut stmt = conn
        .prepare("SELECT json FROM mono_task_events WHERE ?1 IS NULL OR task_id = ?1 ORDER BY seq")
        .map_err(sql)?;
    let rows = stmt
        .query_map([id], |row| row.get::<_, String>(0))
        .map_err(sql)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(serde_json::from_str(&row.map_err(sql)?).map_err(|e| e.to_string())?);
    }
    Ok(out)
}
