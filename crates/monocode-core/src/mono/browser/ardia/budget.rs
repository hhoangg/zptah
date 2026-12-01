//! The work budget of one tool call: every `ardia` command a call runs shares it.
//!
//! The harness gives up on a tool call after a fixed time (`gate::TOOL_TIMEOUT`), so the commands
//! behind one call must not add up to more than `gate::WORK_BUDGET`, even when each one is within
//! its own timeout. The gate opens a budget around the call it forwards ([`enter`]); every
//! `Cli` command asks [`clamp`] for the time it may still take. The time the call spends waiting
//! for the user's answer on an approval card does not count ([`pause`]).
//!
//! The last [`CLEANUP_RESERVE`] of the budget is kept for the cleanup of the call (closing a
//! popup, putting a window back, closing a tab that did not load): ordinary commands are cut to
//! what is left minus the reserve, and the commands run under [`cleanup`] may use all of it.
//!
//! The budget belongs to the thread that runs the call (the gate's request thread). A command run
//! from another thread has no budget and keeps its own timeout.
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// What an ordinary command leaves for the cleanup of its call: two quick commands.
pub const CLEANUP_RESERVE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy)]
struct State {
    deadline: Instant,
    /// Set while the call waits for the user: the budget stands still from then on.
    paused_since: Option<Instant>,
    /// How many [`cleanup`] guards are alive on this thread.
    cleaning: u32,
    /// How long the call has waited for the user so far (every card of it).
    asked: Duration,
}
impl State {
    fn remaining(&self, now: Instant) -> Duration {
        self.deadline
            .saturating_duration_since(self.paused_since.unwrap_or(now))
    }
}

thread_local! {
    static CURRENT: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Ends the budget it opened (and restores an outer one) when dropped.
pub struct Scope {
    previous: Option<State>,
}
impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.with(|c| *c.borrow_mut() = self.previous.take());
    }
}

/// Starts a budget of `total` for the calls this thread makes while the result lives.
pub fn enter(total: Duration) -> Scope {
    let now = Instant::now();
    let state = State {
        deadline: now.checked_add(total).unwrap_or(now),
        paused_since: None,
        cleaning: 0,
        asked: Duration::ZERO,
    };
    Scope {
        previous: CURRENT.with(|c| c.borrow_mut().replace(state)),
    }
}

/// Stops the clock from `since` until dropped, then moves the deadline by the time that passed.
pub struct Pause {
    since: Option<Instant>,
}
impl Drop for Pause {
    fn drop(&mut self) {
        let Some(since) = self.since else { return };
        CURRENT.with(|c| {
            if let Some(state) = c.borrow_mut().as_mut() {
                if state.paused_since == Some(since) {
                    let waited = since.elapsed();
                    state.deadline += waited;
                    state.asked += waited;
                    state.paused_since = None;
                }
            }
        });
    }
}

/// The user is being asked: the time until the result is dropped is not the call's own.
pub fn pause() -> Pause {
    pause_from(Instant::now())
}
/// [`pause`] as if it began at `since` (a test sets it in the past instead of sleeping).
pub(crate) fn pause_from(since: Instant) -> Pause {
    let started = CURRENT.with(|c| match c.borrow_mut().as_mut() {
        Some(state) if state.paused_since.is_none() => {
            state.paused_since = Some(since);
            true
        }
        _ => false,
    });
    Pause {
        since: started.then_some(since),
    }
}

/// Lets the commands run while it lives use the reserve too (the cleanup of a call).
pub struct Cleanup {
    active: bool,
}
impl Drop for Cleanup {
    fn drop(&mut self) {
        if self.active {
            CURRENT.with(|c| {
                if let Some(state) = c.borrow_mut().as_mut() {
                    state.cleaning = state.cleaning.saturating_sub(1);
                }
            });
        }
    }
}
pub fn cleanup() -> Cleanup {
    let active = CURRENT.with(|c| match c.borrow_mut().as_mut() {
        Some(state) => {
            state.cleaning += 1;
            true
        }
        None => false,
    });
    Cleanup { active }
}

/// What is left of this thread's budget (the reserve included), or `None` when it has none.
pub fn remaining() -> Option<Duration> {
    CURRENT.with(|c| c.borrow().map(|s| s.remaining(Instant::now())))
}

/// What an ordinary command may still use: the budget without the reserve (all of it under
/// [`cleanup`]). `None`: this thread has no budget.
pub fn available() -> Option<Duration> {
    CURRENT.with(|c| {
        c.borrow().map(|s| {
            let left = s.remaining(Instant::now());
            if s.cleaning > 0 {
                left
            } else {
                left.saturating_sub(CLEANUP_RESERVE)
            }
        })
    })
}

/// How long the next card of this call may wait: `most` minus what the earlier cards of the call
/// already waited (a call that shows several cards still ends in time). `most` without a budget.
pub fn card_wait_left(most: Duration) -> Duration {
    CURRENT.with(|c| match c.borrow().as_ref() {
        None => most,
        Some(s) => {
            let now_asking = s
                .paused_since
                .map_or(Duration::ZERO, |since| since.elapsed());
            most.saturating_sub(s.asked + now_asking)
        }
    })
}

/// Counts `time` as already waited for the user (tests, instead of waiting).
#[cfg(test)]
pub(crate) fn add_card_time(time: Duration) {
    CURRENT.with(|c| {
        if let Some(state) = c.borrow_mut().as_mut() {
            state.asked += time;
        }
    });
}

/// Whether the call on this thread waits for the user right now (`None`: no budget).
#[cfg(test)]
pub(crate) fn is_paused() -> Option<bool> {
    CURRENT.with(|c| c.borrow().map(|s| s.paused_since.is_some()))
}

/// The timeout a command may use: its own, cut to what it may still use of the budget. `None`:
/// nothing is left and the command must not start.
pub fn clamp(timeout: Duration) -> Option<Duration> {
    match available() {
        None => Some(timeout),
        Some(left) if left.is_zero() => None,
        Some(left) => Some(timeout.min(left)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::runner::{
        Cli, Failure, LineStream, Output, RunFailure, Runner, BROWSE_TIMEOUT,
    };
    use super::*;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// Records the timeout of every process it is asked to start.
    #[derive(Default)]
    struct Recording {
        timeouts: Mutex<Vec<Duration>>,
    }
    impl Runner for Recording {
        fn run(&self, _: &[String], timeout: Duration) -> Result<Output, RunFailure> {
            self.timeouts.lock().unwrap().push(timeout);
            Ok(Output {
                code: 0,
                stdout: "{}".into(),
                stderr: String::new(),
            })
        }
        fn watch(&self, _: &[String]) -> Result<Box<dyn LineStream>, RunFailure> {
            Err(RunFailure::NotFound)
        }
        fn executable(&self) -> Option<PathBuf> {
            None
        }
    }

    /// An instant `seconds` ago, or now on a machine that has not run that long.
    fn ago(seconds: u64) -> Instant {
        let now = Instant::now();
        now.checked_sub(Duration::from_secs(seconds)).unwrap_or(now)
    }
    fn rig() -> (Arc<Recording>, Cli) {
        let runner = Arc::new(Recording::default());
        (runner.clone(), Cli::new(runner))
    }
    fn hello(cli: &Cli) -> Result<serde_json::Value, Failure> {
        cli.call_timeout("hello", &serde_json::json!({}), BROWSE_TIMEOUT)
    }

    #[test]
    fn without_a_budget_a_command_keeps_its_own_timeout() {
        let (runner, cli) = rig();
        hello(&cli).unwrap();
        assert_eq!(*runner.timeouts.lock().unwrap(), vec![BROWSE_TIMEOUT]);
    }

    #[test]
    fn a_command_is_cut_to_what_is_left_of_the_budget() {
        let (runner, cli) = rig();
        let _budget = enter(CLEANUP_RESERVE + Duration::from_secs(5));
        hello(&cli).unwrap();
        let seen = runner.timeouts.lock().unwrap()[0];
        assert!(
            seen <= Duration::from_secs(5) && seen > Duration::ZERO,
            "{seen:?}"
        );
        // A budget bigger than the command's own timeout leaves the timeout alone.
        drop(_budget);
        let _roomy = enter(Duration::from_secs(3600));
        hello(&cli).unwrap();
        assert_eq!(runner.timeouts.lock().unwrap()[1], BROWSE_TIMEOUT);
    }

    #[test]
    fn a_spent_budget_starts_no_process_and_says_so_with_advice() {
        let (runner, cli) = rig();
        let _budget = enter(Duration::ZERO);
        let failure = hello(&cli).unwrap_err();
        assert_eq!(failure, Failure::BudgetSpent);
        assert!(runner.timeouts.lock().unwrap().is_empty(), "no process");
        let text = failure.text();
        assert!(text.contains("not started") && text.contains("Try the action again"));
        assert!(text.contains("quit and reopen Ardia"));
        assert!(!text.contains("not running") && !text.contains("can not be reached"));
        // A command that ran out of its own time is another failure, with its own text.
        let text = Failure::TimedOut.text();
        assert!(text.contains("was stopped") && text.contains("quit and reopen Ardia"));
    }

    #[test]
    fn the_reserve_is_kept_for_the_cleanup_of_the_call() {
        let (runner, cli) = rig();
        // Only the reserve is left: an ordinary command does not start, a cleanup one does.
        let _budget = enter(CLEANUP_RESERVE);
        assert_eq!(hello(&cli).unwrap_err(), Failure::BudgetSpent);
        {
            let _cleanup = cleanup();
            hello(&cli).unwrap();
            let seen = runner.timeouts.lock().unwrap()[0];
            assert!(seen <= CLEANUP_RESERVE && seen > Duration::ZERO, "{seen:?}");
        }
        assert_eq!(
            hello(&cli).unwrap_err(),
            Failure::BudgetSpent,
            "guard ended"
        );
    }

    #[test]
    fn a_budget_is_big_enough_for_a_flow_a_quit_wait_a_launch_and_the_cleanup() {
        use crate::mono::browser::gate::WORK_BUDGET;
        let longest = super::super::upstream::FLOW_TIMEOUT
            + super::super::controller::QUIT_WAIT
            + super::super::controller::LAUNCH_WAIT
            + CLEANUP_RESERVE;
        assert!(WORK_BUDGET >= longest, "{WORK_BUDGET:?} < {longest:?}");
    }

    #[test]
    fn the_budget_ends_with_its_scope_and_an_outer_one_comes_back() {
        assert_eq!(remaining(), None);
        let outer = enter(Duration::from_secs(1000));
        {
            let _inner = enter(Duration::ZERO);
            assert_eq!(remaining(), Some(Duration::ZERO));
        }
        assert!(remaining().unwrap() > Duration::from_secs(900));
        drop(outer);
        assert_eq!(remaining(), None);
    }

    #[test]
    fn the_wait_for_the_user_does_not_use_the_budget() {
        let _budget = enter(Duration::from_secs(100));
        // A card that has been open for 50 seconds: the budget stood still meanwhile.
        let since = ago(50);
        let gone = since.elapsed();
        let waiting = pause_from(since);
        assert_eq!(is_paused(), Some(true));
        let frozen = remaining().unwrap();
        assert!(frozen > Duration::from_secs(95), "{frozen:?}");
        // A command made while the card is open (a keep-alive) still gets time.
        let _cleanup = cleanup();
        assert!(clamp(Duration::from_secs(15)).is_some());
        drop(waiting);
        // After the wait the deadline moved by those 50 seconds: more than the 100 seconds
        // would have left, had the wait counted.
        let after = remaining().unwrap();
        assert!(after > Duration::from_secs(95) + gone, "{after:?}");
    }

    #[test]
    fn a_pause_without_a_budget_does_nothing() {
        let waiting = pause_from(ago(50));
        drop(waiting);
        assert_eq!(remaining(), None);
    }

    #[test]
    fn the_cards_of_one_call_share_one_wait() {
        let most = Duration::from_secs(60);
        assert_eq!(card_wait_left(most), most, "no budget, no limit");
        let _budget = enter(Duration::from_secs(1000));
        assert_eq!(card_wait_left(most), most);
        let since = ago(50);
        let gone = since.elapsed();
        // While a card is open, its own time counts.
        let waiting = pause_from(since);
        assert!(card_wait_left(most) <= most.saturating_sub(gone));
        drop(waiting);
        // After it, the next card gets what is left, and nothing once it is used up.
        assert!(card_wait_left(most) <= most.saturating_sub(gone));
        add_card_time(most);
        assert_eq!(card_wait_left(most), Duration::ZERO);
    }
}
