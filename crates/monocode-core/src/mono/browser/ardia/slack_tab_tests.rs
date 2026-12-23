//! The Slack sender's one tab (`slack::browser_send`, `controller/own_tab.rs`): reused for every
//! send, never forgotten while open, closed when unused. No tab of the user's is touched.
use super::controller::*;
use super::tests::*;
use super::upstream::BIND_TRIES;
use crate::slack::browser_send::{Ardia, Driver, SESSION, TURN};
use std::time::Duration;

const URL: &str = "https://app.slack.com/client/T1/C1";
const USER_TAB: &str = "tab-user-own";

fn sender(r: &Rig, profile: &str) -> Ardia {
    Ardia {
        profile: profile.into(),
        controller: r.controller.clone(),
        bind_delay: Duration::ZERO,
    }
}

/// A rig with a tab of the user's own, open on the same page as the sender's.
fn slack_rig() -> Rig {
    let r = rig(true);
    r.runner.lock().tabs.push(USER_TAB.into());
    r
}

fn send(r: &Rig) -> Result<(), String> {
    let driver = sender(r, PROFILE);
    driver.ready()?;
    driver.show(URL)
}

fn open_tabs(r: &Rig) -> Vec<String> {
    r.runner.lock().tabs.clone()
}

fn tracked(r: &Rig) -> Vec<String> {
    r.controller.session_tabs(SESSION)
}

#[test]
fn every_send_uses_the_same_tab() {
    let r = slack_rig();
    for _ in 0..4 {
        send(&r).unwrap();
    }
    assert_eq!(r.runner.count("tabs open"), 1);
    assert_eq!(open_tabs(&r), [USER_TAB, "tab-fake-1"]);
}

#[test]
fn a_passing_bind_failure_is_retried_on_the_same_tab() {
    let r = slack_rig();
    send(&r).unwrap();
    r.runner.lock().asleep = 2;
    send(&r).unwrap();
    r.runner.lock().wrong_binds = 1;
    send(&r).unwrap();
    r.runner.lock().bind_timeouts = 1;
    send(&r).unwrap();
    assert_eq!(r.runner.count("tabs open"), 1);
    assert_eq!(r.runner.count("tabs close"), 0);
    assert_eq!(tracked(&r), ["tab-fake-1"]);
}

#[test]
fn a_tab_that_can_not_be_used_is_closed_before_another_is_opened() {
    let r = slack_rig();
    send(&r).unwrap();
    r.runner.lock().asleep = BIND_TRIES;
    send(&r).unwrap();
    assert_eq!(open_tabs(&r), [USER_TAB, "tab-fake-2"]);
    assert_eq!(tracked(&r), ["tab-fake-2"]);
}

#[test]
fn a_tab_that_can_not_be_closed_stays_tracked_and_the_sweep_closes_it() {
    let r = slack_rig();
    send(&r).unwrap();
    r.runner.lock().asleep = BIND_TRIES;
    r.runner.lock().close_times_out = true;
    send(&r).unwrap_err();
    assert_eq!(r.runner.count("tabs open"), 1, "no second tab");
    assert_eq!(tracked(&r), ["tab-fake-1"]);
    r.runner.lock().close_times_out = false;
    r.minutes(STALE_SESSION_MINUTES);
    r.controller.sweep_stale_sessions();
    assert_eq!(open_tabs(&r), [USER_TAB]);
    assert!(tracked(&r).is_empty());
}

#[test]
fn a_tab_that_is_gone_is_forgotten_and_one_is_opened() {
    let r = slack_rig();
    send(&r).unwrap();
    r.runner.lock().tabs.retain(|t| t != "tab-fake-1");
    send(&r).unwrap();
    assert_eq!(r.runner.count("tabs close"), 0);
    assert_eq!(tracked(&r), ["tab-fake-2"]);
}

#[test]
fn a_new_tab_that_never_binds_is_closed_and_nothing_is_typed() {
    let r = slack_rig();
    r.runner.lock().asleep = BIND_TRIES;
    send(&r).unwrap_err();
    assert_eq!(open_tabs(&r), [USER_TAB]);
    assert!(tracked(&r).is_empty());
    assert_eq!(r.runner.count("open --"), 0);
}

#[test]
fn the_tab_is_closed_when_nothing_was_sent_for_the_stale_time() {
    let r = slack_rig();
    let turn = r.controller.begin_call(TURN);
    send(&r).unwrap();
    r.minutes(STALE_SESSION_MINUTES);
    r.controller.sweep_stale_sessions();
    assert_eq!(tracked(&r), ["tab-fake-1"], "a send is running");
    drop(turn);
    r.controller.turn_ended(TURN);
    r.controller.touch_tabs(SESSION, TURN);
    r.minutes(STALE_SESSION_MINUTES - 1);
    r.controller.sweep_stale_sessions();
    assert_eq!(tracked(&r), ["tab-fake-1"], "used not long ago");
    r.minutes(1);
    r.controller.sweep_stale_sessions();
    assert_eq!(open_tabs(&r), [USER_TAB]);
    assert!(tracked(&r).is_empty());
}

#[test]
fn a_tab_left_by_an_earlier_run_is_closed_before_the_next_send() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("_ardia").join("tabs.json");
    let r = slack_rig();
    sender(&r, PROFILE).keep_tabs_in(Some(&file));
    send(&r).unwrap();

    let next = slack_rig();
    next.runner.lock().tabs.push("tab-fake-1".into());
    next.runner.lock().next_tab = 1;
    sender(&next, PROFILE).keep_tabs_in(Some(&file));
    send(&next).unwrap();
    assert_eq!(open_tabs(&next), [USER_TAB, "tab-fake-2"]);
}

#[test]
fn the_tab_of_another_profile_is_closed_when_the_profile_changes() {
    let r = slack_rig();
    send(&r).unwrap();
    let other = sender(&r, "default");
    other.ready().unwrap();
    other.show(URL).unwrap();
    assert_eq!(open_tabs(&r), [USER_TAB, "tab-fake-2"]);
    assert_eq!(tracked(&r), ["tab-fake-2"]);
}
