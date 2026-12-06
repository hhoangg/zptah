//! The sweep of hidden sessions a Mono's workflow once asked its questions in. Workflows no
//! longer ask a Mono, but a session of that kind left by an older version, or by a quit in the
//! middle of one, is still deleted once, at startup.
use super::*;

/// Deletes the sessions of Ask-Mono questions. Only ids the roster recorded when the question
/// started are given, so no other session is ever touched. Returns the ids that could not be
/// deleted; one already gone counts as deleted, and a failure does not hold up the others.
pub(super) fn delete_asks(store: &Database, ids: &[i64]) -> Result<Vec<i64>, String> {
    let mut db = locked(store)?;
    let existing: HashSet<i64> = db.sessions()?.into_iter().map(|s| s.id).collect();
    let mut failed = Vec::new();
    for &id in ids {
        if !existing.contains(&id) {
            continue;
        }
        match db.delete(id) {
            Ok(()) => {}
            // A shared store reports an id it no longer knows this way.
            Err(error) if error == "Session no longer exists" => {}
            Err(error) => {
                eprintln!("Could not remove workflow question session {id}: {error}");
                failed.push(id);
            }
        }
    }
    Ok(failed)
}

impl Monos {
    /// Ends the sessions of Ask-Mono questions for good. The roster forgets them first and the
    /// queued roster write has to be on disk before any row is deleted: row ids can be reused, so
    /// a quit between the two must never leave an id behind that a later start would delete. The
    /// roster is only written through the manager's ordered writes, so an older snapshot can never
    /// overwrite a newer one. A row that cannot be deleted goes back into the roster, still
    /// hidden, for the next start to try again.
    pub(in crate::monos) fn forget_asks(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        self.roster.hidden_sessions.retain(|id| !ids.contains(id));
        self.roster.ask_sessions.retain(|id| !ids.contains(id));
        let written = self.save_reporting(cx);
        let store = self.store.clone();
        let work = cx.background_executor().spawn(async move {
            let written = written
                .recv()
                .await
                .unwrap_or_else(|_| Err("The roster was not written".into()));
            let failed = match written {
                Ok(()) => delete_asks(&store, &ids),
                Err(error) => Err(error),
            };
            // Whatever could not be deleted (everything, if the roster was not written) is kept.
            failed.unwrap_or_else(|error| {
                eprintln!("Could not remove workflow question sessions: {error}");
                ids
            })
        });
        cx.spawn(async move |this, cx| {
            let keep = work.await;
            if keep.is_empty() {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                for id in keep {
                    if !this.roster.hidden_sessions.contains(&id) {
                        this.roster.hidden_sessions.push(id);
                    }
                    if !this.roster.ask_sessions.contains(&id) {
                        this.roster.ask_sessions.push(id);
                    }
                }
                this.save(cx);
            });
        })
        .detach();
    }

    /// Deletes the Ask-Mono sessions a previous run of the app left behind (once, at startup).
    pub(super) fn sweep_asks(&mut self, cx: &mut Context<Self>) {
        let candidates: Vec<i64> = self.roster.ask_sessions.clone();
        if candidates.is_empty() {
            return;
        }
        self.forget_asks(candidates, cx);
    }
}

#[cfg(test)]
mod tests;
