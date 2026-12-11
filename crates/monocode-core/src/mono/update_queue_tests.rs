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

#[test]
fn a_stale_soul_hash_is_a_conflict_and_leaves_the_file_unchanged() {
    let root = temp_root();
    let mono = unique("soul");
    let first = files::save(&root, &mono, None, "SOUL.md", "one", None).unwrap();
    // Another thread saves; the first thread still holds the old hash.
    let second = files::save(&root, &mono, None, "SOUL.md", "two", Some(&first)).unwrap();
    let stale = files::save(&root, &mono, None, "SOUL.md", "three", Some(&first));
    assert_eq!(stale, Err(files::CONFLICT.to_string()));
    let file = files::read(&root, &mono, None, "SOUL.md").unwrap();
    assert_eq!(file.text.as_deref(), Some("two"));
    assert_eq!(file.hash, second);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn memory_added_from_two_threads_keeps_both_entries() {
    let root = temp_root();
    let mono = unique("memory");
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let handles: Vec<_> = ["alpha fact", "beta fact"]
        .into_iter()
        .map(|fact| {
            let (root, mono, barrier) = (root.clone(), mono.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                let entry = memory::entry(fact, "2026-01-01", None).unwrap();
                memory::edit(&root, &mono, None, |old| Ok(memory::add(old, &entry))).unwrap();
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    let text = memory::read(&root, &mono, None).unwrap().text.unwrap();
    assert!(text.contains("alpha fact"), "{text}");
    assert!(text.contains("beta fact"), "{text}");
    std::fs::remove_dir_all(root).unwrap();
}
