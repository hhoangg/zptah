//! Keeps the controls of one turn (approval and question answers, follow-ups) alive across the
//! attempts of its provider run. A provider run takes its receiver and drops it when it ends, so
//! a turn that is run a second time (a resume that failed, spec 6.2) would otherwise run without
//! controls: every approval auto-denied and no follow-up accepted.
use monocode_core::agent::Control;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, RecvTimeoutError, Sender},
};
use std::time::Duration;

/// How long the relay waits for a control before it looks at its stop flag again.
const POLL: Duration = Duration::from_millis(20);

pub(super) struct ControlRelay {
    current: Arc<Mutex<Option<Sender<Control>>>>,
    stop: Arc<AtomicBool>,
}

impl ControlRelay {
    /// Takes the turn's controls and returns the receiver of the first attempt.
    pub(super) fn start(controls: Receiver<Control>) -> (Self, Receiver<Control>) {
        let (first, attempt) = mpsc::channel();
        let current = Arc::new(Mutex::new(Some(first)));
        let stop = Arc::new(AtomicBool::new(false));
        let relay = Self {
            current: current.clone(),
            stop: stop.clone(),
        };
        std::thread::spawn(move || {
            // A control the current attempt could not take (it has ended): kept for the next.
            let mut held: Option<Control> = None;
            while !stop.load(Ordering::Relaxed) {
                let control = match held.take() {
                    Some(control) => control,
                    None => match controls.recv_timeout(POLL) {
                        Ok(control) => control,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => {
                            // The sender went away: the attempt sees it, as it would without a relay.
                            if let Ok(mut current) = current.lock() {
                                *current = None;
                            }
                            return;
                        }
                    },
                };
                let Ok(guard) = current.lock() else {
                    return;
                };
                let Some(tx) = guard.as_ref() else {
                    return;
                };
                if let Err(mpsc::SendError(control)) = tx.send(control) {
                    held = Some(control);
                    drop(guard);
                    std::thread::sleep(Duration::from_millis(5));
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
        if let Ok(mut current) = self.current.lock() {
            *current = Some(tx);
        }
        rx
    }
}

impl Drop for ControlRelay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
