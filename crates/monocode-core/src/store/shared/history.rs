//! Incremental saves of a blob history (`sessions.blocks_json`).
//!
//! A flush used to read the whole blob, parse it, hash every block, merge,
//! encode the whole history and write it back, all under the Store lock. Here
//! the last blob this process wrote (or loaded) is kept as text with a
//! per-block index (offsets, digests, row counts), so a save parses, hashes and
//! encodes only the blocks from the first changed row on, in three steps:
//!
//! 1. `shared_plan_tail` (Store lock, short): validate the cache and take it out;
//! 2. `TailPlan::assemble` (no lock): parse the tail, merge, cap, hash, build the new text;
//! 3. `shared_commit_tail` (Store lock, short): confirm nothing changed meanwhile, then
//!    run only the `UPDATE`. The `UPDATE` itself writes the whole text, which a single
//!    JSON column forces: it is O(bytes) memory copy plus SQLite page writes, no parsing.
//!
//! The cache is only trusted while the database still holds exactly what it describes:
//! `PRAGMA data_version` (read inside the same read snapshot as the size check) tells that no
//! other connection committed; after another connection's commit the stored text is compared
//! byte for byte (memcmp speed, no parsing or hashing) and the history is rebuilt when it
//! differs. That keeps the "changed in another window" guard of `HistoryRevision` intact.
use super::{blocks, encode, json, parse, sql, HistoryRevision, Store, Value};
use std::collections::{HashMap, VecDeque};

#[cfg(test)]
thread_local! {
    /// How many blocks were hashed, and whole histories read and parsed, on this thread.
    pub(super) static BLOCKS_HASHED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static FULL_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Total bytes of blob text kept for saves: several streaming sessions, not every opened one.
const CACHE_BYTES: usize = 64 * 1024 * 1024;

pub(super) struct History {
    /// The blob as this process last wrote it, or as the database holds it
    /// when `synced`. Always a canonical `[block,block,...]` array.
    raw: String,
    starts: Vec<usize>,
    ends: Vec<usize>,
    digests: Vec<[u8; 32]>,
    rows: Vec<usize>,
    /// Bit 1: a user block. Bit 2: a user block that is a draft.
    flags: Vec<u8>,
    /// The draft blocks, by block index and id.
    drafts: Vec<(usize, String)>,
    /// `PRAGMA data_version` when `raw` was read or written.
    version: i64,
    /// `raw` is what the database holds. False after a legacy history was
    /// capped in memory or re-encoded: the next save writes this text.
    synced: bool,
}

/// Cached histories, least recently used first, bounded by their text size.
pub(super) struct HistoryCache {
    map: HashMap<i64, History>,
    order: VecDeque<i64>,
    bytes: usize,
    limit: usize,
}

impl Default for HistoryCache {
    fn default() -> Self {
        Self::with_limit(CACHE_BYTES)
    }
}

impl HistoryCache {
    pub(super) fn with_limit(limit: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            limit,
        }
    }
    pub(super) fn take(&mut self, id: i64) -> Option<History> {
        let history = self.map.remove(&id)?;
        self.order.retain(|kept| *kept != id);
        self.bytes = self.bytes.saturating_sub(history.raw.len());
        Some(history)
    }
    pub(super) fn put(&mut self, id: i64, history: History) {
        self.take(id);
        self.bytes += history.raw.len();
        self.map.insert(id, history);
        self.order.push_back(id);
        while self.bytes > self.limit && self.order.len() > 1 {
            if let Some(old) = self.order.pop_front() {
                if let Some(evicted) = self.map.remove(&old) {
                    self.bytes = self.bytes.saturating_sub(evicted.raw.len());
                }
            }
        }
    }
    pub(super) fn remove(&mut self, id: i64) {
        self.take(id);
    }
    #[cfg(test)]
    pub(super) fn ids(&self) -> Vec<i64> {
        self.order.iter().copied().collect()
    }
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.bytes
    }
}

fn flags(block: &Value) -> u8 {
    u8::from(block["role"] == "user")
        | (u8::from(block["role"] == "user" && block["draft"] == true) << 1)
}

impl History {
    fn empty(version: i64, capacity: usize, blocks: usize) -> Self {
        let mut raw = String::with_capacity(capacity);
        raw.push('[');
        Self {
            raw,
            starts: Vec::with_capacity(blocks),
            ends: Vec::with_capacity(blocks),
            digests: Vec::with_capacity(blocks),
            rows: Vec::with_capacity(blocks),
            flags: Vec::with_capacity(blocks),
            drafts: Vec::new(),
            version,
            synced: true,
        }
    }

    /// Append `block`, already encoded as `text`, to the end.
    fn push(&mut self, block: &Value, text: &str, rows: usize) {
        if !self.starts.is_empty() {
            self.raw.push(',');
        }
        self.starts.push(self.raw.len());
        self.raw.push_str(text);
        self.ends.push(self.raw.len());
        self.digests.push(HistoryRevision::digest(block));
        self.rows.push(rows);
        self.flags.push(flags(block));
        if block["draft"] == true {
            if let Some(id) = block["id"].as_str() {
                self.drafts.push((self.starts.len() - 1, id.to_owned()));
            }
        }
    }

    /// The history `original` (the stored text) holds, parsed once.
    fn build(original: &str, version: i64) -> Result<Self, String> {
        #[cfg(test)]
        FULL_BUILDS.with(|count| count.set(count.get() + 1));
        let split: Vec<&serde_json::value::RawValue> =
            serde_json::from_str(original).map_err(|e| e.to_string())?;
        let mut history = Self::empty(version, original.len(), split.len());
        for text in &split {
            let mut block: Value = parse(text.get())?;
            // A block that needed no cap keeps its stored text byte for byte.
            if blocks::cap_block(&mut block) {
                history.push(&block, &encode(&block)?, blocks::row_count(&block)?);
            } else {
                history.push(&block, text.get(), blocks::row_count(&block)?);
            }
        }
        history.raw.push(']');
        history.synced = history.raw == original;
        Ok(history)
    }

    /// The history of blocks a loader already parsed (capped) and projected.
    fn from_blocks(
        blocks: &[Value],
        rows: &[usize],
        capped: &[bool],
        version: i64,
        stored: &str,
    ) -> Result<Self, String> {
        let mut history = Self::empty(version, stored.len(), blocks.len());
        // A block capping did not change keeps its stored text, as `build` does.
        let split: Vec<&serde_json::value::RawValue> =
            serde_json::from_str(stored).unwrap_or_default();
        let same = split.len() == blocks.len();
        for (ix, (block, rows)) in blocks.iter().zip(rows).enumerate() {
            if same && !capped[ix] {
                history.push(block, split[ix].get(), *rows);
            } else {
                history.push(block, &encode(block)?, *rows);
            }
        }
        history.raw.push(']');
        history.synced = history.raw == stored;
        Ok(history)
    }

    fn revision(&self) -> HistoryRevision {
        HistoryRevision::from_digests(&self.digests)
    }

    /// The index of the first block to re-merge for a save that replaces rows
    /// from `start`: the block holding that row, and one before it so an
    /// attachment manifest still finds its prompt.
    fn first_block(&self, start: usize) -> usize {
        let mut before = 0;
        let mut at = self.rows.len();
        for (ix, count) in self.rows.iter().enumerate() {
            if before + count > start {
                at = ix;
                break;
            }
            before += count;
        }
        at.saturating_sub(1)
    }
}

/// A save in progress: the history taken out of the cache, and what it takes to land it.
pub(crate) struct TailPlan {
    id: i64,
    original: String,
    history: History,
    generation: u64,
    version: i64,
    start: usize,
    message: Option<String>,
    first: usize,
    before: usize,
    assembled: bool,
    /// What `assemble` replaced: the first `prefix_len` bytes of the text stay, and `old_rest`
    /// is the text that followed them. Together they say whether the stored text is still the
    /// one this save was planned against, without parsing it.
    prefix_len: usize,
    old_rest: String,
}

#[cfg(test)]
impl History {
    pub(super) fn from_blocks_for_test(blocks: &[Value]) -> Self {
        let rows: Vec<usize> = blocks
            .iter()
            .map(|b| blocks::row_count(b).unwrap())
            .collect();
        Self::from_blocks(blocks, &rows, &vec![true; blocks.len()], 0, "").unwrap()
    }
    pub(super) fn raw_len(&self) -> usize {
        self.raw.len()
    }
}

impl TailPlan {
    /// Parse, merge, cap, hash and encode the blocks from the first changed row on, with no
    /// store lock held. `false` means this save needs the whole history (the caller then
    /// takes the locked, whole-history path).
    pub(crate) fn assemble(&mut self, rows: &[crate::transcript::Row]) -> Result<bool, String> {
        let history = &mut self.history;
        let tail: Vec<Value> = if self.first < history.rows.len() {
            parse(&format!("[{}", &history.raw[history.starts[self.first]..]))?
        } else {
            Vec::new()
        };
        let mut merged = blocks::merge(&tail, self.start - self.before, rows)?;
        if let Some(message) = &self.message {
            let Some(prompt) = merged
                .iter_mut()
                .rev()
                .find(|b| b["role"] == "user" && b["draft"] != true)
            else {
                return Ok(false);
            };
            prompt["appRequestId"] = json!(message);
            merged.retain(|b| !(b["draft"] == true && b["id"].as_str() == Some(message)));
        }
        let first = self.first;
        // The unchanged prefix keeps its text and index.
        let cut = if first == 0 {
            1
        } else {
            history.ends[first - 1]
        };
        self.prefix_len = cut;
        self.old_rest = history.raw[cut..].to_owned();
        history.raw.truncate(cut);
        history.starts.truncate(first);
        history.ends.truncate(first);
        history.digests.truncate(first);
        history.rows.truncate(first);
        history.flags.truncate(first);
        history.drafts.retain(|(ix, _)| *ix < first);
        for block in &merged {
            history.push(block, &encode(block)?, blocks::row_count(block)?);
        }
        history.raw.push(']');
        history.synced = false;
        self.assembled = true;
        Ok(true)
    }
}

impl Store {
    /// The size, `data_version` and (when it may have moved) stored text of a blob, read inside
    /// one read snapshot, so the version cannot be older than the text it describes.
    fn blob_state(
        &self,
        original: &str,
        compare: Option<&str>,
    ) -> Result<(i64, i64, Option<String>), String> {
        let tx = if self.conn.is_autocommit() {
            Some(sql(self.conn.unchecked_transaction())?)
        } else {
            None
        };
        // The first read starts the snapshot; the version is read after it.
        let size: i64 = sql(self.conn.query_row(
            "SELECT octet_length(blocks_json) FROM sessions WHERE id=?1",
            [original],
            |row| row.get(0),
        ))?;
        let version: i64 = sql(self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0)))?;
        let stored = match compare {
            Some(raw) if raw.len() as i64 == size => Some(sql(self.conn.query_row(
                "SELECT blocks_json FROM sessions WHERE id=?1",
                [original],
                |row| row.get::<_, String>(0),
            ))?),
            _ => None,
        };
        drop(tx);
        Ok((size, version, stored))
    }

    /// The stored text of a blob with its `data_version`, read in one snapshot.
    pub(super) fn shared_read_blob(&self, original: &str) -> Result<(String, i64), String> {
        let tx = if self.conn.is_autocommit() {
            Some(sql(self.conn.unchecked_transaction())?)
        } else {
            None
        };
        let raw: String = sql(self.conn.query_row(
            "SELECT blocks_json FROM sessions WHERE id=?1",
            [original],
            |row| row.get(0),
        ))?;
        let version: i64 = sql(self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0)))?;
        drop(tx);
        Ok((raw, version))
    }

    pub(super) fn history_generation(&self, id: i64) -> u64 {
        self.shared
            .as_ref()
            .unwrap()
            .generations
            .borrow()
            .get(&id)
            .copied()
            .unwrap_or(0)
    }

    /// This process changed the stored blocks of `id` outside a planned save.
    pub(super) fn history_changed(&self, id: i64) {
        let shared = self.shared.as_ref().unwrap();
        shared.history.borrow_mut().remove(id);
        *shared.generations.borrow_mut().entry(id).or_default() += 1;
    }

    /// The session is gone.
    pub(super) fn history_forget(&self, id: i64) {
        let shared = self.shared.as_ref().unwrap();
        shared.history.borrow_mut().remove(id);
        shared.generations.borrow_mut().remove(&id);
    }

    /// Remember what a loader just read, so the first save does not read it again. Returns
    /// the revision of those blocks. A history that was capped on the way in (it shrank) is
    /// written back, once, only if the stored text is still the one that was read: opening a
    /// legacy history then does not pay for its full parse on every open.
    #[allow(clippy::too_many_arguments)] // one read result, passed through as read
    pub(super) fn history_seed(
        &self,
        id: i64,
        original: &str,
        blocks: &[Value],
        rows: &[usize],
        capped: &[bool],
        version: i64,
        stored: &str,
    ) -> HistoryRevision {
        match History::from_blocks(blocks, rows, capped, version, stored) {
            Ok(mut history) => {
                let revision = history.revision();
                // Only a session this app owns is rewritten: the checks of `plan_write`.
                let owned = self.remote_session(id).is_ok_and(|remote| remote.is_none())
                    && self.cloud_location(id).is_ok_and(|place| !place.is_cloud());
                if history.raw.len() < stored.len() && owned && self.shared_writable().is_ok() {
                    let written = self.conn.execute(
                        "UPDATE sessions SET blocks_json=?2 WHERE id=?1 AND blocks_json=?3",
                        rusqlite::params![original, history.raw, stored],
                    );
                    history.synced = written.is_ok_and(|rows| rows == 1);
                }
                let shared = self.shared.as_ref().unwrap();
                *shared.generations.borrow_mut().entry(id).or_default() += 1;
                shared.history.borrow_mut().put(id, history);
                revision
            }
            Err(_) => HistoryRevision::of(blocks),
        }
    }

    /// The history the database holds for `id`, from the cache when it is still valid and by
    /// one full read otherwise. The caller owns it until it is put back.
    fn current_history(&self, id: i64, original: &str) -> Result<History, String> {
        let cached = self.shared.as_ref().unwrap().history.borrow_mut().take(id);
        let compare = cached.as_ref().filter(|c| c.synced).map(|c| c.raw.as_str());
        let (size, version, stored) = self.blob_state(original, compare)?;
        if let Some(mut cached) = cached {
            let same_size = cached.raw.len() as i64 == size;
            if cached.version == version && (!cached.synced || same_size) {
                return Ok(cached);
            }
            // Another connection committed. Most commits are other sessions' rows.
            if let Some(stored) = stored {
                if stored == cached.raw {
                    cached.version = version;
                    return Ok(cached);
                }
                return History::build(&stored, version);
            }
        }
        // `blob_state` ran first, so a commit after it only makes the version look older.
        let (raw, _) = self.shared_read_blob(original)?;
        History::build(&raw, version)
    }

    /// Step 1 of a save: `None` when this is not a blob history (the caller saves it the whole
    /// way), else the plan holding the validated history.
    pub(in crate::store) fn shared_plan_tail(
        &self,
        id: i64,
        start: usize,
        message: Option<&str>,
    ) -> Result<Option<TailPlan>, String> {
        self.shared_writable()?;
        let original = self.persisted_session_id(id)?;
        if self.shared_window(id, &original)?.is_some() {
            return Ok(None);
        }
        let generation = self.history_generation(id);
        let history = self.current_history(id, &original)?;
        if self
            .shared
            .as_ref()
            .unwrap()
            .snapshots
            .borrow()
            .get(&id)
            .is_some_and(|old| *old != history.revision())
        {
            return Err("This conversation changed in another window. Reopen it before saving; its data was preserved.".into());
        }
        let mut first = history.first_block(start);
        // A draft this message replaces may sit before the tail.
        if let Some(message) = message {
            if let Some((ix, _)) = history.drafts.iter().find(|(_, draft)| draft == message) {
                first = first.min(*ix);
            }
        }
        let before = history.rows[..first].iter().sum();
        Ok(Some(TailPlan {
            id,
            original,
            version: history.version,
            history,
            generation,
            start,
            message: message.map(str::to_owned),
            first,
            before,
            assembled: false,
            prefix_len: 0,
            old_rest: String::new(),
        }))
    }

    /// Step 3 of a save: `false` when something changed since the plan was made (another
    /// window committed, or this process wrote the session), so nothing was written and the
    /// caller saves the whole way.
    pub(in crate::store) fn shared_commit_tail(
        &self,
        plan: TailPlan,
        rows_changed: bool,
    ) -> Result<bool, String> {
        if !plan.assembled {
            return Ok(false);
        }
        let TailPlan {
            id,
            original,
            history,
            generation,
            version,
            message,
            prefix_len,
            old_rest,
            ..
        } = plan;
        let tx = sql(self.conn.unchecked_transaction())?;
        // The first read starts this transaction's snapshot; the version follows it.
        let _: i64 = sql(self.conn.query_row(
            "SELECT octet_length(blocks_json) FROM sessions WHERE id=?1",
            [&original],
            |row| row.get(0),
        ))?;
        let now: i64 = sql(self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0)))?;
        if self.history_generation(id) != generation {
            return Ok(false);
        }
        // Another connection committed (often an unrelated row). Land the save anyway when this
        // session's stored text is still exactly what it was planned against.
        if now != version {
            let stored: String = sql(self.conn.query_row(
                "SELECT blocks_json FROM sessions WHERE id=?1",
                [&original],
                |row| row.get(0),
            ))?;
            let same = stored.len() == prefix_len + old_rest.len()
                && stored.as_bytes()[prefix_len..] == *old_rest.as_bytes()
                && stored.as_bytes()[..prefix_len] == history.raw.as_bytes()[..prefix_len];
            if !same {
                return Ok(false);
            }
        }
        sql(self.conn.execute(
            "UPDATE sessions SET blocks_json=?2 WHERE id=?1",
            rusqlite::params![original, history.raw],
        ))?;
        self.shared_patch(
            id,
            &[
                (
                    "has_user_message",
                    json!(history.flags.iter().any(|flag| flag & 1 != 0)),
                ),
                (
                    "is_draft",
                    json!(history.flags.iter().any(|flag| flag & 2 != 0)),
                ),
            ],
        )?;
        let queue = match &message {
            Some(message) => Some(self.shared_dequeue(id, message)?),
            None => None,
        };
        if rows_changed {
            self.shared_patch(id, &[("updated_at", json!(crate::time::now_ms()))])?;
        }
        sql(tx.commit())?;
        let shared = self.shared.as_ref().unwrap();
        if let Some(queue) = queue {
            shared.queues.borrow_mut().insert(id, queue);
        }
        shared.snapshots.borrow_mut().insert(id, history.revision());
        *shared.generations.borrow_mut().entry(id).or_default() += 1;
        let mut history = history;
        history.synced = true;
        history.version = now;
        shared.history.borrow_mut().put(id, history);
        Ok(true)
    }

    /// Plan, assemble and commit one save with the store held throughout. The three steps are
    /// separate so a caller can release the lock between them; see `Store::plan_write`.
    pub(super) fn shared_write_tail(
        &self,
        id: i64,
        start: usize,
        rows: &[crate::transcript::Row],
        message: Option<&str>,
    ) -> Result<bool, String> {
        for _ in 0..3 {
            let Some(mut plan) = self.shared_plan_tail(id, start, message)? else {
                return Ok(false);
            };
            if !plan.assemble(rows)? {
                return Ok(false);
            }
            if self.shared_commit_tail(plan, !rows.is_empty())? {
                return Ok(true);
            }
        }
        Ok(false)
    }
}
