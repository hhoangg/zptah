//! The auto reconnect policy on injected `now` values: no sleeps, no timers, no gh or sbx.
use super::auto_reconnect::*;
use super::auto_stop_tests::{sandbox, world};
use std::time::Duration;

fn online(state: InstanceState) -> Facts {
    Facts {
        state,
        user_stopped: false,
        network_up: true,
        attempts: 0,
        online_secs: 0,
        wait_left: 0,
    }
}
fn wait(secs: u64) -> Action {
    Action::Wait(Duration::from_secs(secs))
}

#[test]
fn a_running_instance_that_is_due_is_reconnected() {
    assert_eq!(decide(&online(InstanceState::Running)), Action::Reconnect);
}

#[test]
fn a_user_stop_beats_every_state_and_never_reconnects() {
    for state in [
        InstanceState::Running,
        InstanceState::Stopped,
        InstanceState::Transitioning,
        InstanceState::Gone,
        InstanceState::Unknown,
    ] {
        let facts = Facts {
            user_stopped: true,
            ..online(state)
        };
        assert_eq!(decide(&facts), Action::Nothing, "{state:?}");
        // Also offline and past the cap.
        let facts = Facts {
            network_up: false,
            online_secs: GIVE_UP_ONLINE_SECS * 2,
            ..facts
        };
        assert_eq!(decide(&facts), Action::Nothing, "{state:?}");
    }
}

#[test]
fn an_external_stop_shows_the_stopped_banner_and_never_wakes() {
    assert_eq!(decide(&online(InstanceState::Stopped)), Action::ShowStopped);
    // Also while the network is down: the state was read, so it is known.
    let facts = Facts {
        network_up: false,
        ..online(InstanceState::Stopped)
    };
    assert_eq!(decide(&facts), Action::ShowStopped);
}

#[test]
fn a_gone_instance_is_left_to_the_existing_gone_handling() {
    assert_eq!(decide(&online(InstanceState::Gone)), Action::Nothing);
}

#[test]
fn an_unknown_or_changing_state_keeps_backing_off() {
    for state in [InstanceState::Unknown, InstanceState::Transitioning] {
        let facts = Facts {
            attempts: 2,
            ..online(state)
        };
        assert_eq!(decide(&facts), wait(10), "{state:?}");
        let facts = Facts {
            wait_left: 4,
            ..facts
        };
        assert_eq!(decide(&facts), wait(4), "{state:?}");
    }
}

#[test]
fn a_running_instance_waits_for_its_schedule() {
    let facts = Facts {
        wait_left: 7,
        attempts: 1,
        ..online(InstanceState::Running)
    };
    assert_eq!(decide(&facts), wait(7));
}

#[test]
fn the_backoff_is_2_5_10_30_then_every_60_seconds() {
    let seen: Vec<u64> = (1..=8).map(backoff).collect();
    assert_eq!(seen, [2, 5, 10, 30, 60, 60, 60, 60]);
    let mut tracker = Tracker::new(100, true);
    let mut at = 100;
    let mut waits = vec![];
    for _ in 0..6 {
        assert!(tracker.due(at));
        tracker.attempted(at);
        assert!(!tracker.due(at));
        let left = tracker
            .facts(InstanceState::Running, false, true, at)
            .wait_left;
        waits.push(left);
        at += left;
    }
    assert_eq!(waits, [2, 5, 10, 30, 60, 60]);
}

#[test]
fn network_up_resets_the_wait_and_the_attempts() {
    let mut tracker = Tracker::new(0, true);
    for now in [0, 2, 7, 17] {
        tracker.attempted(now);
    }
    assert_eq!(tracker.attempts(), 4);
    assert!(!tracker.due(18));
    // Down, then up again: due at once, backoff restarts at 2 s.
    tracker.network(false, 20);
    tracker.network(true, 50);
    assert!(tracker.due(50));
    assert_eq!(tracker.attempts(), 0);
    tracker.attempted(50);
    assert_eq!(
        tracker
            .facts(InstanceState::Running, false, true, 50)
            .wait_left,
        2
    );
    // A system wake does the same without touching the online clock.
    tracker.retry_now(60);
    assert!(tracker.due(60));
    assert_eq!(tracker.attempts(), 0);
    assert_eq!(
        tracker
            .facts(InstanceState::Running, false, true, 90)
            .online_secs,
        40
    );
}

#[test]
fn online_failures_give_up_after_thirty_minutes() {
    let tracker = Tracker::new(0, true);
    let just_before = tracker.facts(InstanceState::Running, false, true, GIVE_UP_ONLINE_SECS - 1);
    assert_eq!(decide(&just_before), Action::Reconnect);
    let at_cap = tracker.facts(InstanceState::Running, false, true, GIVE_UP_ONLINE_SECS);
    assert_eq!(decide(&at_cap), Action::GiveUp);
    // An unknown state counts the same: only time online matters.
    let unknown = tracker.facts(InstanceState::Unknown, false, true, GIVE_UP_ONLINE_SECS);
    assert_eq!(decide(&unknown), Action::GiveUp);
}

#[test]
fn time_without_a_network_never_counts_and_offline_never_gives_up() {
    // Offline from the start: a day later it still waits.
    let mut tracker = Tracker::new(0, false);
    let day = 24 * 60 * 60;
    let facts = tracker.facts(InstanceState::Running, false, false, day);
    assert_eq!(decide(&facts), wait(1));
    // Five minutes online, then a long outage, then back: the clock restarted at the return.
    tracker.network(true, day);
    tracker.network(false, day + 300);
    tracker.network(true, day + 10_000);
    let facts = tracker.facts(InstanceState::Running, false, true, day + 10_000 + 60);
    assert_eq!(facts.online_secs, 60);
    assert_eq!(decide(&facts), Action::Reconnect);
}

#[test]
fn stop_cloud_records_a_user_stop_and_a_failed_stop_does_not() {
    let (svc, backend) = world("Available", true);
    assert!(!svc.user_stopped(&sandbox()));
    backend.fail_stop("boom");
    assert!(svc.stop_cloud(&sandbox()).is_err());
    assert!(!svc.user_stopped(&sandbox()));
    // The same flag is what the other callers of the shared path get.
    let (svc, _) = world("Available", true);
    svc.stop_cloud(&sandbox()).unwrap();
    assert!(svc.user_stopped(&sandbox()));
}

#[test]
fn bringing_the_instance_back_or_forgetting_it_clears_the_user_stop() {
    let (svc, _) = world("Available", true);
    svc.stop_cloud(&sandbox()).unwrap();
    assert!(svc.user_stopped(&sandbox()));
    // What a successful reconnect or wake does for the session's instance.
    let id = svc.store().unwrap().cloud_session_ids(&sandbox()).unwrap()[0];
    svc.clear_user_stop_of_session(id);
    assert!(!svc.user_stopped(&sandbox()));

    svc.stop_cloud(&sandbox()).unwrap();
    assert!(svc.user_stopped(&sandbox()));
    svc.store().unwrap().forget_cloud(&sandbox()).unwrap();
    assert!(!svc.user_stopped(&sandbox()));
}

#[test]
fn probe_reads_the_state_and_the_flag_without_waking() {
    let (svc, backend) = world("Available", true);
    assert_eq!(probe(&svc, &sandbox()), (InstanceState::Running, false));
    svc.stop_cloud(&sandbox()).unwrap();
    assert_eq!(probe(&svc, &sandbox()), (InstanceState::Stopped, true));
    // Only state reads and the one stop: nothing started it.
    assert!(backend
        .calls()
        .iter()
        .all(|call| call.starts_with("state") || call.starts_with("stop")));
}

#[test]
fn the_flag_is_set_before_the_backend_stop_runs_and_taken_back_when_it_fails() {
    // A look that still reads Running while `sbx stop` runs must already see the user's stop.
    let (svc, backend) = world("Available", true);
    svc.stop_cloud(&sandbox()).unwrap();
    assert_eq!(*backend.flag_at_stop.lock().unwrap(), Some(true));
    // A stop that failed did not happen: the flag is gone again.
    let (svc, backend) = world("Available", true);
    backend.fail_stop("boom");
    assert!(svc.stop_cloud(&sandbox()).is_err());
    assert_eq!(*backend.flag_at_stop.lock().unwrap(), Some(true));
    assert!(!svc.user_stopped(&sandbox()));
}
