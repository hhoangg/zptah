//! Reply search of a Mono's threads (spec 14.4). The thread sessions are indexed in the
//! disposable search cache with their Mono and thread id, so one FTS query finds the replies of
//! one Mono. A store with no cache file (in memory) scans the transcripts instead.
use super::Store;
use crate::search::index::{Doc, Index, Message, ReplyRow};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// The searchable messages of loaded transcript rows, joined as the global search joins them.
fn messages_of(rows: &[crate::transcript::Row]) -> (Vec<Message>, bool) {
    let mut messages = Vec::new();
    let mut capped = false;
    let mut ix = 0;
    while ix < rows.len() {
        let from = ix;
        let (text, next, was_capped) = crate::search::join_message(rows, from);
        ix = next;
        capped |= was_capped;
        if let Some(text) = crate::search::searchable_text(&rows[from].role, &text) {
            messages.push(Message {
                row_ix: from,
                role: rows[from].role.clone(),
                text,
            });
        }
    }
    (messages, capped)
}

impl Store {
    fn thread_messages(&self, session: i64) -> Result<(Vec<Message>, bool), String> {
        if self.shared.is_some() {
            return self.shared_index_messages(session);
        }
        Ok(messages_of(&self.load(session)?.rows))
    }

    /// A cheap value that changes whenever the saved transcript of the session changes.
    fn thread_fingerprint(
        &self,
        session: i64,
        shared: Option<&std::collections::HashMap<String, String>>,
        persisted: &str,
    ) -> Result<String, String> {
        if let Some(map) = shared {
            return Ok(map.get(persisted).cloned().unwrap_or_default());
        }
        self.conn
            .query_row(
                "SELECT count(*), COALESCE(max(row_ix),0), COALESCE(sum(length(body)),0)
                 FROM native_rows WHERE session_id=?1",
                [session],
                |row| {
                    Ok(format!(
                        "{}:{}:{}",
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?
                    ))
                },
            )
            .map_err(|e| e.to_string())
    }

    /// The replies of the Mono's threads (`threads`: thread id and session) that contain
    /// `query`, best match first, at most `cap`. Never touches the desktop schema.
    pub fn thread_reply_hits(
        &self,
        mono_id: &str,
        query: &str,
        threads: &[(String, i64)],
        cap: usize,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Vec<ReplyRow>, String> {
        if query.trim().is_empty() || threads.is_empty() {
            return Ok(Vec::new());
        }
        if self.path != std::path::Path::new(":memory:") {
            match self.indexed_thread_replies(mono_id, query, threads, cap, cancel) {
                Ok(hits) => return Ok(hits),
                Err(_) if cancel.load(Ordering::Acquire) => return Ok(Vec::new()),
                Err(error) => {
                    eprintln!("monoptah: search index unavailable ({error}); scanning directly")
                }
            }
        }
        let needle = query.trim().to_lowercase();
        let mut hits = Vec::new();
        for (thread, session) in threads {
            if cancel.load(Ordering::Acquire) {
                return Ok(Vec::new());
            }
            for message in self.thread_messages(*session)?.0 {
                if message.text.to_lowercase().contains(&needle) {
                    hits.push(ReplyRow {
                        thread_id: thread.clone(),
                        row_ix: message.row_ix,
                        rank: 0.0,
                        text: message.text,
                    });
                }
            }
        }
        hits.truncate(cap);
        Ok(hits)
    }

    fn indexed_thread_replies(
        &self,
        mono_id: &str,
        query: &str,
        threads: &[(String, i64)],
        cap: usize,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Vec<ReplyRow>, String> {
        let index = Index::open(&self.path, cancel.clone())?;
        let shared = if self.shared.is_some() {
            Some(self.shared_fingerprints()?)
        } else {
            None
        };
        let docs = index.docs()?;
        for (thread, session) in threads {
            if cancel.load(Ordering::Acquire) {
                return Ok(Vec::new());
            }
            let Ok(persisted) = self.persisted_session_id(*session) else {
                continue;
            };
            let fingerprint = self.thread_fingerprint(*session, shared.as_ref(), &persisted)?;
            let known = docs.get(&persisted).is_some_and(|doc| {
                doc.fingerprint == fingerprint
                    && doc.mono_id.as_deref() == Some(mono_id)
                    && doc.thread_id.as_deref() == Some(thread.as_str())
            });
            if known {
                continue;
            }
            let (messages, capped) = self.thread_messages(*session)?;
            let doc = Doc {
                fingerprint,
                capped,
                mono_id: Some(mono_id.to_owned()),
                thread_id: Some(thread.clone()),
            };
            index.replace(&persisted, &doc, &messages)?;
        }
        index.thread_hits(mono_id, query, cap)
    }
}
