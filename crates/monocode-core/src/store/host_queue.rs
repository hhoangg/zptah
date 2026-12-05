//! Host-side updates of a cloud session that could not be sent yet.
//!
//! Archiving or deleting a cloud session takes effect locally at once and never wakes or
//! needs its instance (a Docker sandbox or a codespace). The matching `sessions.update` /
//! `sessions.delete` on the Host inside the instance is sent when the instance is connected;
//! otherwise it waits here, per instance, and is flushed the next time that instance is
//! connected for any other reason (see [`flush`]). `Store::forget_cloud` drops the queue of
//! an instance that is gone.
use super::Store;
use crate::cloud_sessions::{CloudBackendKind, CloudRef, Host};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Mutex;

/// What is still to be told to the Host about one session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "op", content = "value")]
pub enum HostOpKind {
    /// `sessions.update {archived}`.
    Archived(bool),
    /// `sessions.delete`.
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostOp {
    pub environment_id: String,
    pub project_id: String,
    /// The Host's own session id.
    pub session_id: String,
    pub kind: HostOpKind,
}

fn key(cloud: &CloudRef) -> String {
    let kind = match cloud.kind {
        CloudBackendKind::Codespaces => "codespace",
        CloudBackendKind::DockerSandbox => "sandbox",
    };
    format!("cloud-host-queue.v1:{kind}:{}", cloud.name)
}

impl Store {
    /// The updates still waiting for the Host of `cloud`, oldest first.
    pub fn queued_host_ops(&self, cloud: &CloudRef) -> Result<Vec<HostOp>, String> {
        match self.setting(&key(cloud))? {
            Some(raw) => {
                serde_json::from_str(&raw).map_err(|e| format!("Cannot read the Host queue: {e}"))
            }
            None => Ok(Vec::new()),
        }
    }

    fn save_host_ops(&self, cloud: &CloudRef, ops: &[HostOp]) -> Result<(), String> {
        if ops.is_empty() {
            return self.delete_setting(&key(cloud));
        }
        self.save_setting(
            &key(cloud),
            &serde_json::to_string(ops).map_err(|e| e.to_string())?,
        )
    }

    /// Queues `op` for `cloud`. A newer op replaces an older one for the same Host session,
    /// and a delete wins over everything that was queued before it.
    pub fn queue_host_op(&self, cloud: &CloudRef, op: HostOp) -> Result<(), String> {
        let mut ops = self.queued_host_ops(cloud)?;
        ops.retain(|queued| {
            !(queued.environment_id == op.environment_id && queued.session_id == op.session_id)
        });
        ops.push(op);
        self.save_host_ops(cloud, &ops)
    }

    /// Removes `done` from the queue of `cloud` (sent, or no longer wanted).
    pub fn complete_host_op(&self, cloud: &CloudRef, done: &HostOp) -> Result<(), String> {
        let mut ops = self.queued_host_ops(cloud)?;
        ops.retain(|queued| queued != done);
        self.save_host_ops(cloud, &ops)
    }

    /// Drops every queued op of one Host session (it was just deleted on the Host itself).
    pub(crate) fn forget_host_ops_of(
        &self,
        cloud: &CloudRef,
        environment_id: &str,
        session_id: &str,
    ) -> Result<(), String> {
        let mut ops = self.queued_host_ops(cloud)?;
        ops.retain(|op| !(op.environment_id == environment_id && op.session_id == session_id));
        self.save_host_ops(cloud, &ops)
    }

    /// Drops the whole queue of `cloud` (the instance is gone).
    pub fn clear_host_queue(&self, cloud: &CloudRef) -> Result<(), String> {
        self.delete_setting(&key(cloud))
    }

    /// The archived flag a queued update still has to send for the Host session
    /// `session_id` of `environment_id`: the Host's own flag must not overwrite it.
    pub(super) fn queued_archived(
        &self,
        cloud: &CloudRef,
        environment_id: &str,
        session_id: &str,
    ) -> Result<Option<bool>, String> {
        Ok(self
            .queued_host_ops(cloud)?
            .into_iter()
            .find(|op| op.environment_id == environment_id && op.session_id == session_id)
            .and_then(|op| match op.kind {
                HostOpKind::Archived(flag) => Some(flag),
                HostOpKind::Delete => None,
            }))
    }

    /// True when a delete of the Host session is still queued: the session must not come
    /// back from a Host listing or snapshot.
    pub(super) fn delete_queued(
        &self,
        cloud: &CloudRef,
        environment_id: &str,
        session_id: &str,
    ) -> Result<bool, String> {
        Ok(self.queued_host_ops(cloud)?.iter().any(|op| {
            op.environment_id == environment_id
                && op.session_id == session_id
                && op.kind == HostOpKind::Delete
        }))
    }
}

/// Sends the request of `op` to the Host. Never wakes anything: an instance that is not
/// connected answers a not-connected error.
pub(crate) fn send(host: &dyn Host, op: &HostOp) -> Result<(), String> {
    let machine = host
        .machines()?
        .into_iter()
        .find(|machine| machine.environment_id == op.environment_id)
        .ok_or("Machine is no longer connected. Reconnect in Settings → Connections.")?;
    let (method, mut params) = match &op.kind {
        HostOpKind::Archived(flag) => ("sessions.update", json!({"archived": flag})),
        HostOpKind::Delete => ("sessions.delete", json!({})),
    };
    params["sessionId"] = json!(op.session_id);
    params["projectId"] = json!(op.project_id);
    host.request(&machine.id, method, params).map(|_| ())
}

/// True for an error that says "the instance is not reachable now" (retry later), as
/// opposed to the Host refusing the request.
pub(crate) fn is_unreachable(error: &str) -> bool {
    crate::cloud_sessions::is_not_connected(error)
        || error.starts_with("Machine is no longer connected")
        || error.starts_with("Remote connections are unavailable")
}

/// True only for a definite refusal by the Host (it answered and said no): such an op would
/// be refused forever, so it is dropped. Every other error (timeouts, 5xx, a locked store,
/// not connected) may be gone on the next try and keeps the op queued.
pub(crate) fn is_rejection(error: &str) -> bool {
    error.starts_with("Host rejected request")
}

/// The process-wide lock of one instance's queue: whoever sends a queued update holds it, so
/// an older update can never reach the Host after a newer one.
pub(crate) fn cloud_lock(cloud: &CloudRef) -> std::sync::Arc<Mutex<()>> {
    static LOCKS: std::sync::OnceLock<
        Mutex<std::collections::HashMap<String, std::sync::Arc<Mutex<()>>>>,
    > = std::sync::OnceLock::new();
    LOCKS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entry(key(cloud))
        .or_default()
        .clone()
}

/// Sends the queued updates of `cloud` to its Host. Call it once the instance is connected
/// and BEFORE its sessions are read from the Host, so a snapshot cannot undo a local
/// archive. Never wakes the instance: it stops at the first error that is not a definite
/// Host rejection and keeps that op and the rest queued. A rejected op is dropped.
/// The store lock is held only to read and to complete an op, never while a request runs;
/// the first op is re-read under it before every send, so only the current op is sent.
pub fn flush(store: &Mutex<Store>, cloud: &CloudRef, host: &dyn Host) -> Result<usize, String> {
    let lock = cloud_lock(cloud);
    let _turn = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut sent = 0;
    loop {
        let Some(op) = store
            .lock()
            .map_err(|_| "The store is locked")?
            .queued_host_ops(cloud)?
            .into_iter()
            .next()
        else {
            return Ok(sent);
        };
        match send(host, &op) {
            Ok(()) => sent += 1,
            Err(error) if is_rejection(&error) => {}
            Err(_) => return Ok(sent),
        }
        store
            .lock()
            .map_err(|_| "The store is locked")?
            .complete_host_op(cloud, &op)?;
    }
}
