//! Thread search over one Mono's channel (spec 10.2, 14.4): root posts through
//! `mono_threads_fts` and replies through the search cache, in one SQL query over the cache with
//! the thread database attached. The query filters by Mono, chip and From, deduplicates by
//! thread and orders before the limit, and pages by the threads already returned.
use super::{get, MonoThread, ThreadFilter, ThreadSource};
use crate::search::index::{fold, phrase, Index};
use rusqlite::{params_from_iter, types::Value, Connection};
use std::path::Path;

impl ThreadFilter {
    /// Whether a thread passes the chip and From of the filter.
    pub fn matches(&self, thread: &MonoThread) -> bool {
        self.status.is_none_or(|status| thread.status == status)
            && (!self.unread_only || thread.unread)
            && !(self.without_chat && thread.source == ThreadSource::Chat)
            && self.source.is_none_or(|source| {
                thread.source == source
                    || (source == ThreadSource::You && thread.source == ThreadSource::Chat)
            })
    }
}

/// One search result: the thread, and for a reply match the matching line with its row index.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadHit {
    pub thread: MonoThread,
    /// The excerpt line of the best matching reply and the index of its row in the transcript
    /// (so opening the thread scrolls to it). `None` when only the root post matched.
    pub excerpt: Option<(String, usize)>,
}

/// Where the next page of hits starts: the threads the pages before returned. The rank and the
/// activity of a thread change between two page reads (`bm25` depends on statistics of the whole
/// cache, a reply moves the activity), so a sort key cannot say where a page ended: a page skips
/// the threads already returned instead, and no thread repeats or goes missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HitCursor {
    pub seen: Vec<String>,
}

/// One page of hits. `next` is the cursor of the following page, `None` at the end.
#[derive(Clone, Debug, PartialEq)]
pub struct HitPage {
    pub hits: Vec<ThreadHit>,
    pub next: Option<HitCursor>,
}

/// `(seq, thread id, session)` of up to `limit` threads of a Mono that have a session, with a
/// `seq` after `after`, oldest first: one batch of the reply indexing pass.
pub fn thread_sessions(
    conn: &Connection,
    mono_id: &str,
    after: i64,
    limit: i64,
) -> Result<Vec<(i64, String, i64)>, String> {
    let mut stmt = super::sql(conn.prepare(
        "SELECT seq, id, session_id FROM mono_threads
         WHERE mono_id=?1 AND source<>'main' AND session_id IS NOT NULL AND seq>?2
         ORDER BY seq LIMIT ?3",
    ))?;
    let rows = super::sql(
        stmt.query_map(rusqlite::params![mono_id, after, limit], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        }),
    )?;
    super::sql(rows.collect())
}

fn like_pattern(text: &str) -> String {
    format!(
        "%{}%",
        text.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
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

/// One page of the thread search of `mono_id`: the threads whose root post or a reply contains
/// `query` (case-insensitive) and that pass `filter`, best `bm25` first, then newest activity,
/// then id, without the threads of `after`. The best reply of a thread (best rank, then the lowest row)
/// gives its excerpt. `threads_db` is the database of `mono_threads`, attached to the cache.
#[allow(clippy::too_many_arguments)]
pub fn search_page(
    index: &Index,
    conn: &Connection,
    threads_db: &Path,
    mono_id: &str,
    query: &str,
    filter: &ThreadFilter,
    after: Option<&HitCursor>,
    limit: usize,
) -> Result<HitPage, String> {
    let text = query.trim();
    if text.is_empty() {
        return Ok(HitPage {
            hits: Vec::new(),
            next: None,
        });
    }
    let folded = fold(text);
    let long = folded.chars().count() >= 3;
    // ?1 root pattern, ?2 Mono, ?3 reply pattern, ?4 folded text.
    let mut values: Vec<Value> = vec![
        Value::from(if long {
            phrase(text)
        } else {
            like_pattern(text)
        }),
        Value::from(mono_id.to_owned()),
        Value::from(if long {
            phrase(&folded)
        } else {
            like_pattern(&folded)
        }),
        Value::from(folded.clone()),
    ];
    let (roots, replies) = if long {
        (
            "SELECT t.id AS tid, bm25(mono_threads_fts) AS rank FROM app.mono_threads_fts \
             JOIN app.mono_threads t ON t.seq=mono_threads_fts.rowid \
             WHERE mono_threads_fts MATCH ?1 AND t.mono_id=?2",
            "SELECT d.thread_id AS tid, r.row_ix AS row_ix, r.text AS text, bm25(rows_fts) AS rank \
             FROM rows_fts JOIN rows r ON r.id=rows_fts.rowid \
             JOIN docs d ON d.session_id=r.session_id \
             WHERE rows_fts MATCH ?3 AND d.mono_id=?2 AND d.thread_id IS NOT NULL \
             AND instr(r.folded, ?4)>0",
        )
    } else {
        (
            "SELECT t.id AS tid, 0.0 AS rank FROM app.mono_threads t \
             WHERE t.mono_id=?2 AND t.root_excerpt LIKE ?1 ESCAPE '\\'",
            "SELECT d.thread_id AS tid, r.row_ix AS row_ix, r.text AS text, 0.0 AS rank \
             FROM rows r JOIN docs d ON d.session_id=r.session_id \
             WHERE d.mono_id=?2 AND d.thread_id IS NOT NULL AND r.folded LIKE ?3 ESCAPE '\\'",
        )
    };
    // The hidden main row is no thread of the channel.
    let mut wanted = String::from(" AND t.source<>'main'");
    if let Some(status) = filter.status {
        values.push(Value::from(status.as_str().to_owned()));
        wanted.push_str(&format!(" AND t.status=?{}", values.len()));
    }
    if filter.unread_only {
        wanted.push_str(" AND t.unread=1");
    }
    if let Some(source) = filter.source {
        wanted.push_str(&super::source_clause("t.source", source, &mut values));
    }
    if filter.without_chat {
        wanted.push_str(" AND t.source<>'chat'");
    }
    if let Some(after) = after {
        let seen = serde_json::to_string(&after.seen).map_err(|e| e.to_string())?;
        values.push(Value::from(seen));
        wanted.push_str(&format!(
            " AND t.id NOT IN (SELECT value FROM json_each(?{}))",
            values.len()
        ));
    }
    // One more than the page, to know whether another follows.
    values.push(Value::from(
        i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX),
    ));
    // `CROSS JOIN` fixes the order: the hits drive and each looks its thread up by id. Left to
    // itself the planner scans every thread of the Mono through the `mono_id` index instead, so
    // the cost would grow with the number of threads.
    let sql_text = format!(
        "WITH root AS ({roots}),
         m AS MATERIALIZED ({replies}),
         rep AS (SELECT tid, row_ix, text, rank FROM (
             SELECT tid, row_ix, text, rank,
                    ROW_NUMBER() OVER (PARTITION BY tid ORDER BY rank, row_ix) AS n FROM m
         ) WHERE n=1),
         hit AS (SELECT tid, MIN(rank) AS rank FROM
             (SELECT tid, rank FROM root UNION ALL SELECT tid, rank FROM rep) GROUP BY tid)
         SELECT t.id, hit.rank, t.last_activity_at, rep.row_ix, rep.text
         FROM hit CROSS JOIN app.mono_threads t ON t.id=hit.tid LEFT JOIN rep ON rep.tid=hit.tid
         WHERE t.mono_id=?2{wanted}
         ORDER BY hit.rank, t.last_activity_at DESC, t.id LIMIT ?{}",
        values.len()
    );
    type Found = (String, f64, i64, Option<usize>, Option<String>);
    let found: Vec<Found> = {
        let attach = index.conn.execute(
            "ATTACH DATABASE ?1 AS app",
            [threads_db.to_string_lossy().as_ref()],
        );
        super::sql(attach)?;
        let result = (|| {
            let mut stmt = super::sql(index.conn.prepare(&sql_text))?;
            let collected: Result<Vec<Found>, _> = {
                let rows = super::sql(stmt.query_map(params_from_iter(values), |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get::<_, Option<i64>>(3)?.map(|row| row.max(0) as usize),
                        r.get(4)?,
                    ))
                }))?;
                rows.collect()
            };
            #[cfg(test)]
            STATEMENT_WORK.with(|work| {
                use rusqlite::StatementStatus::{FullscanStep, VmStep};
                work.set((stmt.get_status(FullscanStep), stmt.get_status(VmStep)));
            });
            super::sql(collected)
        })();
        let _ = index.conn.execute_batch("DETACH DATABASE app");
        result?
    };
    #[cfg(test)]
    ROWS_LOADED.with(|n| n.set(n.get() + found.len()));
    let more = found.len() > limit;
    let mut hits = Vec::new();
    let mut seen = after.map(|after| after.seen.clone()).unwrap_or_default();
    for (id, _, _, row, reply) in found.into_iter().take(limit) {
        seen.push(id.clone());
        let Some(thread) = get(conn, &id)? else {
            continue;
        };
        let excerpt = row
            .zip(reply)
            .map(|(row, line)| (reply_excerpt(&line, text), row));
        hits.push(ThreadHit { thread, excerpt });
    }
    Ok(HitPage {
        hits,
        next: more.then_some(HitCursor { seen }),
    })
}

/// A page of the roots-only search, for a store that has no reply cache (an in-memory one):
/// the threads whose root post contains `query`, best match first, in one page with no cursor.
pub fn search_roots_page(
    conn: &Connection,
    mono_id: &str,
    query: &str,
    filter: &ThreadFilter,
    after: Option<&HitCursor>,
) -> Result<HitPage, String> {
    // Everything came in the first page: a later one has nothing.
    if after.is_some() {
        return Ok(HitPage {
            hits: Vec::new(),
            next: None,
        });
    }
    let hits = super::search(conn, mono_id, query, 500)?
        .into_iter()
        .filter(|thread| filter.matches(thread))
        .map(|thread| ThreadHit {
            thread,
            excerpt: None,
        })
        .collect();
    Ok(HitPage { hits, next: None })
}

#[cfg(test)]
thread_local! {
    /// `(full scan steps, VM steps)` SQLite counted for the last page query on this thread.
    pub(crate) static STATEMENT_WORK: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
}

/// The work SQLite counted for the last page query on this thread.
#[cfg(test)]
pub(crate) fn statement_work() -> (i32, i32) {
    STATEMENT_WORK.with(|work| work.get())
}

#[cfg(test)]
thread_local! {
    /// Rows the thread search read from the database on this thread.
    pub(crate) static ROWS_LOADED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Rows the thread search read on this thread so far.
#[cfg(test)]
pub(crate) fn rows_loaded() -> usize {
    ROWS_LOADED.with(|n| n.get())
}
