//! Keeping Ardia answering (`controller/health.rs`): the health ping, the restart of a hung Ardia
//! or a dead browse daemon, the status and notice when it stays down, the wall-clock limit of a
//! call, the cleanup of ended and unused sessions, and the restart after an update.
use super::controller::*;
use super::tests::*;
use super::upstream::session_name;
use serde_json::json;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// A rig whose Ardia zptah launched itself (hidden): the only kind it may restart unasked.
fn zptah_rig() -> Rig {
    let r = rig(false);
    r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(r.controller.owner(), Owner::Zptah);
    r
}

#[test]
fn a_hung_ardia_zptah_started_is_found_by_a_short_ping_then_force_quit_and_started_again() {
    let r = zptah_rig();
    r.runner.lock().hung = true;
    assert!(!r.controller.ping(), "a hung Ardia fails the ping");
    let info = r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(info.protocol, 4);
    assert_eq!(
        r.platform.forced_quits.load(Ordering::SeqCst),
        1,
        "the graceful quit did not end it"
    );
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 2);
    assert_eq!(r.controller.health(), Health::Up);
    let timeouts = r.runner.lock().timeouts.clone();
    assert!(
        timeouts.contains(&HEALTH_TIMEOUT),
        "the ping waits {HEALTH_TIMEOUT:?}"
    );
    assert!(
        timeouts.contains(&CONFIRM_TIMEOUT),
        "the confirm ping waits {CONFIRM_TIMEOUT:?}"
    );
    assert!(r.controller.take_notices().is_empty(), "it came back");
}

#[test]
fn a_hung_ardia_of_the_user_is_never_quit_and_the_user_is_asked() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(r.controller.owner(), Owner::User);
    r.runner.lock().hung = true;
    assert!(r.controller.ensure_live(PROFILE).is_err());
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0, "never quit");
    assert_eq!(
        r.platform.forced_quits.load(Ordering::SeqCst),
        0,
        "never killed"
    );
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 0);
    assert!(r.controller.health().is_down());
    let notices = r.controller.take_notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].why.contains("you may be using it"),
        "{notices:?}"
    );
}

#[test]
fn a_shown_ardia_zptah_started_is_not_restarted_unasked() {
    let r = zptah_rig();
    *r.platform.hidden.lock().unwrap() = Some(false);
    r.runner.lock().hung = true;
    assert!(r.controller.ensure_live(PROFILE).is_err());
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0);
    assert_eq!(r.platform.forced_quits.load(Ordering::SeqCst), 0);
    assert!(r.controller.health().is_down());
}

#[test]
fn one_slow_ping_that_the_confirm_ping_answers_restarts_nothing() {
    let r = zptah_rig();
    r.runner.lock().slow_hellos = 1;
    r.controller.note_slow();
    r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0);
    assert_eq!(r.platform.forced_quits.load(Ordering::SeqCst), 0);
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 1);
    assert_eq!(r.controller.health(), Health::Up);
    assert!(r.runner.lock().timeouts.contains(&CONFIRM_TIMEOUT));
}

#[test]
fn while_down_an_automatic_restart_waits_ten_minutes() {
    let r = zptah_rig();
    r.platform.launch_off.store(true, Ordering::SeqCst);
    r.runner.lock().hung = true;
    assert!(r.controller.ensure_live(PROFILE).is_err());
    assert!(r.controller.health().is_down(), "it did not come back");
    let launches = r.platform.launches.load(Ordering::SeqCst);
    r.minutes(5);
    assert!(r.controller.ensure_live(PROFILE).is_err());
    assert_eq!(
        r.platform.launches.load(Ordering::SeqCst),
        launches,
        "no new try within the cooldown"
    );
    r.minutes(6);
    r.platform.launch_off.store(false, Ordering::SeqCst);
    r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), launches + 1);
    assert_eq!(r.controller.health(), Health::Up);
}

#[test]
fn a_second_outage_inside_the_notice_limit_is_told_by_the_first_call_after_it() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    r.runner.lock().hung = true;
    assert!(r.controller.ensure_live(PROFILE).is_err());
    assert_eq!(r.controller.take_notices().len(), 1, "told");
    // It recovers.
    r.runner.lock().hung = false;
    r.controller.note_slow();
    r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(r.controller.health(), Health::Up);
    // Down again 5 minutes later: inside the limit, so silent, but the status is Down.
    r.minutes(5);
    r.runner.lock().hung = true;
    assert!(r.controller.ensure_live(PROFILE).is_err());
    assert!(r.controller.health().is_down());
    assert!(r.controller.take_notices().is_empty(), "silent at +5 min");
    // Still down at +11 min: the first call after the limit tells the user, once.
    r.minutes(6);
    assert!(r.controller.ensure_live(PROFILE).is_err());
    assert_eq!(r.controller.take_notices().len(), 1, "told at +11 min");
    assert!(r.controller.ensure_live(PROFILE).is_err());
    assert!(r.controller.take_notices().is_empty(), "once per outage");
}

#[test]
fn an_ardia_that_answers_but_does_not_quit_is_marked_down_and_never_forced() {
    let r = rig_with(false, |p| p.stays_up = true);
    let up = upstream(&r, no_limits(), None);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    r.runner.lock().daemon_dead = true;
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com/2"}));
    assert!(error);
    assert!(text.contains("Ardia is not responding"), "{text}");
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 1);
    assert_eq!(r.platform.forced_quits.load(Ordering::SeqCst), 0);
    assert!(r.controller.health().is_down());
}

#[test]
fn one_dead_browse_daemon_is_reset_alone_and_ardia_keeps_running() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    let session = session_name("mono-1", 0);
    r.runner.lock().dead_sessions.insert(session.clone());
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com/2"}));
    assert!(!error, "{text}");
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0);
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 0);
    assert_eq!(
        r.runner.count(&format!("--session {session} --json close")),
        1,
        "only that session was reset"
    );
}

#[test]
fn a_dead_browse_service_restarts_a_zptah_ardia_and_the_call_runs_once_more() {
    let r = rig(false);
    let up = upstream(&r, no_limits(), None);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    r.runner.lock().daemon_dead = true;
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com/2"}));
    assert!(!error, "{text}");
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 1);
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 2);
    assert_eq!(r.controller.health(), Health::Up);
}

#[test]
fn a_dead_browse_service_never_restarts_ardia_under_another_running_call() {
    let r = rig(false);
    let up = upstream(&r, no_limits(), None);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    let _other = r.controller.begin_call("mono-2:0");
    r.runner.lock().daemon_dead = true;
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com/2"}));
    assert!(error);
    assert!(text.contains("other browser calls are running"), "{text}");
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0);
}

#[test]
fn a_dead_browse_service_of_the_users_ardia_is_reported_once_and_not_restarted() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    r.runner.lock().daemon_dead = true;
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(error);
    assert!(text.contains("Ardia is not responding"), "{text}");
    assert!(r.controller.health().is_down());
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0);
    let notices = r.controller.take_notices();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].mono_id.as_deref(), Some("mono-1"));
    // The next call does not quit it either, and the user is not told twice.
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(error, "{text}");
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0);
    assert!(r.controller.take_notices().is_empty());
    // The browse service comes back: the next good check says so.
    r.runner.lock().daemon_dead = false;
    r.controller.note_slow();
    r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(r.controller.health(), Health::Up);
}

#[test]
fn restart_ardia_on_a_stale_banner_leaves_a_healthy_ardia_alone() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    r.controller.restart_now().unwrap();
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0);
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 0);
}

#[test]
fn restart_ardia_by_the_user_restarts_their_hung_ardia() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    r.runner.lock().hung = true;
    r.controller.restart_now().unwrap();
    assert_eq!(r.platform.forced_quits.load(Ordering::SeqCst), 1);
    assert_eq!(r.controller.health(), Health::Up);
}

#[test]
fn restart_ardia_runs_one_at_a_time_and_its_flag_clears_even_after_a_panic() {
    use std::sync::atomic::AtomicBool;
    static RUNNING: AtomicBool = AtomicBool::new(false);
    let (started, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release) = std::sync::mpsc::channel();
    let r = rig_with(true, |p| {
        p.quit_gate = Some(QuitGate {
            started: std::sync::Mutex::new(started),
            release: std::sync::Mutex::new(release),
        })
    });
    r.controller.ensure_live(PROFILE).unwrap();
    r.runner.lock().hung = true;
    let first = super::controller::restart_once(r.controller.clone(), &RUNNING).unwrap();
    started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(
        super::controller::restart_once(r.controller.clone(), &RUNNING).is_none(),
        "a second click while one runs does nothing"
    );
    release_tx.send(()).unwrap();
    first.join().unwrap();
    assert!(!RUNNING.load(Ordering::SeqCst));

    // A restart that panics still clears the flag.
    let p = rig(true);
    p.runner.lock().on_run = Some(Box::new(|_| panic!("the fake runner fails")));
    let panicked = super::controller::restart_once(p.controller.clone(), &RUNNING).unwrap();
    assert!(panicked.join().is_err());
    assert!(!RUNNING.load(Ordering::SeqCst), "Restart Ardia still works");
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
fn an_updated_ardia_zptah_started_is_restarted_when_idle_once_per_version() {
    let r = zptah_rig();
    *r.platform.installed_version.lock().unwrap() = Some("0.2.52".into());
    assert!(!r.controller.update_tick(), "not idle long enough yet");
    r.minutes(3);
    *r.platform.active.lock().unwrap() = true;
    assert!(!r.controller.update_tick(), "the user is in Ardia");
    *r.platform.active.lock().unwrap() = false;
    assert!(r.controller.update_tick());
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 1);
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 2);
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

#[test]
fn an_updated_ardia_of_the_user_is_never_restarted() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(r.controller.owner(), Owner::User);
    *r.platform.installed_version.lock().unwrap() = Some("0.2.52".into());
    r.minutes(3);
    assert!(!r.controller.update_tick());
    r.minutes(30);
    assert!(!r.controller.update_tick());
    assert_eq!(r.platform.quits.load(Ordering::SeqCst), 0);
    assert_eq!(r.platform.forced_quits.load(Ordering::SeqCst), 0);
}

#[test]
fn two_apps_sharing_one_ardia_never_end_or_sweep_each_others_sessions() {
    // The installed app and a dev build, both with a Mono `mono-1`, on one Ardia.
    let a = rig(true);
    let b = Rig {
        runner: a.runner.clone(),
        platform: a.platform.clone(),
        controller: Controller::new(
            a.runner.clone(),
            a.platform.clone(),
            {
                let clock = a.clock.clone();
                std::sync::Arc::new(move || clock.load(Ordering::SeqCst))
            },
            Duration::from_millis(60),
            Duration::from_millis(2),
        ),
        clock: a.clock.clone(),
    };
    let dir = tempfile::tempdir().unwrap();
    a.controller
        .set_state_file(dir.path().join("installed/_ardia/tabs.json"));
    b.controller
        .set_state_file(dir.path().join("dev/_ardia/tabs.json"));
    assert_ne!(a.controller.instance(), b.controller.instance());
    let up_a = upstream(&a, no_limits(), None);
    let up_b = upstream(&b, no_limits(), None);
    let (error, text) = call(
        &up_a,
        "browser_open",
        json!({"url": "https://example.com/a"}),
    );
    assert!(!error, "{text}");
    let (error, text) = call(
        &up_b,
        "browser_open",
        json!({"url": "https://example.com/b"}),
    );
    assert!(!error, "{text}");
    let session_a = a.controller.sessions().pop().unwrap();
    let session_b = b.controller.sessions().pop().unwrap();
    assert_ne!(session_a, session_b);
    let tab_b = b.controller.session_tabs(&session_b);
    assert_eq!(tab_b.len(), 1);

    // The dev build ends its conversation and sweeps an hour later.
    let before = a.runner.lock().calls.len();
    up_a.end_conversation(0);
    a.controller.turn_ended("mono-1:0");
    a.minutes(STALE_SESSION_MINUTES + 1);
    a.controller.sweep_stale_sessions();
    let after: Vec<String> = a.runner.calls()[before..].to_vec();
    assert!(
        after.iter().all(|c| !c.contains(&session_b)),
        "A sent a command to B's session: {after:?}"
    );
    assert!(
        a.runner.lock().tabs.contains(&tab_b[0]),
        "B's tab stays open"
    );
    assert_eq!(b.controller.session_tabs(&session_b), tab_b);
}
