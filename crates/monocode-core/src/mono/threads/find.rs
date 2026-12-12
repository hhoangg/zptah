//! Thread search over one Mono's channel (spec 10.2, 14.4): root posts through
//! `mono_threads_fts`, replies through the search cache, merged by thread id.
use super::{get, int, sql, Connection, MonoThread, ThreadFilter};
use crate::search::index::ReplyRow;
use rusqlite::{params_from_iter, types::Value};
use std::collections::HashMap;

/// Most ids one search keeps from each source; the merged list is paged inside it.
pub const SEARCH_CAP: usize = 2000;

impl ThreadFilter {
    /// Whether a thread passes the chip and From of the filter.
    pub fn matches(&self, thread: &MonoThread) -> bool {
        self.status.is_none_or(|status| thread.status == status)
            && (!self.unread_only || thread.unread)
            && self.source.is_none_or(|source| thread.source == source)
    }
}

/// The excerpt line of a reply hit and the row it is in.
type ReplyLine = Option<(String, usize)>;

/// One search result: the thread, and for a reply match the matching line with its row index.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadHit {
    pub thread: MonoThread,
    /// The excerpt line of the best matching reply and the index of its row in the transcript
    /// (so opening the thread scrolls to it). `None` when only the root post matched.
    pub excerpt: Option<(String, usize)>,
}

/// One page of merged hits. `next` is the `skip` of the following page, `None` at the end.
#[derive(Clone, Debug, PartialEq)]
pub struct HitPage {
    pub hits: Vec<ThreadHit>,
    pub next: Option<usize>,
}

/// `(thread id, session)` of every thread of a Mono that has a session, the replies to search.
pub fn thread_sessions(conn: &Connection, mono_id: &str) -> Result<Vec<(String, i64)>, String> {
    let mut stmt = sql(conn.prepare(
        "SELECT id, session_id FROM mono_threads WHERE mono_id=?1 AND session_id IS NOT NULL",
    ))?;
    let rows = sql(stmt.query_map([mono_id], |r| Ok((r.get(0)?, r.get(1)?))))?;
    sql(rows.collect())
}

fn like_pattern(text: &str) -> String {
    format!(
        "%{}%",
        text.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

/// Thread ids whose root post contains `text` (case-insensitive) and that pass `filter`, best
/// match first with the `bm25` rank (0 for a text under three characters, which cannot use the
/// trigram index and falls back to `LIKE`), at most `cap`.
pub fn search_roots(
    conn: &Connection,
    mono_id: &str,
    text: &str,
    filter: &ThreadFilter,
    cap: usize,
) -> Result<Vec<(String, f64)>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let long = text.chars().count() >= 3;
    let mut values: Vec<Value> = Vec::new();
    let mut query = if long {
        // One quoted phrase: user text must never be read as FTS syntax.
        values.push(Value::from(format!("\"{}\"", text.replace('"', "\"\""))));
        "SELECT t.id, bm25(mono_threads_fts) FROM mono_threads_fts f \
         JOIN mono_threads t ON t.seq=f.rowid WHERE mono_threads_fts MATCH ?1"
            .to_owned()
    } else {
        values.push(Value::from(like_pattern(text)));
        "SELECT t.id, 0.0 FROM mono_threads t WHERE t.root_excerpt LIKE ?1 ESCAPE '\\'".to_owned()
    };
    values.push(Value::from(mono_id.to_owned()));
    query.push_str(" AND t.mono_id=?2");
    if let Some(status) = filter.status {
        values.push(Value::from(status.as_str().to_owned()));
        query.push_str(&format!(" AND t.status=?{}", values.len()));
    }
    if filter.unread_only {
        query.push_str(" AND t.unread=1");
    }
    if let Some(source) = filter.source {
        values.push(Value::from(source.as_str().to_owned()));
        query.push_str(&format!(" AND t.source=?{}", values.len()));
    }
    values.push(Value::from(int(cap as u64)));
    let order = if long { "bm25(mono_threads_fts), " } else { "" };
    query.push_str(&format!(
        " ORDER BY {order}t.last_activity_at DESC, t.id LIMIT ?{}",
        values.len()
    ));
    let mut stmt = sql(conn.prepare(&query))?;
    let rows = sql(stmt.query_map(params_from_iter(values), |r| Ok((r.get(0)?, r.get(1)?))))?;
    sql(rows.collect())
}

/// One line around the first match of `query` in `text`, on a single line.
pub fn reply_excerpt(text: &str, query: &str) -> String {
    const BEFORE: usize = 40;
    const AFTER: usize = 100;
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    let lowered: Vec<char> = flat.to_lowercase().chars().collect();
    let needle: Vec<char> = query.trim().to_lowercase().chars().collect();
    // The fold can change the length of a few characters; then the line starts at the top.
    let at = if lowered.len() == chars.len() && !needle.is_empty() {
        lowered
            .windows(needle.len())
            .position(|window| window == needle.as_slice())
            .unwrap_or(0)
    } else {
        0
    };
    let from = at.saturating_sub(BEFORE);
    let to = (at + needle.len() + AFTER).min(chars.len());
    let mut line: String = chars[from..to].iter().collect();
    if from > 0 {
        line.insert(0, '\u{2026}');
    }
    if to < chars.len() {
        line.push('\u{2026}');
    }
    line
}

/// Merges the root and reply hits by thread id, ranks them by `bm25` and then `last_activity_at`
/// (newest first, ties by id), keeps the threads that pass `filter` and returns the page that
/// starts at `skip`. The best reply of a thread (best rank, then the lowest row) gives its
/// excerpt.
#[allow(clippy::too_many_arguments)]
pub fn merge_hits(
    conn: &Connection,
    mono_id: &str,
    query: &str,
    filter: &ThreadFilter,
    roots: Vec<(String, f64)>,
    replies: Vec<ReplyRow>,
    skip: usize,
    limit: usize,
) -> Result<HitPage, String> {
    struct Found {
        rank: f64,
        reply: Option<(f64, usize, String)>,
    }
    let mut found: HashMap<String, Found> = HashMap::new();
    for (id, rank) in roots {
        found.insert(id, Found { rank, reply: None });
    }
    for reply in replies {
        let entry = found.entry(reply.thread_id).or_insert(Found {
            rank: reply.rank,
            reply: None,
        });
        entry.rank = entry.rank.min(reply.rank);
        let better = entry
            .reply
            .as_ref()
            .is_none_or(|(rank, row, _)| (reply.rank, reply.row_ix) < (*rank, *row));
        if better {
            entry.reply = Some((reply.rank, reply.row_ix, reply.text));
        }
    }
    let mut rows: Vec<(f64, MonoThread, ReplyLine)> = Vec::new();
    for (id, hit) in found {
        let Some(thread) = get(conn, &id)? else {
            continue;
        };
        if thread.mono_id != mono_id || !filter.matches(&thread) {
            continue;
        }
        let excerpt = hit
            .reply
            .map(|(_, row, text)| (reply_excerpt(&text, query), row));
        rows.push((hit.rank, thread, excerpt));
    }
    rows.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then(b.1.last_activity_at.cmp(&a.1.last_activity_at))
            .then(a.1.id.cmp(&b.1.id))
    });
    let total = rows.len();
    let hits: Vec<ThreadHit> = rows
        .into_iter()
        .skip(skip)
        .take(limit)
        .map(|(_, thread, excerpt)| ThreadHit { thread, excerpt })
        .collect();
    let end = skip + hits.len();
    Ok(HitPage {
        next: (end < total).then_some(end),
        hits,
    })
}
