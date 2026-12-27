//! The shell side of cloud auto reconnect (the policy is `monocode_core::cloud_sessions::
//! auto_reconnect`, which also says how a user stop, an external stop and a network loss are
//! told apart).
//!
//! One coordinator for the whole window, keyed by instance (`CloudRef::key`), so several
//! sessions on one sandbox or codespace share one reconnect and one schedule. A conversation
//! that fails to reach its Host emits `CloudLinkLost`; the shell starts an entry for the
//! instance (unless the session is archived, or the instance is known gone). A one-second clock
//! then, for each entry that is due and has a network path: reads the instance state
//! read-only on a worker (`gh` or `sbx`, never a wake) and acts on [`decide`]:
//!
//! * Running: one of the instance's open sessions runs `reconnect_cloud_auto`, the Reconnect
//!   button's path but connect-only (a stopped instance is never started, even if it stopped
//!   after the look). A pending command that needs confirmation is never re-sent: the view's
//!   `pending` logic is untouched.
//! * Stopped without a user stop: the stopped banner with Resume; nothing wakes it.
//! * Stopped by the user, or gone: nothing, and the entry rests.
//! * Unknown or changing: back off (2, 5, 10, 30 s, then every 60 s).
//! * Online for 30 minutes without success: give up, the red error and the Reconnect button
//!   stay. Offline time never counts and offline never gives up.
//!
//! A network-up event or a system wake retries at once. While an entry works, its views show a
//! neutral status line ([`AutoReconnect`]) instead of the red error.
use super::*;
use crate::conversation::AutoReconnect;
use crate::network_monitor::{NetworkMonitor, WakeWatch};
use monocode_core::cloud_sessions::{
    CloudRef, CloudState,
    auto_reconnect::{Action, InstanceState, Tracker, decide, probe},
};
use std::time::{Duration, Instant, SystemTime};

/// How long a stop waits for a cancelled automatic reconnect to end.
const RECONNECT_END_LIMIT: Duration = Duration::from_secs(30);
const RECONNECT_END_POLL: Duration = Duration::from_millis(100);

/// A rested entry (user stop, gone, shown as stopped) may start over after this long, so an
/// instance brought back by another route is watched again. A given-up entry stays until a
/// reconnect succeeds.
const REST_SECS: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Waiting for the schedule (or the network).
    Waiting,
    /// A read-only look at the backend is running on a worker.
    Probing,
    /// This session's `reconnect_cloud` is running.
    Reconnecting(i64),
    /// Nothing more to do until `REST_SECS` pass (since this time).
    Rest(u64),
    /// Gave up: the manual Reconnect button is all that is left.
    GaveUp,
}

struct Entry {
    tracker: Tracker,
    phase: Phase,
}

/// What the coordinator keeps on the shell.
pub(super) struct State {
    epoch: Instant,
    pub(super) network: NetworkMonitor,
    seen_ups: u64,
    wake: WakeWatch,
    entries: HashMap<String, Entry>,
}

impl State {
    pub(super) fn new() -> Self {
        let network = NetworkMonitor::shared();
        Self {
            epoch: Instant::now(),
            seen_ups: network.up_count(),
            network,
            wake: WakeWatch::new(),
            entries: HashMap::new(),
        }
    }
    #[cfg(test)]
    pub(super) fn entries_for_test(&self) -> Vec<&String> {
        self.entries.keys().collect()
    }
    #[cfg(test)]
    pub(super) fn with_network(network: NetworkMonitor) -> Self {
        Self {
            epoch: Instant::now(),
            seen_ups: network.up_count(),
            network,
            wake: WakeWatch::new(),
            entries: HashMap::new(),
        }
    }
}

/// The one-second clock. Tests drive the same steps by hand with their own `now`.
pub(super) fn clock(cx: &mut Context<Shell>) -> gpui::Task<()> {
    if cfg!(test) {
        return gpui::Task::ready(());
    }
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if this
                .update(cx, |this, cx| this.auto_reconnect_tick(cx))
                .is_err()
            {
                break;
            }
        }
    })
}

impl Shell {
    fn auto_reconnect_now(&self) -> u64 {
        self.auto_reconnect.epoch.elapsed().as_secs()
    }

    /// The open, unarchived session of the instance `key` that should run its reconnect.
    fn auto_reconnect_view(&self, key: &str) -> Option<(i64, Entity<Conversation>)> {
        let mut ids: Vec<i64> = self
            .sessions
            .keys()
            .copied()
            .filter(|id| {
                self.cloud_marks
                    .get(id)
                    .is_some_and(|mark| mark.key() == key)
                    && self.session_summaries.get(id).is_some_and(|s| !s.archived)
            })
            .collect();
        ids.sort_unstable();
        ids.first().map(|id| (*id, self.sessions[id].clone()))
    }

    /// The instance is being stopped, deleted, archived or moved by the app now (the same test
    /// the mobile actions use): nothing may reconnect or resume it meanwhile.
    fn auto_reconnect_busy(&self, key: &str) -> bool {
        self.cloud_marks
            .values()
            .find(|mark| mark.key() == key)
            .is_some_and(|mark| self.mobile_instance_busy(&mark.cloud()))
    }

    /// Once a second: the clocks and the network, then the due entries.
    pub(super) fn auto_reconnect_tick(&mut self, cx: &mut Context<Self>) {
        let woke = self
            .auto_reconnect
            .wake
            .woke(Instant::now(), SystemTime::now());
        let ups = self.auto_reconnect.network.up_count();
        let came_up = ups != self.auto_reconnect.seen_ups;
        self.auto_reconnect.seen_ups = ups;
        if self.auto_reconnect.entries.is_empty() {
            return;
        }
        let (now, up) = (
            self.auto_reconnect_now(),
            self.auto_reconnect.network.is_up(),
        );
        let due = self.auto_reconnect_step(now, up, came_up || woke, cx);
        self.auto_reconnect_probe(due, cx);
    }

    /// A conversation could not reach its Host.
    pub(super) fn auto_reconnect_lost(&mut self, id: i64, error: &str, cx: &mut Context<Self>) {
        let Some(mark) = self.cloud_marks.get(&id) else {
            return;
        };
        let key = mark.key();
        if self.session_summaries.get(&id).is_none_or(|s| s.archived)
            || monocode_core::cloud_sessions::docker_start::is_sandbox_unrecoverable(error)
            || self.auto_reconnect_busy(&key)
        {
            return;
        }
        let (now, up) = (
            self.auto_reconnect_now(),
            self.auto_reconnect.network.is_up(),
        );
        // A connect-only attempt found the instance stopped from outside: the banner, no retry.
        if error == monocode_core::cloud_sessions::auto_reconnect::NOT_RUNNING {
            self.auto_reconnect_show_stopped(&key, now, cx);
            return;
        }
        match self.auto_reconnect.entries.get_mut(&key) {
            // Another session's poll failing while one reconnect runs changes nothing.
            Some(entry) => match entry.phase {
                Phase::Reconnecting(sid)
                    if !self
                        .sessions
                        .get(&sid)
                        .is_some_and(|view| view.read(cx).cloud_reconnect_running()) =>
                {
                    entry.phase = Phase::Waiting;
                }
                Phase::Rest(at) if now.saturating_sub(at) >= REST_SECS => {
                    *entry = Entry {
                        tracker: Tracker::new(now, up),
                        phase: Phase::Waiting,
                    };
                }
                _ => {}
            },
            None => {
                self.auto_reconnect.entries.insert(
                    key,
                    Entry {
                        tracker: Tracker::new(now, up),
                        phase: Phase::Waiting,
                    },
                );
            }
        }
        // The one-second clock picks the entry up; the status shows at once.
        self.auto_reconnect_sync(cx);
    }

    /// A reconnect of session `id`'s instance succeeded (by any route). The entry stays, with
    /// its schedule and online clock: if the reload right after fails again, the backoff and
    /// the 30 minute cap go on instead of starting over. zptah brought the instance back, so a
    /// user stop is history, and the other open sessions of it reload.
    pub(super) fn auto_reconnect_resumed(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(mark) = self.cloud_marks.get(&id) else {
            return;
        };
        let (cloud, key) = (mark.cloud(), mark.key());
        if let Ok(store) = locked(&self.store) {
            let _ =
                monocode_core::cloud_sessions::auto_reconnect::clear_user_stopped(&store, &cloud);
        }
        let siblings: Vec<_> = self
            .sessions
            .iter()
            .filter(|(other, _)| {
                **other != id
                    && self
                        .cloud_marks
                        .get(other)
                        .is_some_and(|mark| mark.key() == key)
            })
            .map(|(_, view)| view.clone())
            .collect();
        for view in siblings {
            view.update(cx, |view, cx| view.reload_after_reconnect(cx));
        }
        self.auto_reconnect_sync(cx);
    }

    /// A refresh of session `id`'s instance succeeded: it answers, so the auto reconnect for it
    /// is over (a given-up entry included).
    pub(super) fn auto_reconnect_online(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(mark) = self.cloud_marks.get(&id) else {
            return;
        };
        if self.auto_reconnect.entries.remove(&mark.key()).is_some() {
            self.auto_reconnect_sync(cx);
        }
    }

    /// The user cancelled a reconnect of session `id`'s instance: no more by itself until it
    /// answers again (or the user reconnects).
    pub(super) fn auto_reconnect_cancelled(&mut self, id: i64, cx: &mut Context<Self>) {
        let Some(mark) = self.cloud_marks.get(&id) else {
            return;
        };
        if let Some(entry) = self.auto_reconnect.entries.get_mut(&mark.key()) {
            entry.phase = Phase::GaveUp;
            self.auto_reconnect_sync(cx);
        }
    }

    /// Ends the automatic reconnects to `cloud` before it is stopped: a step of one that began
    /// while the instance ran could start it again after the stop. `None` when none ran, else the
    /// task is done once they
    /// have ended, or after [`RECONNECT_END_LIMIT`]: an instance that keeps running costs money.
    /// The entry goes too, so a link that is still down after a failed stop starts a new one.
    pub(crate) fn end_auto_reconnects(
        &mut self,
        cloud: &CloudRef,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Task<()>> {
        let views: Vec<_> = self
            .cloud_marks
            .iter()
            .filter(|(_, mark)| mark.cloud() == *cloud)
            .filter_map(|(id, _)| self.sessions.get(id).cloned())
            .collect();
        let mut ending = vec![];
        for view in views {
            if view.update(cx, |view, cx| view.cancel_auto_reconnect(cx)) {
                ending.push(view);
            }
        }
        if self.auto_reconnect.entries.remove(&cloud.key()).is_some() {
            self.auto_reconnect_sync(cx);
        }
        if ending.is_empty() {
            return None;
        }
        Some(cx.spawn(async move |_, cx| {
            let rounds = RECONNECT_END_LIMIT.as_millis() / RECONNECT_END_POLL.as_millis();
            for _ in 0..rounds {
                let running = cx.update(|cx| {
                    ending
                        .iter()
                        .any(|view| view.read(cx).auto_reconnect_running())
                });
                if !running {
                    return;
                }
                cx.background_executor().timer(RECONNECT_END_POLL).await;
            }
        }))
    }

    /// Advances every entry to `now`: network changes, ended reconnects, rested entries,
    /// archived sessions, busy instances. Returns the instances to look at now. Starts nothing.
    pub(super) fn auto_reconnect_step(
        &mut self,
        now: u64,
        up: bool,
        retry_now: bool,
        cx: &mut Context<Self>,
    ) -> Vec<CloudRef> {
        let keys: Vec<String> = self.auto_reconnect.entries.keys().cloned().collect();
        let mut due = vec![];
        for key in keys {
            // Every session of the instance was archived or closed, or the app is stopping,
            // deleting or archiving it: nothing to reconnect, whatever the phase.
            if self.auto_reconnect_view(&key).is_none() || self.auto_reconnect_busy(&key) {
                self.auto_reconnect.entries.remove(&key);
                continue;
            }
            let reconnect_over = match self.auto_reconnect.entries.get(&key).map(|e| e.phase) {
                Some(Phase::Reconnecting(sid)) => !self
                    .sessions
                    .get(&sid)
                    .is_some_and(|view| view.read(cx).cloud_reconnect_running()),
                _ => false,
            };
            let Some(entry) = self.auto_reconnect.entries.get_mut(&key) else {
                continue;
            };
            if reconnect_over {
                entry.phase = Phase::Waiting;
            }
            match entry.phase {
                Phase::Rest(at) if now.saturating_sub(at) >= REST_SECS => {
                    self.auto_reconnect.entries.remove(&key);
                    continue;
                }
                Phase::Rest(_) | Phase::GaveUp => continue,
                _ => {}
            }
            entry.tracker.network(up, now);
            if retry_now {
                entry.tracker.retry_now(now);
            }
            if entry.phase == Phase::Waiting && up && entry.tracker.due(now) {
                entry.phase = Phase::Probing;
                if let Some(mark) = self.cloud_marks.values().find(|m| m.key() == key) {
                    due.push(mark.cloud());
                }
            }
        }
        self.auto_reconnect_sync(cx);
        due
    }

    /// Looks at each due instance on a worker (read-only), then applies the answer.
    fn auto_reconnect_probe(&mut self, clouds: Vec<CloudRef>, cx: &mut Context<Self>) {
        for cloud in clouds {
            let service = self.cloud.clone();
            let asked = cloud.clone();
            let work = cx
                .background_executor()
                .spawn(async move { probe(&service, &asked) });
            cx.spawn(async move |this, cx| {
                let (state, user_stopped) = work.await;
                let _ = this.update(cx, |this, cx| {
                    let now = this.auto_reconnect_now();
                    this.auto_reconnect_apply(&cloud, state, user_stopped, now, cx);
                });
            })
            .detach();
        }
    }

    /// The instance was found stopped from outside: the stopped banner on every open session of
    /// it, and the entry rests. Never wakes anything.
    fn auto_reconnect_show_stopped(&mut self, key: &str, now: u64, cx: &mut Context<Self>) {
        self.auto_reconnect.entries.insert(
            key.to_owned(),
            Entry {
                tracker: Tracker::new(now, true),
                phase: Phase::Rest(now),
            },
        );
        self.cloud_states
            .insert(key.to_owned(), CloudState::Stopped);
        let sessions: Vec<_> = self
            .sessions
            .iter()
            .filter(|(id, _)| self.cloud_marks.get(id).is_some_and(|m| m.key() == key))
            .map(|(_, view)| view.clone())
            .collect();
        for view in sessions {
            view.update(cx, |view, cx| view.show_cloud_stopped(cx));
        }
        self.sync_cloud_stopped(cx);
        self.invalidate_chrome(cx);
        self.auto_reconnect_sync(cx);
    }

    /// Acts on what the look at `cloud` found, through [`decide`].
    pub(super) fn auto_reconnect_apply(
        &mut self,
        cloud: &CloudRef,
        state: InstanceState,
        user_stopped: bool,
        now: u64,
        cx: &mut Context<Self>,
    ) {
        let key = cloud.key();
        // A stop, delete or archive started while the look ran: whatever it read is stale.
        if self.auto_reconnect_busy(&key) {
            self.auto_reconnect.entries.remove(&key);
            self.auto_reconnect_sync(cx);
            return;
        }
        let up = self.auto_reconnect.network.is_up();
        let view = self.auto_reconnect_view(&key);
        let Some(entry) = self.auto_reconnect.entries.get_mut(&key) else {
            return;
        };
        if entry.phase != Phase::Probing {
            return;
        }
        let facts = entry.tracker.facts(state, user_stopped, up, now);
        match decide(&facts) {
            Action::Reconnect => {
                // One reconnect per instance: the first open session runs it. A send or the
                // Reconnect button already running one (`waking`) is left alone.
                let started = view.and_then(|(sid, view)| {
                    let running = view.read(cx).cloud_reconnect_running();
                    (!running && view.update(cx, |view, cx| view.reconnect_cloud_auto(cx)))
                        .then_some(sid)
                });
                entry.tracker.attempted(now);
                entry.phase = started.map_or(Phase::Waiting, Phase::Reconnecting);
            }
            Action::Wait(_) => {
                // Offline in the meantime is not a failed attempt: the network event retries.
                if up {
                    entry.tracker.attempted(now);
                }
                entry.phase = Phase::Waiting;
            }
            Action::ShowStopped => self.auto_reconnect_show_stopped(&key, now, cx),
            Action::GiveUp => entry.phase = Phase::GaveUp,
            Action::Nothing => entry.phase = Phase::Rest(now),
        }
        self.auto_reconnect_sync(cx);
    }

    /// Tells every open session what its instance's auto reconnect is doing.
    pub(super) fn auto_reconnect_sync(&mut self, cx: &mut Context<Self>) {
        let up = self.auto_reconnect.network.is_up();
        for (id, view) in &self.sessions {
            let status = self
                .cloud_marks
                .get(id)
                .and_then(|mark| self.auto_reconnect.entries.get(&mark.key()))
                .and_then(|entry| match entry.phase {
                    Phase::Rest(_) | Phase::GaveUp => None,
                    _ if !up => Some(AutoReconnect::Offline),
                    Phase::Reconnecting(_) => Some(AutoReconnect::Reconnecting {
                        attempt: entry.tracker.attempts().max(1),
                    }),
                    _ => Some(AutoReconnect::Waiting {
                        attempt: entry.tracker.attempts() + 1,
                    }),
                });
            view.update(cx, |view, cx| view.set_auto_reconnect(status, cx));
        }
    }
}
