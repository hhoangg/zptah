//! Keeping Ardia answering (`controller/health.rs`): the health ping, the restart of a hung Ardia
//! or a dead browse daemon, the status and notice when it stays down, the wall-clock limit of a
//! call, the cleanup of ended and unused sessions, and the restart after an update.
use super::controller::*;
use super::tests::*;
use super::upstream::*;
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[test]
fn a_hung_ardia_is_found_by_a_short_ping_then_force_quit_and_started_again() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    r.runner.lock().hung = true;
    assert!(!r.controller.ping(), "a hung Ardia fails the ping");
    let info = r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(info.protocol, 4);
    assert_eq!(
        r.platform.forced_quits.load(Ordering::SeqCst),
        1,
        "the graceful quit did not end it"
    );
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 1);
    assert_eq!(r.controller.health(), Health::Up);
    assert!(
        r.runner.lock().timeouts.contains(&HEALTH_TIMEOUT),
        "the ping waits {HEALTH_TIMEOUT:?}, not the usual 15 s"
    );
    assert_eq!(
        r.controller.owner(),
        Owner::User,
        "a restarted user Ardia stays the user's (never quit when idle)"
    );
    assert!(r.controller.take_notices().is_empty(), "it came back");
}

#[test]
fn a_dead_browse_daemon_restarts_ardia_and_the_call_runs_once_more() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    r.runner.lock().daemon_dead = true;
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 1);
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 1);
    assert_eq!(r.controller.health(), Health::Up);
}

#[test]
fn an_ardia_that_stays_down_after_the_restart_is_reported_once() {
    let r = rig_with(true, |p| p.launch_works = false);
    let up = upstream(&r, no_limits(), None);
    r.runner.lock().daemon_dead = true;
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(error);
    assert!(text.contains("Ardia is not responding"), "{text}");
    assert!(r.controller.health().is_down());
    let notices = r.controller.take_notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].mono_id.as_deref(), Some("mono-1"));
    // The next call does not restart again right away, and the user is not told twice.
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(error, "{text}");
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 1);
    assert!(r.controller.take_notices().is_empty());
    // The user opens Ardia again: the next check after the cooldown finds it and says so.
    r.runner.lock().up = true;
    r.minutes(2);
    r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(r.controller.health(), Health::Up);
}

#[test]
fn a_call_that_hangs_ends_at_its_limit_with_a_clear_error_and_the_next_one_works() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    up.set_call_limit(Duration::from_millis(80));
    r.runner.lock().hang_on = Some("snapshot".into());
    let started = std::time::Instant::now();
    let (error, text) = call(&up, "browser_snapshot", json!({}));
    assert!(error);
    assert!(text.contains("did not finish within"), "{text}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(r.runner.lock().killed, 1, "the hung process was killed");
    r.runner.lock().hang_on = None;
    let (error, text) = call(&up, "browser_snapshot", json!({}));
    assert!(!error, "the turn goes on with a new cancel token: {text}");
}

#[test]
fn a_session_whose_end_failed_is_ended_at_the_next_good_check_and_the_users_tab_stays() {
    let r = rig(true);
    r.runner.lock().tabs.push("tab-user-own".into());
    let up = upstream(&r, no_limits(), None);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    let session = r.controller.sessions().pop().unwrap();
    r.runner.lock().daemon_dead = false;
    r.runner.lock().up = false;
    up.end_conversation(0);
    assert_eq!(
        r.controller.session_tabs(&session).len(),
        1,
        "Ardia was gone"
    );
    r.runner.lock().up = true;
    r.controller.ensure_live(PROFILE).unwrap();
    assert!(r.controller.session_tabs(&session).is_empty());
    assert_eq!(r.runner.lock().tabs, vec!["tab-user-own".to_owned()]);
}

#[test]
fn an_unused_session_is_swept_after_an_hour_but_not_while_its_turn_runs() {
    let r = rig(true);
    r.runner.lock().tabs.push("tab-user-own".into());
    let up = upstream(&r, no_limits(), None);
    for n in 0..3 {
        let url = format!("https://example.com/{n}");
        let (error, text) = call(&up, "browser_open", json!({"url": url}));
        assert!(!error, "{text}");
    }
    r.minutes(STALE_SESSION_MINUTES + 1);
    assert!(
        r.controller.sweep_stale_sessions().is_empty(),
        "the turn is still running"
    );
    r.controller.turn_ended("mono-1:0");
    assert_eq!(r.controller.sweep_stale_sessions().len(), 1);
    assert!(r.controller.sessions().is_empty());
    assert_eq!(r.runner.lock().tabs, vec!["tab-user-own".to_owned()]);
}

#[test]
fn a_session_used_recently_is_not_swept() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    r.controller.turn_ended("mono-1:0");
    r.minutes(STALE_SESSION_MINUTES - 1);
    assert!(r.controller.sweep_stale_sessions().is_empty());
    assert_eq!(r.controller.sessions().len(), 1);
}

#[test]
fn an_updated_ardia_is_restarted_when_idle_once_per_version() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    *r.platform.installed_version.lock().unwrap() = Some("0.2.52".into());
    assert!(!r.controller.update_tick(), "not idle long enough yet");
    r.minutes(3);
    *r.platform.active.lock().unwrap() = true;
    assert!(!r.controller.update_tick(), "the user is in Ardia");
    *r.platform.active.lock().unwrap() = false;
    assert!(r.controller.update_tick());
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 1);
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 1);
    assert_eq!(r.controller.health(), Health::Up);
    r.minutes(3);
    assert!(
        !r.controller.update_tick(),
        "never twice for one installed version"
    );
}

#[test]
fn the_same_version_on_disk_is_not_restarted() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    *r.platform.installed_version.lock().unwrap() = Some("0.2.49".into());
    r.minutes(3);
    assert!(!r.controller.update_tick());
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0);
}
