//! The Slack sender's one tab (`slack::browser_send`, `controller/own_tab.rs`): reused for every
//! send, never forgotten while open, closed when unused. No tab of the user's is touched.
use super::controller::*;
use super::tests::*;
use super::upstream::BIND_TRIES;
use crate::slack::browser_send::{session_name, type_message_tracked, Ardia, Driver, TYPING_MIN};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

const URL: &str = "https://app.slack.com/client/T1/C1";
const USER_TAB: &str = "tab-user-own";

fn sender(r: &Rig, profile: &str) -> Ardia {
    Ardia {
        profile: profile.into(),
        controller: r.controller.clone(),
        bind_delay: Duration::ZERO,
        until: u64::MAX,
        bound: Default::default(),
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
    tracked_in(r, PROFILE)
}

fn tracked_in(r: &Rig, profile: &str) -> Vec<String> {
    let session = session_name(&r.controller.instance(), profile);
    r.controller.session_tabs(&session)
}

#[test]
fn two_apps_sharing_one_ardia_each_have_their_own_slack_session() {
    let a = slack_rig();
    let clock = a.clock.clone();
    let b = Rig {
        runner: a.runner.clone(),
        platform: a.platform.clone(),
        controller: Controller::new(
            a.runner.clone(),
            a.platform.clone(),
            Arc::new(move || clock.load(Ordering::SeqCst)),
            Duration::from_millis(60),
            Duration::from_millis(2),
        ),
        clock: a.clock.clone(),
    };
    let dir = tempfile::tempdir().unwrap();
    sender(&a, PROFILE).keep_tabs_in(Some(&dir.path().join("installed/_ardia/tabs.json")));
    sender(&b, PROFILE).keep_tabs_in(Some(&dir.path().join("dev/_ardia/tabs.json")));
    send(&a).unwrap();
    send(&b).unwrap();
    let (session_a, session_b) = (
        a.controller.sessions().pop().unwrap(),
        b.controller.sessions().pop().unwrap(),
    );
    assert_ne!(session_a, session_b);
    let tab_b = tracked(&b);

    // An hour later A sweeps.
    a.minutes(STALE_SESSION_MINUTES);
    let before = a.runner.calls().len();
    a.controller.sweep_stale_sessions();
    let after = a.runner.calls()[before..].to_vec();
    assert!(!after.is_empty(), "A closed its own");
    assert!(
        after.iter().all(|c| !c.contains(&session_b)),
        "A sent a command to B's session: {after:?}"
    );
    assert!(open_tabs(&b).contains(&tab_b[0]), "B's tab stays open");
}

#[test]
fn only_a_reused_tab_is_sent_to_the_address_again() {
    let r = slack_rig();
    send(&r).unwrap();
    assert_eq!(
        r.runner.count("Page.navigate"),
        0,
        "a new tab already loads it"
    );
    send(&r).unwrap();
    assert_eq!(r.runner.count("Page.navigate"), 1);
}

#[test]
fn the_sweep_stops_when_ardia_was_closed_and_works_again_when_it_is_back() {
    let r = slack_rig();
    send(&r).unwrap();
    r.runner.lock().up = false;
    r.minutes(STALE_SESSION_MINUTES);
    r.controller.sweep_stale_sessions();
    let calls = r.runner.calls().len();
    for _ in 0..3 {
        r.controller.sweep_stale_sessions();
    }
    assert_eq!(r.runner.calls().len(), calls, "nothing more is asked");
    assert_eq!(tracked(&r), ["tab-fake-1"]);
    // Opened again: the next check closes the old tab.
    r.runner.lock().up = true;
    r.controller.check_live(PROFILE, false).unwrap();
    assert_eq!(open_tabs(&r), [USER_TAB]);
    // And the sweep runs again.
    send(&r).unwrap();
    r.minutes(STALE_SESSION_MINUTES);
    r.controller.sweep_stale_sessions();
    assert_eq!(open_tabs(&r), [USER_TAB]);
}

/// Each `ardia` command from now on takes `seconds` on the controller's clock.
fn slow_ardia(r: &Rig, seconds: u64) {
    let clock = r.clock.clone();
    r.runner.lock().on_run = Some(Box::new(move |_| {
        clock.fetch_add(seconds * 1000, Ordering::SeqCst);
    }));
}

#[test]
fn a_slow_bind_ends_at_the_deadline_and_keeps_the_tab() {
    let r = slack_rig();
    send(&r).unwrap();
    let mut driver = sender(&r, PROFILE);
    driver.until = r.controller.deadline_in(Duration::from_secs(30));
    r.runner.lock().asleep = BIND_TRIES;
    slow_ardia(&r, 10);
    let before = r.runner.calls().len();
    driver.show(URL).unwrap_err();
    // hold, tab, hold: the deadline is reached, so no second bind and no close.
    assert_eq!(r.runner.calls().len() - before, 3);
    assert_eq!(tracked(&r), ["tab-fake-1"]);
    assert_eq!(r.runner.count("tabs open"), 1);
}

#[test]
fn no_command_that_types_starts_after_the_deadline() {
    let r = slack_rig();
    let mut driver = sender(&r, PROFILE);
    driver.until = r.controller.deadline_in(Duration::from_secs(30));
    driver.ready().unwrap();
    driver.show(URL).unwrap();
    r.clock.fetch_add(30_000, Ordering::SeqCst);
    let before = r.runner.calls().len();
    driver.type_text("@e7", "hello").unwrap_err();
    driver.press("@e7", "Enter").unwrap_err();
    driver.click("@e7").unwrap_err();
    assert_eq!(r.runner.calls().len(), before);
}

/// A composer that is there at once, with `left` to type in.
struct Timed {
    left: Duration,
}
impl Driver for Timed {
    fn ready(&self) -> Result<(), String> {
        Ok(())
    }
    fn show(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn refs(&self) -> Result<Value, String> {
        Ok(json!({"e7": {"role": "textbox", "name": "Reply…"}}))
    }
    fn count(&self, _: &str) -> Result<u64, String> {
        Ok(1)
    }
    fn type_text(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn press(&self, _: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn click(&self, _: &str) -> Result<(), String> {
        Ok(())
    }
    fn pause(&self, _: Duration) {}
    fn left(&self) -> Duration {
        self.left
    }
}

#[test]
fn typing_does_not_start_when_it_could_not_finish() {
    let typed = |left, text: &str| {
        let mut typing = false;
        let sent = type_message_tracked(
            &Timed { left },
            URL,
            Some("1.000002"),
            "dot",
            text,
            &mut typing,
        );
        (sent.is_ok(), typing)
    };
    assert_eq!(typed(TYPING_MIN, "short"), (true, true));
    let second = Duration::from_secs(1);
    assert_eq!(typed(TYPING_MIN - second, "short"), (false, false));
    let long = "line\n".repeat(30);
    assert_eq!(typed(TYPING_MIN, &long), (false, false));
    assert_eq!(typed(Duration::from_secs(40), &long), (true, true));
}

#[test]
fn a_send_waits_for_a_sweep_that_is_closing_tabs() {
    let r = slack_rig();
    send(&r).unwrap();
    r.minutes(STALE_SESSION_MINUTES);
    let (closing_tx, closing) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    r.runner.lock().on_run = Some(Box::new(move |args| {
        if args.join(" ").starts_with("tabs close") {
            closing_tx.send(()).unwrap();
            released.recv().unwrap();
        }
    }));
    let controller = r.controller.clone();
    let sweep = std::thread::spawn(move || controller.sweep_stale_sessions());
    closing.recv().unwrap();
    let (touched_tx, touched) = mpsc::channel();
    let driver = sender(&r, PROFILE);
    let controller = r.controller.clone();
    let send = std::thread::spawn(move || {
        controller.touch_tabs(&driver.session(), &driver.turn());
        touched_tx.send(()).unwrap();
    });
    // A bounded look for a signal that must not come: without the lock it comes at once.
    let early = touched.recv_timeout(Duration::from_millis(200));
    release.send(()).unwrap();
    sweep.join().unwrap();
    send.join().unwrap();
    assert!(early.is_err(), "the send went on while the tab was closed");
}

#[test]
fn a_session_used_again_while_the_sweep_runs_is_not_closed() {
    let r = slack_rig();
    r.controller.check_live(PROFILE, false).unwrap();
    for (session, tab) in [("zptah-a", "tab-a"), ("zptah-b", "tab-b")] {
        r.runner.lock().tabs.push(tab.into());
        r.controller.add_tab(session, "mono", PROFILE, tab);
        r.controller.touch_tabs(session, session);
    }
    r.minutes(STALE_SESSION_MINUTES);
    // While the first is closed, a call of the second starts.
    let controller = r.controller.clone();
    r.runner.lock().on_run = Some(Box::new(move |args| {
        if args.join(" ").starts_with("tabs close tab-a") {
            controller.touch_session("zptah-b", "turn", "mono");
        }
    }));
    r.controller.sweep_stale_sessions();
    assert_eq!(open_tabs(&r), [USER_TAB, "tab-b"]);
}

#[test]
fn no_match_on_the_page_is_a_count_of_zero_and_a_failed_command_an_error() {
    let r = slack_rig();
    let driver = sender(&r, PROFILE);
    driver.ready().unwrap();
    driver.show(URL).unwrap();
    let links = r#"a[href*="thread_ts=1.000002"]"#;
    assert_eq!(driver.count(links), Ok(0));
    r.runner.lock().matches = 3;
    assert_eq!(driver.count(links), Ok(3));
    r.runner.lock().count_fails = true;
    let err = driver.count(links).unwrap_err();
    assert!(err.contains("look for the thread"), "{err}");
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
    assert_eq!(r.runner.count("Page.navigate"), 0);
}

#[test]
fn the_tab_is_closed_when_nothing_was_sent_for_the_stale_time() {
    let r = slack_rig();
    let driver = sender(&r, PROFILE);
    let turn = r.controller.begin_call(&driver.turn());
    send(&r).unwrap();
    r.minutes(STALE_SESSION_MINUTES);
    r.controller.sweep_stale_sessions();
    assert_eq!(tracked(&r), ["tab-fake-1"], "a send is running");
    drop(turn);
    r.controller.turn_ended(&driver.turn());
    r.controller.touch_tabs(&driver.session(), &driver.turn());
    r.minutes(STALE_SESSION_MINUTES - 1);
    r.controller.sweep_stale_sessions();
    assert_eq!(tracked(&r), ["tab-fake-1"], "used not long ago");
    r.minutes(1);
    r.controller.sweep_stale_sessions();
    assert_eq!(open_tabs(&r), [USER_TAB]);
    assert!(tracked(&r).is_empty());
}

#[test]
fn a_tab_left_by_an_earlier_run_is_used_again_by_the_next_send() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("_ardia").join("tabs.json");
    let r = slack_rig();
    sender(&r, PROFILE).keep_tabs_in(Some(&file));
    send(&r).unwrap();

    let next = slack_rig();
    next.runner.lock().tabs.push("tab-fake-1".into());
    {
        let mut st = next.runner.lock();
        st.next_tab = 1;
        st.tab_groups.insert("tab-fake-1".into(), "g-zptah".into());
    }
    sender(&next, PROFILE).keep_tabs_in(Some(&file));
    send(&next).unwrap();
    assert_eq!(open_tabs(&next), [USER_TAB, "tab-fake-1"]);
    assert_eq!(next.runner.count("tabs open"), 0);

    // One unused for more than the stale time is closed, not taken back.
    let late = slack_rig();
    late.runner.lock().tabs.push("tab-fake-1".into());
    {
        let mut st = late.runner.lock();
        st.next_tab = 1;
        st.tab_groups.insert("tab-fake-1".into(), "g-zptah".into());
    }
    late.minutes(STALE_SESSION_MINUTES);
    sender(&late, PROFILE).keep_tabs_in(Some(&file));
    send(&late).unwrap();
    assert_eq!(open_tabs(&late), [USER_TAB, "tab-fake-2"]);
}

#[test]
fn each_profile_keeps_its_own_tab() {
    let r = slack_rig();
    let other = sender(&r, "default");
    for _ in 0..3 {
        send(&r).unwrap();
        other.ready().unwrap();
        other.show(URL).unwrap();
    }
    assert_eq!(r.runner.count("tabs open"), 2, "two Dots in turn");
    assert_eq!(tracked(&r), ["tab-fake-1"]);
    assert_eq!(tracked_in(&r, "default"), ["tab-fake-2"]);
    // The one no longer used closes by itself.
    r.minutes(STALE_SESSION_MINUTES);
    send(&r).unwrap();
    r.controller.sweep_stale_sessions();
    assert!(tracked_in(&r, "default").is_empty());
}

#[test]
fn nothing_is_read_or_typed_when_the_session_left_the_sender_tab() {
    let r = slack_rig();
    let driver = sender(&r, PROFILE);
    driver.ready().unwrap();
    driver.show(URL).unwrap();
    // Ardia moved the session to the user's tab, which shows the same page.
    r.runner.lock().session_tab = Some(USER_TAB.into());
    driver.refs().unwrap_err();
    driver.type_text("@e7", "hello").unwrap_err();
    driver.press("@e7", "Enter").unwrap_err();
    driver.click("@e7").unwrap_err();
    for sent in [
        "--json snapshot",
        "--json type",
        "--json press",
        "--json click",
    ] {
        assert_eq!(r.runner.count(sent), 0, "{sent}");
    }
}

#[test]
fn a_tab_ardia_does_not_list_yet_is_waited_for_and_not_typed_in() {
    let r = slack_rig();
    let driver = sender(&r, PROFILE);
    driver.ready().unwrap();
    driver.show(URL).unwrap();
    r.runner.lock().unlisted = true;
    assert_eq!(driver.refs().unwrap(), Value::Null);
    driver.type_text("@e7", "hello").unwrap_err();
    assert_eq!(r.runner.count("--json type"), 0);
}

#[test]
fn a_send_works_while_the_user_looks_at_the_sender_tab() {
    let r = slack_rig();
    send(&r).unwrap();
    *r.platform.active.lock().unwrap() = true;
    r.runner.lock().user_tab = Some(("tab-fake-1".into(), String::new(), String::new()));
    // The first send opens a second tab, the next one uses it again.
    for loads in [0, 1] {
        let driver = sender(&r, PROFILE);
        driver.ready().unwrap();
        driver.show(URL).unwrap();
        driver.refs().unwrap();
        // Typing goes the same way as every command.
        assert_eq!(driver.count("a"), Ok(0));
        assert_eq!(r.runner.count("Page.navigate"), loads);
        assert_eq!(r.runner.count("cdp --target tab-fake-1"), 0);
        assert_eq!(tracked(&r), ["tab-fake-1", "tab-fake-2"]);
    }
}
