use super::controller::{tab_open_serialized, TAB_OPEN};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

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
