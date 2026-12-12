//! Process-wide update queue for a Mono's state files (spec section 8).
//!
//! Every Mono id has one FIFO queue and one worker thread. A job is a closure over the Mono's
//! files; jobs of one Mono run strictly in arrival order, jobs of different Monos run in
//! parallel. The caller gets a receiver ([`submit`]) or blocks for the result ([`run`]).
//!
//! A job that panics yields an error result and the next job still runs. A job running on a
//! Mono's worker that submits to the same Mono's queue again runs the inner job inline, so a
//! queued entry point may call another queued entry point without deadlocking.

use std::any::Any;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};

type Job = Box<dyn FnOnce() + Send + 'static>;

#[derive(Default)]
struct Queue {
    state: Mutex<QueueState>,
}

#[derive(Default)]
struct QueueState {
    jobs: VecDeque<Job>,
    running: bool,
}

fn registry() -> &'static Mutex<HashMap<String, Arc<Queue>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, Arc<Queue>>>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

thread_local! {
    /// The Mono whose worker this thread is, while it runs a job.
    static ON_WORKER: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn on_worker_of(mono: &str) -> bool {
    ON_WORKER.with(|slot| slot.borrow().as_deref() == Some(mono))
}

/// Debug check: a job running on Mono A's worker must not submit to Mono B's queue. Two such
/// jobs nesting each other's queues in opposite directions would wait on each other forever.
fn debug_assert_not_nested_in_other_mono(mono: &str) {
    ON_WORKER.with(|slot| {
        if let Some(current) = slot.borrow().as_deref() {
            debug_assert!(
                current == mono,
                "a job of Mono {current} must not use the update queue of Mono {mono}"
            );
        }
    });
}

fn panic_text(payload: Box<dyn Any + Send>) -> String {
    let detail = payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".into());
    format!("Mono update failed: {detail}")
}

fn queue_for(mono: &str) -> Arc<Queue> {
    let mut map = registry().lock().unwrap_or_else(|e| e.into_inner());
    map.entry(mono.to_string()).or_default().clone()
}

fn enqueue(mono: &str, job: Job) {
    let queue = queue_for(mono);
    let start = {
        let mut state = queue.state.lock().unwrap_or_else(|e| e.into_inner());
        state.jobs.push_back(job);
        !std::mem::replace(&mut state.running, true)
    };
    if !start {
        return;
    }
    let mono = mono.to_string();
    let worker_queue = queue.clone();
    let spawned = std::thread::Builder::new()
        .name(format!("mono-update-{mono}"))
        .spawn(move || worker(&mono, &worker_queue));
    if spawned.is_err() {
        // No thread to run on: drop the queued jobs so their callers see a closed channel.
        let mut state = queue.state.lock().unwrap_or_else(|e| e.into_inner());
        state.jobs.clear();
        state.running = false;
    }
}

fn worker(mono: &str, queue: &Queue) {
    ON_WORKER.with(|slot| *slot.borrow_mut() = Some(mono.to_string()));
    loop {
        let job = {
            let mut state = queue.state.lock().unwrap_or_else(|e| e.into_inner());
            match state.jobs.pop_front() {
                Some(job) => job,
                None => {
                    state.running = false;
                    break;
                }
            }
        };
        // The job wrapper catches panics itself; this guards the worker anyway.
        let _ = catch_unwind(AssertUnwindSafe(job));
    }
    ON_WORKER.with(|slot| *slot.borrow_mut() = None);
}

/// Queues `job` behind the earlier jobs of `mono` and returns the receiver of its result.
/// A panic in the job arrives as `Err`. Called from the Mono's own worker, the job runs
/// inline and its result is already waiting in the receiver.
///
/// A job must not nest another Mono's queue (`submit` or `run` for a different Mono from
/// inside a job): two Monos doing that in opposite directions deadlock. Debug builds assert
/// it. A job must also not be submitted by a caller that holds `files::FILES_LOCK`, because
/// the job takes that lock itself (not checkable here: a `Mutex` does not know its owner).
pub fn submit<T: Send + 'static>(
    mono: &str,
    job: impl FnOnce() -> T + Send + 'static,
) -> Receiver<Result<T, String>> {
    debug_assert_not_nested_in_other_mono(mono);
    let (tx, rx) = channel();
    let wrapped = move || {
        let result = catch_unwind(AssertUnwindSafe(job)).map_err(panic_text);
        let _ = tx.send(result);
    };
    if on_worker_of(mono) {
        wrapped();
    } else {
        enqueue(mono, Box::new(wrapped));
    }
    rx
}

/// Runs `job` in the queue of `mono` and blocks until it finished. The closure may borrow
/// from the caller. Called from the Mono's own worker, it runs inline.
///
/// The same rules as [`submit`] apply: no nesting of another Mono's queue inside the job, and
/// no caller holding `files::FILES_LOCK`.
pub fn run<T: Send>(mono: &str, job: impl FnOnce() -> T + Send) -> Result<T, String> {
    debug_assert_not_nested_in_other_mono(mono);
    if on_worker_of(mono) {
        return catch_unwind(AssertUnwindSafe(job)).map_err(panic_text);
    }
    let (tx, rx) = channel();
    let wrapped = move || {
        let result = catch_unwind(AssertUnwindSafe(job)).map_err(panic_text);
        let _ = tx.send(result);
    };
    let boxed: Box<dyn FnOnce() + Send + '_> = Box::new(wrapped);
    // SAFETY: this function does not return before the job finished or was dropped: the
    // worker sends on `tx` only after the job ran, and `rx.recv()` returns only after that
    // send or after `tx` (owned by the boxed job) was dropped. Either way no borrow captured
    // by the job outlives this call.
    let boxed: Job = unsafe { std::mem::transmute(boxed) };
    enqueue(mono, boxed);
    rx.recv()
        .map_err(|_| "Mono update queue stopped".to_string())?
}

#[cfg(test)]
#[path = "update_queue_tests.rs"]
mod tests;
