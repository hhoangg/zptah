use super::*;
use crate::mono::{files, memory};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;

fn unique(name: &str) -> String {
    format!("queue-{name}-{}", crate::mono::new_id())
}

fn temp_root() -> PathBuf {
    let root = std::env::temp_dir().join(format!("mono-queue-{}", crate::mono::new_id()));
    std::fs::create_dir_all(&root).unwrap();
    root
}

#[test]
fn jobs_from_several_threads_run_in_submission_order() {
    let mono = unique("order");
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();

    let first_log = log.clone();
    let first = submit(&mono, move || {
        first_log.lock().unwrap().push("first-start");
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        first_log.lock().unwrap().push("first-end");
    });
    started_rx.recv().unwrap();

    // Each later job is submitted from its own thread, one after the other.
    let mut receivers = Vec::new();
    for name in ["second", "third"] {
        let (mono, log) = (mono.clone(), log.clone());
        let receiver =
            std::thread::spawn(move || submit(&mono, move || log.lock().unwrap().push(name)))
                .join()
                .unwrap();
        receivers.push(receiver);
    }

    release_tx.send(()).unwrap();
    first.recv().unwrap().unwrap();
    for receiver in receivers {
        receiver.recv().unwrap().unwrap();
    }
    assert_eq!(
        *log.lock().unwrap(),
        ["first-start", "first-end", "second", "third"]
    );
}

#[test]
fn queues_of_different_monos_do_not_wait_for_each_other() {
    let (a, b) = (unique("a"), unique("b"));
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let blocked = submit(&a, move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    started_rx.recv().unwrap();
    // Mono b answers while mono a's job is still blocked.
    assert_eq!(run(&b, || 7).unwrap(), 7);
    release_tx.send(()).unwrap();
    blocked.recv().unwrap().unwrap();
}

#[test]
fn a_panicking_job_does_not_stop_the_next_one() {
    let mono = unique("panic");
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let gate = submit(&mono, move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    started_rx.recv().unwrap();
    // Both are queued behind the blocked job, so the second one provably waits for the panic.
    let panicking = submit(&mono, || -> u32 { panic!("boom") });
    let next = submit(&mono, || 5_u32);
    release_tx.send(()).unwrap();
    gate.recv().unwrap().unwrap();
    let error = panicking.recv().unwrap().unwrap_err();
    assert!(error.contains("boom"), "{error}");
    assert_eq!(next.recv().unwrap().unwrap(), 5);
    assert_eq!(run(&mono, || 6).unwrap(), 6);
}

#[test]
fn a_job_may_call_a_queued_entry_point_of_its_own_mono() {
    let mono = unique("reentrant");
    let inner_mono = mono.clone();
    let value = run(&mono, move || run(&inner_mono, || 3).unwrap() + 1).unwrap();
    assert_eq!(value, 4);
}

/// Submits a job that blocks until released; returns once it runs, so later work queues behind it.
fn block_queue(mono: &str) -> (mpsc::Sender<()>, mpsc::Receiver<Result<(), String>>) {
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel::<()>();
    let gate = submit(mono, move || {
        started_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    started_rx.recv().unwrap();
    (release_tx, gate)
}

/// Number of jobs waiting in the queue of `mono` (not counting the running one).
fn waiting(mono: &str) -> usize {
    let queue = queue_for(mono);
    let state = queue.state.lock().unwrap();
    state.jobs.len()
}

/// Waits until `count` jobs wait in the queue, by yielding. The bound is only a failure guard so
/// a broken queue fails with a message instead of hanging; it is not a timing assumption.
fn wait_for_waiting(mono: &str, count: usize) {
    const GUARD: u64 = 50_000_000;
    for _ in 0..GUARD {
        if waiting(mono) >= count {
            return;
        }
        std::thread::yield_now();
    }
    panic!(
        "queue of {mono} never reached {count} waiting jobs (has {})",
        waiting(mono)
    );
}

#[test]
fn a_stale_soul_hash_queued_behind_another_save_is_a_conflict() {
    let root = temp_root();
    let mono = unique("soul");
    let first = files::save(&root, &mono, None, "SOUL.md", "one", None).unwrap();
    let (release, gate) = block_queue(&mono);
    let (tx_a, rx_a) = mpsc::channel();
    let (tx_b, rx_b) = mpsc::channel();
    // Thread A saves with the current hash, thread B with the same (soon stale) hash. Both
    // wait behind the blocked job; A is queued first.
    let a = {
        let (root, mono, first) = (root.clone(), mono.clone(), first.clone());
        std::thread::spawn(move || {
            tx_a.send(files::save(
                &root,
                &mono,
                None,
                "SOUL.md",
                "two",
                Some(&first),
            ))
            .unwrap()
        })
    };
    wait_for_waiting(&mono, 1);
    let b = {
        let (root, mono, first) = (root.clone(), mono.clone(), first.clone());
        std::thread::spawn(move || {
            tx_b.send(files::save(
                &root,
                &mono,
                None,
                "SOUL.md",
                "three",
                Some(&first),
            ))
            .unwrap()
        })
    };
    wait_for_waiting(&mono, 2);
    // Nothing was written while the queue is blocked.
    let file = files::read(&root, &mono, None, "SOUL.md").unwrap();
    assert_eq!(file.text.as_deref(), Some("one"));
    release.send(()).unwrap();
    gate.recv().unwrap().unwrap();
    a.join().unwrap();
    b.join().unwrap();
    let second = rx_a.recv().unwrap().unwrap();
    assert_eq!(rx_b.recv().unwrap(), Err(files::CONFLICT.to_string()));
    let file = files::read(&root, &mono, None, "SOUL.md").unwrap();
    assert_eq!(file.text.as_deref(), Some("two"));
    assert_eq!(file.hash, second);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn memory_added_from_two_threads_waits_in_the_queue_and_keeps_both_entries_in_order() {
    let root = temp_root();
    let mono = unique("memory");
    memory::edit(&root, &mono, None, |old| Ok(old.to_string())).unwrap();
    let before = memory::read(&root, &mono, None).unwrap();
    let (release, gate) = block_queue(&mono);
    let add = |fact: &'static str| {
        let (root, mono) = (root.clone(), mono.clone());
        std::thread::spawn(move || {
            let entry = memory::entry(fact, "2026-01-01", None).unwrap();
            memory::edit(&root, &mono, None, |old| Ok(memory::add(old, &entry))).unwrap();
        })
    };
    let first = add("alpha fact");
    wait_for_waiting(&mono, 1);
    let second = add("beta fact");
    wait_for_waiting(&mono, 2);
    // Both adds are submitted and neither ran: the file is unchanged until the release.
    let during = memory::read(&root, &mono, None).unwrap();
    assert_eq!(during.text, before.text);
    release.send(()).unwrap();
    gate.recv().unwrap().unwrap();
    first.join().unwrap();
    second.join().unwrap();
    let text = memory::read(&root, &mono, None).unwrap().text.unwrap();
    let alpha = text.find("alpha fact").expect(&text);
    let beta = text.find("beta fact").expect(&text);
    assert!(alpha < beta, "first in, first written: {text}");
    std::fs::remove_dir_all(root).unwrap();
}
