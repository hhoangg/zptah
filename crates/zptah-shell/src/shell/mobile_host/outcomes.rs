//! How work a device asked for ended after its call was answered: a move to or from the cloud, a
//! stop that failed late, a message that waited for a wake that never came. Kept in memory, a few
//! per kind, so a device that reads or watches the session (or lists the instances) hears the
//! truth instead of the first optimistic answer. Error texts go through
//! [`sanitize_startup_error`].
use super::*;
use monocode_core::cloud_sessions::CloudRef;
use monocode_core::mobile::cloud_policy::sanitize_startup_error;
use monocode_core::time::now_ms;
use std::time::Instant;

/// How long an ending is told, long enough for a phone that was put away.
const KEEP: Duration = Duration::from_secs(30 * 60);
/// Endings kept per kind; the oldest goes first.
const MAX: usize = 64;

/// What a device reads about a message that was dropped.
const UNSENT: &str = "The cloud instance did not wake up, so this message was not sent";

/// The newest endings by what they are about.
struct Kept<K>(VecDeque<(K, Instant, Value)>);

impl<K> Default for Kept<K> {
    fn default() -> Self {
        Self(VecDeque::new())
    }
}

impl<K: PartialEq> Kept<K> {
    fn put(&mut self, key: K, value: Value) {
        self.forget(&key);
        self.0.push_back((key, Instant::now(), value));
        if self.0.len() > MAX {
            self.0.pop_front();
        }
    }

    fn get(&self, key: &K) -> Option<&Value> {
        self.0
            .iter()
            .find(|(held, at, _)| held == key && at.elapsed() < KEEP)
            .map(|(_, _, value)| value)
    }

    fn forget(&mut self, key: &K) {
        self.0.retain(|(held, _, _)| held != key);
    }
}

#[derive(Default)]
pub(super) struct Outcomes {
    /// The last move of a session.
    moves: Kept<i64>,
    /// The dropped message of a session, for the device that sent it.
    unsent: Kept<(i64, String)>,
    /// Stops that failed after they were answered, by instance.
    stops: Kept<String>,
}

fn move_json(direction: &str, state: &str, error: Option<&str>) -> Value {
    let mut report = json!({"direction": direction, "state": state});
    if let Some(error) = error {
        report["error"] = json!(sanitize_startup_error(error));
    }
    report
}

/// A return whose ending is known. A move to the cloud is `"toCloud"`.
pub(in crate::shell) const TO_LOCAL: &str = "toLocal";
pub(in crate::shell) const TO_CLOUD: &str = "toCloud";

impl Shell {
    /// Remembers how the move of session `id` ended: `done`, `cancelled` or `failed`.
    pub(in crate::shell) fn note_move_end(
        &mut self,
        id: i64,
        direction: &str,
        state: &str,
        error: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let mut report = move_json(direction, state, error);
        report["at"] = json!(now_ms());
        self.mobile.outcomes.moves.put(id, report);
        self.schedule_mobile_push(cx);
    }

    pub(in crate::shell) fn forget_move_end(&mut self, id: i64) {
        self.mobile.outcomes.moves.forget(&id);
    }

    /// A move or return went on: the watches show it.
    pub(in crate::shell) fn mobile_move_changed(&mut self, cx: &mut Context<Self>) {
        self.schedule_mobile_push(cx);
    }

    /// The `move` field of session `id`: the move or return that is on now, else how the last
    /// one ended. None when there is neither (also after a restart of the app, where `cloud`
    /// says where the session lives).
    pub(crate) fn mobile_move_report(&self, id: i64) -> Option<Value> {
        if let Some((state, error)) = self.cloud_continue.api_status(id) {
            return Some(move_json(TO_LOCAL, state, error.as_deref()));
        }
        let Some(run) = self.cloud_moves.get(&id) else {
            return self.mobile.outcomes.moves.get(&id).cloned();
        };
        let failed = run.record.as_ref().filter(|r| r.failed_at.is_some());
        let state = if run.cancelling {
            "cancelling"
        } else if run.running {
            "running"
        } else if failed.is_some() {
            "failed"
        } else {
            "paused"
        };
        let error = failed
            .filter(|_| state == "failed")
            .and_then(|record| record.error.as_deref());
        let mut report = move_json(TO_CLOUD, state, error);
        if let Some((step, status)) = self.mobile_move_progress(id) {
            report["step"] = json!(step);
            report["status"] = json!(status);
        }
        Some(report)
    }

    /// The message `command` of `device` waited for a wake of session `id` that failed and will
    /// never go out. The device is told, and the same command may send it again.
    pub(crate) fn mobile_note_unsent(
        &mut self,
        id: i64,
        device: &str,
        command: &str,
        cx: &mut Context<Self>,
    ) {
        self.mobile.receipts.remove(command);
        self.mobile.receipt_order.retain(|held| held != command);
        // The device knows its command without the prefix the host puts before it.
        let own = command
            .strip_prefix(device)
            .and_then(|rest| rest.strip_prefix(':'))
            .unwrap_or(command);
        self.mobile.outcomes.unsent.put(
            (id, device.to_owned()),
            json!({"commandId": own, "at": now_ms(), "error": UNSENT}),
        );
        self.schedule_mobile_push(cx);
    }

    /// A newer message of `device` went out to session `id`: the dropped one is history.
    pub(super) fn mobile_forget_unsent(&mut self, id: i64, device: &str) {
        self.mobile.outcomes.unsent.forget(&(id, device.to_owned()));
    }

    pub(crate) fn mobile_unsent(&self, id: i64, device: &str) -> Option<Value> {
        let key = (id, device.to_owned());
        self.mobile.outcomes.unsent.get(&key).cloned()
    }

    /// The stop of `cloud` failed after the device was told that it stops.
    pub(crate) fn mobile_note_stop_error(&mut self, cloud: &CloudRef, error: &str) {
        let error = json!(sanitize_startup_error(error));
        self.mobile.outcomes.stops.put(cloud.key(), error);
    }

    /// A new stop or a resume of `cloud`: what became of the last stop is history.
    pub(crate) fn mobile_forget_stop_error(&mut self, cloud: &CloudRef) {
        self.mobile.outcomes.stops.forget(&cloud.key());
    }

    /// Adds `stopError` to the instances of a `cloud.instances` reply whose last stop failed. One
    /// that is stopped by now (the user did it on the computer) has nothing to tell any more.
    pub(crate) fn mobile_add_stop_errors(&mut self, reply: &mut Value) {
        use monocode_core::cloud_sessions::CloudBackendKind;
        for item in reply["instances"].as_array_mut().into_iter().flatten() {
            let kind = [
                CloudBackendKind::Codespaces,
                CloudBackendKind::DockerSandbox,
            ]
            .into_iter()
            .find(|kind| item["kind"] == kind.api_name());
            let (Some(kind), Some(name)) = (kind, item["instance"].as_str()) else {
                continue;
            };
            let key = CloudRef {
                kind,
                name: name.to_owned(),
            }
            .key();
            if item["state"] == "stopped" {
                self.mobile.outcomes.stops.forget(&key);
            } else if let Some(error) = self.mobile.outcomes.stops.get(&key) {
                item["stopError"] = error.clone();
            }
        }
    }
}
