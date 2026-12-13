use super::controller::{tab_open_serialized, Controller, TAB_OPEN};
use super::runner::{LineStream, Output, RunFailure, Runner};
use super::tests::{call, no_limits, upstream_of, FakePlatform, FakeRunner, Rig, PROFILE};
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[test]
fn two_tab_opens_never_overlap() {
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();

    let first_log = log.clone();
    let first = std::thread::spawn(move || {
        tab_open_serialized(|| {
            // The process-wide lock is held for the whole open.
            assert!(TAB_OPEN.try_lock().is_err());
            first_log.lock().unwrap().push("first-in");
            entered_tx.send(()).unwrap();
            release_rx.recv().unwrap();
            first_log.lock().unwrap().push("first-out");
        })
    });
    entered_rx.recv().unwrap();

    let second_log = log.clone();
    let (second_started_tx, second_started_rx) = mpsc::channel();
    let second = std::thread::spawn(move || {
        second_started_tx.send(()).unwrap();
        tab_open_serialized(|| second_log.lock().unwrap().push("second-in"))
    });
    second_started_rx.recv().unwrap();

    release_tx.send(()).unwrap();
    first.join().unwrap();
    second.join().unwrap();
    assert_eq!(*log.lock().unwrap(), ["first-in", "first-out", "second-in"]);
}

/// Counts the `tabs open` commands that reach the fake, blocks the first one and records how many
/// were inside `tabs open` at once.
struct GatedRunner {
    inner: Arc<FakeRunner>,
    opens: AtomicUsize,
    in_flight: AtomicUsize,
    max_overlap: AtomicUsize,
    entered: Mutex<mpsc::Sender<()>>,
    release: Mutex<mpsc::Receiver<()>>,
}
impl Runner for GatedRunner {
    fn run(&self, args: &[String], timeout: Duration) -> Result<Output, RunFailure> {
        let is_open = args.first().map(String::as_str) == Some("tabs")
            && args.get(1).map(String::as_str) == Some("open");
        if is_open {
            let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_overlap.fetch_max(now, Ordering::SeqCst);
            if self.opens.fetch_add(1, Ordering::SeqCst) == 0 {
                self.entered.lock().unwrap().send(()).unwrap();
                self.release.lock().unwrap().recv().unwrap();
            }
        }
        let result = self.inner.run(args, timeout);
        if is_open {
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
        }
        result
    }
    fn watch(&self, args: &[String]) -> Result<Box<dyn LineStream>, RunFailure> {
        self.inner.watch(args)
    }
    fn executable(&self) -> Option<PathBuf> {
        self.inner.executable()
    }
}

#[test]
fn browser_open_of_two_monos_reaches_ardia_one_tab_open_at_a_time() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let fake = FakeRunner::new(false);
    let gated = Arc::new(GatedRunner {
        inner: fake.clone(),
        opens: AtomicUsize::new(0),
        in_flight: AtomicUsize::new(0),
        max_overlap: AtomicUsize::new(0),
        entered: Mutex::new(entered_tx),
        release: Mutex::new(release_rx),
    });
    let platform = FakePlatform::new(&fake);
    let clock = Arc::new(AtomicU64::new(1_000_000));
    let tick = clock.clone();
    let controller = Controller::new(
        gated.clone(),
        platform.clone(),
        Arc::new(move || tick.load(Ordering::SeqCst)),
        Duration::from_millis(60),
        Duration::from_millis(2),
    );
    controller.ensure_live(PROFILE).unwrap();
    let rig = Rig {
        runner: fake,
        platform,
        controller,
        clock,
    };

    let first_up = upstream_of(&rig, "mono-a", no_limits(), None);
    let second_up = upstream_of(&rig, "mono-b", no_limits(), None);
    let first = std::thread::spawn(move || {
        call(
            &first_up,
            "browser_open",
            json!({"url": "https://example.com"}),
        )
    });
    // The first open is inside Ardia's `tabs open`, blocked.
    entered_rx.recv().unwrap();
    assert_eq!(gated.opens.load(Ordering::SeqCst), 1);

    let (about_tx, about_rx) = mpsc::channel();
    let second = std::thread::spawn(move || {
        about_tx.send(()).unwrap();
        call(
            &second_up,
            "browser_open",
            json!({"url": "https://example.org"}),
        )
    });
    about_rx.recv().unwrap();
    // The second thread is about to open (or waiting on the lock): it must not reach Ardia yet.
    // Without `TAB_OPEN` it reaches `tabs open` at once and `max_overlap` becomes 2, so spin
    // (bounded, no sleep) until that shows. With the lock the loop just ends and nothing changed.
    for _ in 0..100_000 {
        if gated.max_overlap.load(Ordering::SeqCst) > 1 {
            break;
        }
        std::thread::yield_now();
    }
    assert_eq!(gated.opens.load(Ordering::SeqCst), 1);

    release_tx.send(()).unwrap();
    let (error, text) = first.join().unwrap();
    assert!(!error, "{text}");
    let (error, text) = second.join().unwrap();
    assert!(!error, "{text}");
    assert_eq!(gated.opens.load(Ordering::SeqCst), 2);
    assert_eq!(
        gated.max_overlap.load(Ordering::SeqCst),
        1,
        "two tab opens were inside Ardia at once"
    );
}
