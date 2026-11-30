//! Which sessions a workflow run started for its steps. A marked session is never listed in the
//! sidebar, the phone or web catalog or the title tabs; it is seen in the run it belongs to. The
//! table lives in the session database, is created on the first write and is keyed by the
//! persisted session id, so it outlives a run that was pruned.
use super::Store;
use rusqlite::params;
use std::collections::HashMap;

/// The step a marked session belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowStepMark {
    pub workflow_id: String,
    pub run_id: String,
    pub node_id: String,
}

fn sql<T>(result: rusqlite::Result<T>) -> Result<T, String> {
    result.map_err(|e| e.to_string())
}

impl Store {
    fn has_step_sessions_table(&self) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'workflow_step_sessions'",
                [],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// Marks the session `persisted` (its persisted id) as the session of a workflow step.
    /// Marking twice keeps the first mark.
    pub fn mark_workflow_step_session(
        &self,
        persisted: &str,
        mark: &WorkflowStepMark,
    ) -> Result<(), String> {
        sql(self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS workflow_step_sessions (
               session_id TEXT PRIMARY KEY,
               workflow_id TEXT,
               run_id TEXT,
               node_id TEXT
             );",
        ))?;
        sql(self.conn.execute(
            "INSERT OR IGNORE INTO workflow_step_sessions
               (session_id, workflow_id, run_id, node_id)
             VALUES (?1, ?2, ?3, ?4)",
            params![persisted, mark.workflow_id, mark.run_id, mark.node_id],
        ))?;
        Ok(())
    }

    /// The local id of the session a run file or a mark names by its persisted id: a plain id, a
    /// shared-database id, or the `remote:<env>:<id>` of a cloud session. A cloud session is not in
    /// the sessions table, so it is found among the remote sessions; the id a start was given
    /// while it was still being made ends in the local id, which stays the session's after the
    /// start (the persisted id may change to the real one).
    pub fn resolve_workflow_session_id(&self, persisted: &str) -> Option<i64> {
        match self.resolve_session_id(persisted) {
            Ok(id) => Some(id),
            Err(_) if persisted.starts_with("remote:") => {
                let listed = self
                    .sessions()
                    .ok()?
                    .into_iter()
                    .map(|s| s.id)
                    .filter(|id| *id < 0)
                    .find(|id| self.persisted_session_id(*id).ok().as_deref() == Some(persisted));
                let from_tail = || {
                    let tail = persisted.rsplit(':').next()?.parse::<i64>().ok()?;
                    (tail < 0 && self.remote_session(tail).ok().flatten().is_some()).then_some(tail)
                };
                listed.or_else(from_tail)
            }
            Err(_) => None,
        }
    }

    /// Every marked session, by persisted session id. Empty when nothing was ever marked.
    pub fn workflow_step_sessions(&self) -> Result<HashMap<String, WorkflowStepMark>, String> {
        if !self.has_step_sessions_table() {
            return Ok(HashMap::new());
        }
        let mut statement = sql(self.conn.prepare(
            "SELECT session_id, COALESCE(workflow_id, ''), COALESCE(run_id, ''),
                    COALESCE(node_id, '')
             FROM workflow_step_sessions",
        ))?;
        let rows = sql(statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                WorkflowStepMark {
                    workflow_id: row.get(1)?,
                    run_id: row.get(2)?,
                    node_id: row.get(3)?,
                },
            ))
        }))?;
        rows.collect::<rusqlite::Result<_>>()
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "workflow_step_sessions_tests.rs"]
mod tests;
