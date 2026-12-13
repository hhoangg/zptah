//! Reply search of a Mono's threads (spec 14.4). The thread sessions are indexed in the
//! disposable search cache with their Mono and thread id, so one FTS query finds the replies of
//! one Mono. The cache is kept up to date by `index_thread_replies` and
//! `refresh_thread_replies`, never by a search; a store with no cache file has no reply search.
use super::Store;
use crate::search::index::{Doc, Index, Message};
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

/// Why one thread was not indexed: its own session (it is gone) or a store that is shared by
/// every thread, the main database that holds the transcripts or the search index (busy,
/// corrupt). A pass skips the first and stops at the second, which would fail the same way for
/// every other thread.
enum IndexFailure {
    Thread(String),
    /// The main store failed to read a transcript or its fingerprint.
    Store(String),
    Index(String),
}

/// A reply pass that ended with an error of the index: how many threads it indexed before.
#[derive(Debug)]
pub struct ReplyPassError {
    pub indexed: usize,
    pub message: String,
}

impl IndexFailure {
    /// The failure of `persisted_session_id`: a session that is gone is this thread's, anything
    /// else (the main store could not answer) is the store's.
    fn of_session(error: String) -> Self {
        if error == super::shared::SESSION_GONE {
            Self::Thread(error)
        } else {
            Self::Store(error)
        }
    }

    fn into_message(self) -> String {
        match self {
            Self::Thread(message) | Self::Store(message) | Self::Index(message) => message,
        }
    }
}

impl Store {
    fn thread_messages(&self, session: i64) -> Result<(Vec<Message>, bool), String> {
        if self.shared.is_some() {
            return self.shared_index_messages(session);
        }
        Ok(messages_of(&self.load(session)?.rows))
    }

    /// A cheap value that changes whenever the saved transcript of the session changes. One
    /// session only: it never lists the others.
    fn thread_fingerprint(&self, session: i64, persisted: &str) -> Result<String, String> {
        if self.shared.is_some() {
            return self.shared_fingerprint_of(persisted);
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

    /// Brings one thread's replies in the cache up to date; a no-op when its fingerprint is the
    /// stored one. `known` is the stored doc of the session, when the caller has it.
    fn index_thread_with(
        &self,
        index: &Index,
        mono_id: &str,
        thread_id: &str,
        session: i64,
        known: Option<&Doc>,
    ) -> Result<bool, IndexFailure> {
        #[cfg(test)]
        THREAD_INDEX_OPS.with(|ops| ops.set(ops.get() + 1));
        let persisted = self
            .persisted_session_id(session)
            .map_err(IndexFailure::of_session)?;
        // A session that is gone fails above; an error of the main store here is not about this
        // thread, so it ends the pass.
        let fingerprint = self
            .thread_fingerprint(session, &persisted)
            .map_err(IndexFailure::Store)?;
        if known.is_some_and(|doc| {
            doc.fingerprint == fingerprint
                && doc.mono_id.as_deref() == Some(mono_id)
                && doc.thread_id.as_deref() == Some(thread_id)
        }) {
            return Ok(false);
        }
        let (messages, capped) = match self.thread_messages(session) {
            Ok(read) => read,
            // A transcript that cannot be read (bad data) is this thread's; a store that cannot
            // even answer the fingerprint query fails the same way for every thread.
            Err(error) => {
                return Err(match self.thread_fingerprint(session, &persisted) {
                    Ok(_) => IndexFailure::Thread(error),
                    Err(_) => IndexFailure::Store(error),
                })
            }
        };
        let doc = Doc {
            fingerprint,
            capped,
            mono_id: Some(mono_id.to_owned()),
            thread_id: Some(thread_id.to_owned()),
        };
        index
            .replace(&persisted, &doc, &messages)
            .map_err(IndexFailure::Index)?;
        Ok(true)
    }

    /// Indexes the replies of one thread after a reply was written or its view was unloaded
    /// (spec 14.4). Never called by a search. Returns whether the cache changed.
    pub fn index_thread_replies(
        &self,
        mono_id: &str,
        thread_id: &str,
        session: i64,
        cancel: &Arc<AtomicBool>,
    ) -> Result<bool, String> {
        if self.path == std::path::Path::new(":memory:") {
            return Ok(false);
        }
        let index = Index::open(&self.path, cancel.clone())?;
        let persisted = self.persisted_session_id(session)?;
        let known = index.doc(&persisted)?;
        self.index_thread_with(&index, mono_id, thread_id, session, known.as_ref())
            .map_err(IndexFailure::into_message)
    }

    /// A background pass over the Mono's threads that have a session (`conn` reads
    /// `mono_threads`), in batches by `seq`: indexes every one whose transcript changed since it
    /// was indexed. Returns how many threads were indexed. A thread that cannot be read is
    /// skipped; an error of the index itself or of the main store (busy, corrupt) ends the pass with it, so
    /// it is reported once and not once per thread. The error says how many threads the pass
    /// had indexed by then.
    pub fn refresh_thread_replies(
        &self,
        conn: &rusqlite::Connection,
        mono_id: &str,
        cancel: &Arc<AtomicBool>,
    ) -> Result<usize, ReplyPassError> {
        const BATCH: i64 = 500;
        if self.path == std::path::Path::new(":memory:") {
            return Ok(0);
        }
        let fail = |indexed: usize| move |message: String| ReplyPassError { indexed, message };
        let index = Index::open(&self.path, cancel.clone()).map_err(fail(0))?;
        let (mut after, mut done) = (0i64, 0);
        loop {
            let batch = crate::mono::threads::thread_sessions(conn, mono_id, after, BATCH)
                .map_err(fail(done))?;
            let Some(last) = batch.last() else {
                // Every thread was visited: the replies of a thread that has no row any more
                // (deleted with its Mono) are not found by a search, and go.
                self.drop_orphan_replies(&index, conn, mono_id, cancel)
                    .map_err(fail(done))?;
                return Ok(done);
            };
            after = last.0;
            for (_, thread, session) in &batch {
                if cancel.load(Ordering::Acquire) {
                    return Ok(done);
                }
                // One thread that cannot be read (its session was deleted) must not stop the
                // pass; an error of the index would hit every thread, so it does.
                let known = match self.persisted_session_id(*session) {
                    Ok(persisted) => index.doc(&persisted).map_err(fail(done))?,
                    Err(error) => match IndexFailure::of_session(error) {
                        IndexFailure::Thread(error) => {
                            eprintln!(
                                "mono threads: cannot index the replies of {thread}: {error}"
                            );
                            continue;
                        }
                        other => return Err(fail(done)(other.into_message())),
                    },
                };
                match self.index_thread_with(&index, mono_id, thread, *session, known.as_ref()) {
                    Ok(true) => done += 1,
                    Ok(false) => {}
                    Err(IndexFailure::Thread(error)) => {
                        eprintln!("mono threads: cannot index the replies of {thread}: {error}");
                    }
                    Err(IndexFailure::Store(error) | IndexFailure::Index(error)) => {
                        return Err(fail(done)(error))
                    }
                }
            }
        }
    }

    /// Removes the reply docs of `mono_id` whose thread has no row in `mono_threads`.
    fn drop_orphan_replies(
        &self,
        index: &Index,
        conn: &rusqlite::Connection,
        mono_id: &str,
        cancel: &Arc<AtomicBool>,
    ) -> Result<(), String> {
        let mut orphans = Vec::new();
        for (session, thread) in index.thread_docs(mono_id)? {
            if cancel.load(Ordering::Acquire) {
                return Ok(());
            }
            if crate::mono::threads::get(conn, &thread)?.is_none() {
                orphans.push(session);
            }
        }
        index.remove(&orphans)
    }

    /// Drops the indexed replies of every Mono that is not in `known` (a Mono deleted while its
    /// docs could not be removed, or by an older build). Returns how many docs went.
    pub fn drop_replies_of_unknown_monos(&self, known: &[String]) -> Result<usize, String> {
        if self.path == std::path::Path::new(":memory:") {
            return Ok(0);
        }
        let index = Index::open(&self.path, Arc::new(AtomicBool::new(false)))?;
        let orphans: Vec<String> = index
            .thread_doc_owners()?
            .into_iter()
            .filter(|(mono, _)| !known.contains(mono))
            .map(|(_, session)| session)
            .collect();
        index.remove(&orphans)?;
        Ok(orphans.len())
    }

    /// Drops the indexed replies of a deleted thread session, given its persisted id (read before
    /// the session is deleted: a shared store forgets the id with the row). A store with no cache
    /// file has nothing to drop.
    pub fn forget_thread_replies(&self, persisted: &[String]) -> Result<(), String> {
        if self.path == std::path::Path::new(":memory:") {
            return Ok(());
        }
        Index::open(&self.path, Arc::new(AtomicBool::new(false)))?.remove(persisted)
    }

    /// One page of the Mono's thread search: root posts and replies in one query over the reply
    /// cache with the thread database attached, filtered, deduplicated by thread and ordered in
    /// SQL, then cut by keyset (spec 14.4). The cost depends on the page, not on the number of
    /// threads: nothing is indexed here. A store with no cache file searches the root posts only.
    #[allow(clippy::too_many_arguments)]
    pub fn thread_search_page(
        &self,
        conn: &rusqlite::Connection,
        threads_db: &std::path::Path,
        mono_id: &str,
        query: &str,
        filter: &crate::mono::threads::ThreadFilter,
        after: Option<&crate::mono::threads::HitCursor>,
        limit: usize,
        cancel: &Arc<AtomicBool>,
    ) -> Result<crate::mono::threads::HitPage, String> {
        if self.path == std::path::Path::new(":memory:") {
            // No reply cache: the root posts are searched, the replies are not.
            return crate::mono::threads::search_roots_page(conn, mono_id, query, filter, after);
        }
        let index = Index::open(&self.path, cancel.clone())?;
        crate::mono::threads::search_page(
            &index, conn, threads_db, mono_id, query, filter, after, limit,
        )
    }
}

#[cfg(test)]
thread_local! {
    /// Per-thread index operations (fingerprint reads) run by this thread.
    pub(crate) static THREAD_INDEX_OPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Per-thread index operations run by this thread so far.
#[cfg(test)]
pub(crate) fn thread_index_ops() -> usize {
    THREAD_INDEX_OPS.with(|ops| ops.get())
}
