//! Reconnecting a cloud session by itself after the machine lost its network.
//!
//! Three situations look alike from the conversation (its poll of the Host fails) and must be
//! told apart:
//!
//! 1. **User stop.** The user stopped the instance from zptah. [`CloudSessions::stop_cloud`], the
//!    one shared stop path, records it ([`set_user_stopped`]) for every caller: the archive and
//!    delete dialog, the footer instance list, the session menu, the app API and Mono
//!    `cloud: "stop"`, and the auto-stop (it acts on the user's own setting). A flag is cleared
//!    when zptah brings the instance back ([`CloudSessions::reconnect_sandbox`], `CloudApi::wake`)
//!    or forgets it (`Store::forget_cloud`). Nothing reconnects a user-stopped instance.
//! 2. **Stopped externally.** The backend says Stopped and the flag is not set (a runtime limit,
//!    the GitHub idle timeout, another tool). The conversation shows its stopped banner with
//!    Resume; waking it would bill, so it never happens by itself.
//! 3. **Network loss.** The poll fails while the instance is running. [`decide`] answers
//!    [`Action::Reconnect`] and the app runs the same reconnect the Reconnect button runs.
//!
//! This module is the policy only, like `auto_stop`: [`decide`] and [`Tracker`] never read a
//! clock (`now` is seconds on any monotonic clock, passed in) and never touch `gh` or `sbx`.
//! [`probe`] is the one read-only look at the backend (it never wakes anything).
use super::{CloudRef, CloudSessions, CloudState};
use crate::store::Store;
use std::time::Duration;

/// Seconds to wait after the 1st, 2nd, ... failed attempt; the last value repeats.
pub const BACKOFF_SECS: [u64; 5] = [2, 5, 10, 30, 60];
/// While the network is up and reconnecting keeps failing, give up after this long and leave
/// the manual Reconnect button with the error. Time with the network down never counts.
pub const GIVE_UP_ONLINE_SECS: u64 = 30 * 60;

/// The error of a connect-only attempt that found the instance not running. The app reads it
/// as "stopped from outside" and shows the stopped banner; nothing was started.
pub const NOT_RUNNING: &str = "The instance is not running, so nothing was reconnected.";

/// The wait after `failures` failed attempts (`0` counts as one).
pub fn backoff(failures: u32) -> u64 {
    let index = (failures.max(1) as usize - 1).min(BACKOFF_SECS.len() - 1);
    BACKOFF_SECS[index]
}

/// What a read-only look at the backend found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstanceState {
    Running,
    Stopped,
    /// Starting or stopping: it will settle on its own.
    Transitioning,
    /// Deleted (or failed for good): the existing gone handling applies.
    Gone,
    /// The lookup failed (offline, tool missing).
    Unknown,
}

/// Everything [`decide`] looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    pub state: InstanceState,
    /// The user stopped this instance from zptah.
    pub user_stopped: bool,
    pub network_up: bool,
    /// Attempts made since the network last came up.
    pub attempts: u32,
    /// Seconds spent with the network up since the connection was lost.
    pub online_secs: u64,
    /// Seconds until the next attempt is due; `0` is due now.
    pub wait_left: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Run the reconnect now.
    Reconnect,
    /// Look again after this long.
    Wait(Duration),
    /// Stopped externally: show the stopped banner with Resume and stop retrying.
    ShowStopped,
    /// Online but failing for [`GIVE_UP_ONLINE_SECS`]: fall back to the Reconnect button.
    GiveUp,
    /// Do nothing and stop retrying (user stop, or the instance is gone).
    Nothing,
}

/// The decision table. Order matters: the user's stop beats everything, then what the backend
/// says, then the network, then the cap, then the schedule.
pub fn decide(f: &Facts) -> Action {
    if f.user_stopped {
        return Action::Nothing;
    }
    match f.state {
        InstanceState::Gone => return Action::Nothing,
        InstanceState::Stopped => return Action::ShowStopped,
        _ => {}
    }
    // Offline: retry forever, without looking (nothing can answer).
    if !f.network_up {
        return Action::Wait(Duration::from_secs(f.wait_left.max(1)));
    }
    if f.online_secs >= GIVE_UP_ONLINE_SECS {
        return Action::GiveUp;
    }
    if f.wait_left > 0 {
        return Action::Wait(Duration::from_secs(f.wait_left));
    }
    match f.state {
        InstanceState::Running => Action::Reconnect,
        _ => Action::Wait(Duration::from_secs(backoff(f.attempts + 1))),
    }
}

/// The schedule of one instance's reconnect. Pure: every method gets `now`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tracker {
    attempts: u32,
    /// When the network was last seen up; `None` while it is down.
    online_since: Option<u64>,
    next_at: u64,
}

impl Tracker {
    /// The connection was lost at `now`; the first look is immediate.
    pub fn new(now: u64, network_up: bool) -> Self {
        Self {
            attempts: 0,
            online_since: network_up.then_some(now),
            next_at: now,
        }
    }
    /// The network went up or down. Coming up resets the backoff and retries at once.
    pub fn network(&mut self, up: bool, now: u64) {
        match (up, self.online_since) {
            (true, None) => {
                self.online_since = Some(now);
                self.attempts = 0;
                self.next_at = now;
            }
            (false, Some(_)) => self.online_since = None,
            _ => {}
        }
    }
    /// A network-up or system-wake event: retry at once from the shortest backoff.
    pub fn retry_now(&mut self, now: u64) {
        self.attempts = 0;
        self.next_at = now;
    }
    /// An attempt (or a look that found nothing usable) was made at `now`.
    pub fn attempted(&mut self, now: u64) {
        self.attempts += 1;
        self.next_at = now + backoff(self.attempts);
    }
    pub fn attempts(&self) -> u32 {
        self.attempts
    }
    pub fn due(&self, now: u64) -> bool {
        now >= self.next_at
    }
    pub fn facts(
        &self,
        state: InstanceState,
        user_stopped: bool,
        network_up: bool,
        now: u64,
    ) -> Facts {
        Facts {
            state,
            user_stopped,
            network_up,
            attempts: self.attempts,
            online_secs: self.online_since.map_or(0, |s| now.saturating_sub(s)),
            wait_left: self.next_at.saturating_sub(now),
        }
    }
}

/// The settings key that records a user stop of `cloud`.
pub fn user_stopped_key(cloud: &CloudRef) -> String {
    format!("user-stopped:{}", cloud.key())
}
/// Whether the user stopped `cloud` from zptah (and it was not brought back since).
pub fn is_user_stopped(store: &Store, cloud: &CloudRef) -> bool {
    store
        .setting(&user_stopped_key(cloud))
        .ok()
        .flatten()
        .is_some()
}
/// Records a user stop. A failure to write is returned: the caller treats it as best effort,
/// because the stop itself already happened.
pub fn set_user_stopped(store: &Store, cloud: &CloudRef) -> Result<(), String> {
    store.save_setting(&user_stopped_key(cloud), "1")
}
/// Forgets the user stop (the instance was brought back or forgotten).
pub fn clear_user_stopped(store: &Store, cloud: &CloudRef) -> Result<(), String> {
    store.delete_setting(&user_stopped_key(cloud))
}

impl CloudSessions {
    /// Whether the user stopped `cloud` from zptah; `false` when the store cannot be read.
    pub fn user_stopped(&self, cloud: &CloudRef) -> bool {
        self.store()
            .map(|store| is_user_stopped(&store, cloud))
            .unwrap_or(false)
    }
    /// Best effort: a flag that could not be cleared only keeps auto reconnect off.
    pub(crate) fn note_user_stopped(&self, cloud: &CloudRef, stopped: bool) {
        if let Ok(store) = self.store() {
            let _ = if stopped {
                set_user_stopped(&store, cloud)
            } else {
                clear_user_stopped(&store, cloud)
            };
        }
    }
}

impl CloudSessions {
    /// [`Self::note_user_stopped`] `false` for the instance of session `id`.
    pub(crate) fn clear_user_stop_of_session(&self, id: i64) {
        let cloud = self.store().ok().and_then(|store| {
            store
                .remote_session(id)
                .ok()
                .flatten()
                .and_then(|session| session.project.cloud())
        });
        if let Some(cloud) = cloud {
            self.note_user_stopped(&cloud, false);
        }
    }
}

/// One fresh, read-only look at `cloud` (`gh` / `sbx` listing, never a wake) and whether the
/// user stopped it. BLOCKS: call it from a worker thread.
pub fn probe(service: &CloudSessions, cloud: &CloudRef) -> (InstanceState, bool) {
    let user_stopped = service.user_stopped(cloud);
    service.invalidate_ref(cloud);
    let Ok(backend) = service.backend(cloud.kind) else {
        return (InstanceState::Unknown, user_stopped);
    };
    let state = match service.cloud_raw_state(cloud) {
        Ok(raw) if backend.is_deleted_state(&raw) => InstanceState::Gone,
        Ok(raw) => match backend.display_state(&raw) {
            CloudState::Available => InstanceState::Running,
            CloudState::Stopped => InstanceState::Stopped,
            CloudState::Starting | CloudState::Stopping => InstanceState::Transitioning,
            CloudState::Unavailable => InstanceState::Gone,
            CloudState::Unknown => InstanceState::Unknown,
        },
        Err(error) if backend.is_missing_error(&error) => {
            service.mark_gone(cloud);
            InstanceState::Gone
        }
        Err(_) => InstanceState::Unknown,
    };
    (state, user_stopped)
}
