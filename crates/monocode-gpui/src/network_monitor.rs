//! Whether the machine has a network path, for the cloud auto reconnect.
//!
//! On macOS this is the Network framework's `nw_path_monitor` (a C API, called through
//! `extern "C"` and a `block2` block, no extra dependency): the handler runs on its own dispatch
//! queue and only stores a flag and bumps a counter, which the shell's one-second clock reads.
//! Elsewhere there is no event source: the network is assumed up and the reconnect schedule's
//! own backoff does the retrying.
//!
//! A system wake is not observed directly. The shell clock compares the wall clock with the
//! monotonic one (see [`WakeWatch`]); on macOS the path monitor also fires when a wake brings
//! the network back.
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant, SystemTime};

/// A shared view of the network state. Cheap to clone and read.
#[derive(Clone)]
pub(crate) struct NetworkMonitor {
    up: Arc<AtomicBool>,
    /// Bumped on every change to up.
    ups: Arc<AtomicU64>,
}

impl NetworkMonitor {
    /// The process-wide monitor, started once (macOS) or an always-up stand-in. Tests get a
    /// fixed always-up one; they pass their own through `State::with_network`.
    pub(crate) fn shared() -> Self {
        static SHARED: std::sync::OnceLock<NetworkMonitor> = std::sync::OnceLock::new();
        SHARED
            .get_or_init(|| {
                let monitor = Self::fixed(true);
                #[cfg(all(target_os = "macos", not(test)))]
                macos::watch(monitor.clone());
                monitor
            })
            .clone()
    }
    /// A monitor that never changes by itself: the platforms without an event source, and
    /// tests (which flip it with [`Self::set`]).
    pub(crate) fn fixed(up: bool) -> Self {
        Self {
            up: Arc::new(AtomicBool::new(up)),
            ups: Arc::new(AtomicU64::new(0)),
        }
    }
    pub(crate) fn is_up(&self) -> bool {
        self.up.load(Ordering::SeqCst)
    }
    /// How many times the network came back up.
    pub(crate) fn up_count(&self) -> u64 {
        self.ups.load(Ordering::SeqCst)
    }
    #[cfg(test)]
    pub(crate) fn set(&self, up: bool) {
        if !self.up.swap(up, Ordering::SeqCst) && up {
            self.ups.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Detects that the machine slept: the monotonic clock does not run during sleep on macOS and
/// Linux while the wall clock does, so a wall step much larger than the monotonic one between
/// two ticks is a wake. Both clocks are passed in so tests need no sleeping.
pub(crate) struct WakeWatch {
    last: Option<(Instant, SystemTime)>,
}

/// A wall step this much longer than the monotonic one counts as a sleep.
const WAKE_SLACK: Duration = Duration::from_secs(10);

impl WakeWatch {
    pub(crate) fn new() -> Self {
        Self { last: None }
    }
    /// Whether the machine slept since the previous call.
    pub(crate) fn woke(&mut self, mono: Instant, wall: SystemTime) -> bool {
        let slept = self.last.is_some_and(|(last_mono, last_wall)| {
            let mono_step = mono.saturating_duration_since(last_mono);
            let wall_step = wall.duration_since(last_wall).unwrap_or_default();
            wall_step > mono_step + WAKE_SLACK
        });
        self.last = Some((mono, wall));
        slept
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod macos {
    use super::NetworkMonitor;
    use block2::{Block, RcBlock};
    use std::ffi::{c_char, c_void};
    use std::sync::atomic::Ordering;

    /// `nw_path_status_satisfied`.
    const PATH_SATISFIED: i32 = 1;

    #[link(name = "Network", kind = "framework")]
    unsafe extern "C" {
        fn nw_path_monitor_create() -> *mut c_void;
        fn nw_path_monitor_set_update_handler(
            monitor: *mut c_void,
            handler: *const Block<dyn Fn(*mut c_void)>,
        );
        fn nw_path_monitor_set_queue(monitor: *mut c_void, queue: *mut c_void);
        fn nw_path_monitor_start(monitor: *mut c_void);
        fn nw_path_get_status(path: *mut c_void) -> i32;
    }
    unsafe extern "C" {
        fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> *mut c_void;
    }

    /// Starts the monitor for the life of the process (the app never stops watching).
    pub(super) fn watch(monitor: NetworkMonitor) {
        let handler = RcBlock::new(move |path: *mut c_void| {
            // SAFETY: the framework passes a live `nw_path_t` for the duration of the call.
            let status = unsafe { nw_path_get_status(path) };
            let up = status == PATH_SATISFIED;
            if !monitor.up.swap(up, Ordering::SeqCst) && up {
                monitor.ups.fetch_add(1, Ordering::SeqCst);
            }
        });
        // SAFETY: plain calls of the documented C API. The framework copies the handler block,
        // retains the queue and the monitor stays alive because it is never cancelled or
        // released here.
        unsafe {
            let queue =
                dispatch_queue_create(c"app.zptah.network-monitor".as_ptr(), std::ptr::null());
            let path_monitor = nw_path_monitor_create();
            if queue.is_null() || path_monitor.is_null() {
                return;
            }
            nw_path_monitor_set_update_handler(path_monitor, &*handler);
            nw_path_monitor_set_queue(path_monitor, queue);
            nw_path_monitor_start(path_monitor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn up_count_counts_only_returns_to_up() {
        let net = NetworkMonitor::fixed(true);
        net.set(true);
        assert_eq!(net.up_count(), 0);
        net.set(false);
        assert!(!net.is_up());
        net.set(true);
        assert_eq!(net.up_count(), 1);
    }

    #[test]
    fn a_wall_clock_jump_without_monotonic_time_is_a_wake() {
        let mut watch = WakeWatch::new();
        let mono = Instant::now();
        let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        assert!(!watch.woke(mono, wall), "the first tick knows nothing");
        let second = Duration::from_secs(1);
        assert!(!watch.woke(mono + second, wall + second));
        // The lid was closed for an hour: the wall clock moved, the monotonic one barely.
        assert!(watch.woke(
            mono + second * 2,
            wall + second * 2 + Duration::from_secs(3600)
        ));
        assert!(!watch.woke(
            mono + second * 3,
            wall + second * 3 + Duration::from_secs(3600)
        ));
    }
}
