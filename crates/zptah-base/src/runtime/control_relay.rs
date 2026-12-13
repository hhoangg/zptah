//! Keeps the controls of one turn (approval and question answers, follow-ups) alive across the
//! attempts of its provider run. A provider run takes its receiver and drops it when it ends, so
//! a turn that is run a second time (a resume that failed, spec 6.2) would otherwise run without
//! controls: every approval auto-denied and no follow-up accepted. Only a turn that can be retried
//! gets a relay; any other passes its controls to the provider as they are.
use monocode_core::agent::Control;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, Sender},
};
use std::time::Duration;

/// The longest the relay thread sleeps before it looks at its stop flag again. A control, a
/// dropped sender and a new attempt wake it at once; this only bounds how long it outlives a turn
/// whose sender is still held.
const POLL: Duration = Duration::from_secs(1);

#[cfg(test)]
thread_local! {
    /// How many relays this thread has started (a test reads it to see whether a turn made one).
    pub(super) static STARTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct Attempt {
    sender: Option<Sender<Control>>,
    /// Counts the attempts, so a held control waits for the next one.
    generation: u64,
}

struct Shared {
    attempt: Mutex<Attempt>,
    changed: Condvar,
    stop: AtomicBool,
}

pub(super) struct ControlRelay {
    shared: Arc<Shared>,
}

impl ControlRelay {
    /// Takes the turn's controls and returns the receiver of the first attempt.
    pub(super) fn start(controls: Receiver<Control>) -> (Self, Receiver<Control>) {
        #[cfg(test)]
        STARTED.with(|started| started.set(started.get() + 1));
        let (first, attempt) = mpsc::channel();
        let shared = Arc::new(Shared {
            attempt: Mutex::new(Attempt {
                sender: Some(first),
                generation: 0,
            }),
            changed: Condvar::new(),
            stop: AtomicBool::new(false),
        });
        let relay = Self {
            shared: shared.clone(),
        };
        std::thread::spawn(move || {
            while !shared.stop.load(Ordering::Relaxed) {
                let mut control = match controls.recv_timeout(POLL) {
                    Ok(control) => control,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => {
                        // The sender went away: the attempt sees it, as it would without a relay.
                        if let Ok(mut attempt) = shared.attempt.lock() {
                            attempt.sender = None;
                        }
                        return;
                    }
                };
                let Ok(mut attempt) = shared.attempt.lock() else {
                    return;
                };
                loop {
                    let Some(tx) = attempt.sender.as_ref() else {
                        return;
                    };
                    let Err(mpsc::SendError(refused)) = tx.send(control) else {
                        break;
                    };
                    // The current attempt has ended: hold the control until the next one starts.
                    control = refused;
                    let seen = attempt.generation;
                    attempt = match shared.changed.wait_timeout_while(attempt, POLL, |attempt| {
                        attempt.generation == seen && !shared.stop.load(Ordering::Relaxed)
                    }) {
                        Ok((attempt, _)) => attempt,
                        Err(_) => return,
                    };
                    if shared.stop.load(Ordering::Relaxed) {
                        return;
                    }
                }
            }
        });
        (relay, attempt)
    }

    /// The receiver of the next attempt. A control the previous attempt's receiver refused (it
    /// was already dropped) is held and goes to this one; a control still buffered in a previous
    /// receiver that is alive when the attempt ends can be lost, as without a relay.
    pub(super) fn next_attempt(&self) -> Receiver<Control> {
        let (tx, rx) = mpsc::channel();
        if let Ok(mut attempt) = self.shared.attempt.lock() {
            attempt.sender = Some(tx);
            attempt.generation += 1;
            self.shared.changed.notify_all();
        }
        rx
    }
}

impl Drop for ControlRelay {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Long enough to never decide a test; a broken relay fails instead of hanging.
    const PATIENCE: Duration = Duration::from_secs(30);

    fn control(id: &str) -> Control {
        Control {
            id: id.into(),
            decision: monocode_core::agent::Decision::Allow,
        }
    }

    #[test]
    fn a_control_reaches_the_first_attempt() {
        let (send, receive) = mpsc::channel();
        let (_relay, first) = ControlRelay::start(receive);
        send.send(control("a")).unwrap();
        assert_eq!(first.recv_timeout(PATIENCE).unwrap().id, "a");
    }

    #[test]
    fn a_control_the_ended_attempt_refused_goes_to_the_next_attempt() {
        let (send, receive) = mpsc::channel();
        let (relay, first) = ControlRelay::start(receive);
        drop(first);
        send.send(control("late")).unwrap();
        let second = relay.next_attempt();
        assert_eq!(second.recv_timeout(PATIENCE).unwrap().id, "late");
        send.send(control("after")).unwrap();
        assert_eq!(second.recv_timeout(PATIENCE).unwrap().id, "after");
    }

    #[test]
    fn a_dropped_sender_disconnects_the_attempt() {
        let (send, receive) = mpsc::channel();
        let (_relay, first) = ControlRelay::start(receive);
        drop(send);
        assert!(matches!(
            first.recv_timeout(PATIENCE),
            Err(RecvTimeoutError::Disconnected)
        ));
    }
}
