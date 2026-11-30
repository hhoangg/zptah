//! Ardia never comes to the front because of zptah: a window made for a new tab (or by the
//! launch) is hidden again when zptah owns Ardia, the focus goes back to the application the user
//! was in, and these doings of zptah's own never make Ardia "the user's" (which would stop the
//! idle quit). Fake platform and fake `ardia`: no real app, no timing.
use super::tests::{
    call, launched, no_limits, rig, rig_with, upstream, Rig, ARDIA_APP, PROFILE, USER_APP,
};
use super::{IdleOutcome, Owner};
use crate::mono::browser::gate::Upstream;
use serde_json::json;
use std::sync::atomic::Ordering;

fn window_opened() -> String {
    json!({"event": "window.opened", "data": {}}).to_string()
}
fn app_activated() -> String {
    json!({"event": "app.activated", "data": {}}).to_string()
}

/// The next `tabs open` shows an Ardia window, takes the focus, and says so on the event stream.
fn open_shows_a_window(r: &Rig) {
    let platform = r.platform.clone();
    let controller = r.controller.clone();
    r.runner.lock().on_open = Some(Box::new(move || {
        platform.ardia_comes_forward();
        controller.note_event(&window_opened());
        controller.note_event(&app_activated());
    }));
}

fn front(r: &Rig) -> Option<i32> {
    *r.platform.front.lock().unwrap()
}

#[test]
fn a_tab_open_that_shows_a_window_of_an_ardia_zptah_started_hides_it_again() {
    let r = rig(false);
    launched(&r);
    // Past the restore grace, so a window or an activation would count as the user's.
    r.minutes(1);
    let up = upstream(&r, no_limits(), None);
    open_shows_a_window(&r);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    assert_eq!(r.platform.hides.load(Ordering::SeqCst), 1);
    assert_eq!(*r.platform.hidden.lock().unwrap(), Some(true));
    assert_eq!(
        front(&r),
        Some(USER_APP),
        "the user's application is in front"
    );
    assert_ne!(front(&r), Some(ARDIA_APP));
    assert_eq!(
        r.controller.owner(),
        Owner::Zptah,
        "its own window is not the user"
    );
    // Still ours: the idle quit works.
    up.run_ended(0);
    r.minutes(20);
    assert_eq!(r.controller.idle_tick(), IdleOutcome::Quit);
}

#[test]
fn the_tab_opens_in_the_mono_profile_and_never_asks_to_be_shown() {
    let r = rig(false);
    launched(&r);
    let up = upstream(&r, no_limits(), None);
    call(&up, "browser_open", json!({"url": "https://example.com"}));
    let calls = r.runner.lock().calls.clone();
    let open = calls
        .iter()
        .find(|c| c.iter().any(|a| a == "open") && c.iter().any(|a| a == "tabs"))
        .unwrap_or_else(|| panic!("no tabs open in {calls:?}"));
    let at = open.iter().position(|a| a == "--profile").unwrap();
    assert_eq!(open[at + 1], PROFILE);
    assert!(
        !calls.iter().flatten().any(|a| a.contains("activate")),
        "{calls:?}"
    );
    assert_eq!(
        r.platform.hides.load(Ordering::SeqCst),
        0,
        "nothing was shown"
    );
    assert!(r.platform.activations.lock().unwrap().is_empty());
}

#[test]
fn an_ardia_the_user_runs_is_never_hidden_but_does_not_keep_the_focus() {
    // Already running when zptah needs it: the user's.
    let r = rig(true);
    *r.platform.hidden.lock().unwrap() = Some(false);
    r.controller.ensure_live(PROFILE).unwrap();
    assert_eq!(r.controller.owner(), Owner::User);
    let up = upstream(&r, no_limits(), None);
    open_shows_a_window(&r);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    assert_eq!(
        r.platform.hides.load(Ordering::SeqCst),
        0,
        "their window stays"
    );
    assert_eq!(*r.platform.hidden.lock().unwrap(), Some(false));
    assert_eq!(*r.platform.activations.lock().unwrap(), vec![USER_APP]);
    assert_eq!(front(&r), Some(USER_APP));
    assert_eq!(r.controller.owner(), Owner::User);
}

#[test]
fn an_ardia_the_user_already_has_in_front_is_left_in_front() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    r.platform.ardia_comes_forward();
    let up = upstream(&r, no_limits(), None);
    call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(r.platform.activations.lock().unwrap().is_empty());
    assert_eq!(front(&r), Some(ARDIA_APP));
}

#[test]
fn a_launch_that_opens_a_window_leaves_ardia_hidden_and_behind() {
    let r = rig_with(false, |p| p.launch_shows = true);
    launched(&r);
    assert_eq!(r.platform.hides.load(Ordering::SeqCst), 1);
    assert_eq!(*r.platform.hidden.lock().unwrap(), Some(true));
    assert_eq!(front(&r), Some(USER_APP));
    assert_eq!(r.controller.owner(), Owner::Zptah);
}

#[test]
fn events_from_the_call_are_ignored_but_a_later_user_activation_still_counts() {
    let r = rig(false);
    launched(&r);
    r.minutes(1);
    let up = upstream(&r, no_limits(), None);
    open_shows_a_window(&r);
    call(&up, "browser_open", json!({"url": "https://example.com"}));
    // A late echo of the same window, right after the call.
    r.controller.note_event(&app_activated());
    assert_eq!(r.controller.owner(), Owner::Zptah);
    // Minutes later the user really brings Ardia forward.
    r.minutes(1);
    r.controller.note_event(&app_activated());
    assert_eq!(r.controller.owner(), Owner::User);
}

#[test]
fn a_window_shown_after_the_launch_answered_is_hidden_again_when_its_event_arrives() {
    let r = rig(false);
    launched(&r);
    // Ardia restores a window a moment after it answered: the call is long over.
    assert_eq!(r.platform.hides.load(Ordering::SeqCst), 0);
    r.platform.ardia_comes_forward();
    r.controller.note_event(&window_opened());
    r.controller.note_event(&app_activated());
    assert_eq!(*r.platform.hidden.lock().unwrap(), Some(true));
    assert_eq!(front(&r), Some(USER_APP), "the focus went back");
    assert_eq!(r.controller.owner(), Owner::Zptah, "it is not the user's");
}

#[test]
fn a_window_shown_just_after_a_tab_open_returned_is_hidden_again_by_its_event() {
    let r = rig(false);
    launched(&r);
    r.minutes(1);
    let up = upstream(&r, no_limits(), None);
    call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert_eq!(r.platform.hides.load(Ordering::SeqCst), 0);
    // The window shows after the call, inside the quiet moment.
    r.platform.ardia_comes_forward();
    r.controller.note_event(&window_opened());
    assert_eq!(r.platform.hides.load(Ordering::SeqCst), 1);
    assert_eq!(front(&r), Some(USER_APP));
    assert_eq!(r.controller.owner(), Owner::Zptah);
}

#[test]
fn an_ardia_the_user_brings_forward_is_never_hidden_or_refocused_away_from() {
    let r = rig(false);
    launched(&r);
    assert_eq!(
        r.controller.focus_guards(),
        0,
        "no guard outlives the launch"
    );
    // Long after the launch and the quiet moment: the user clicks Ardia.
    r.minutes(1);
    r.platform.ardia_comes_forward();
    r.controller.note_event(&app_activated());
    assert_eq!(r.controller.owner(), Owner::User);
    assert_eq!(r.platform.hides.load(Ordering::SeqCst), 0);
    assert!(r.platform.activations.lock().unwrap().is_empty());
    // A tab open now leaves the window and the focus where the user put them.
    let up = upstream(&r, no_limits(), None);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com"}));
    assert!(!error, "{text}");
    assert_eq!(r.platform.hides.load(Ordering::SeqCst), 0);
    assert!(r.platform.activations.lock().unwrap().is_empty());
    assert_eq!(front(&r), Some(ARDIA_APP));
}

#[test]
fn the_focus_guard_is_released_when_the_work_panics() {
    let r = rig(false);
    launched(&r);
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        r.controller.keep_focus(|| panic!("boom"))
    }));
    assert!(caught.is_err());
    assert_eq!(r.controller.focus_guards(), 0);
}

#[test]
fn a_users_ardia_in_front_is_not_pulled_away_by_a_stale_target_when_a_window_opens() {
    let r = rig(true);
    r.controller.ensure_live(PROFILE).unwrap();
    let up = upstream(&r, no_limits(), None);
    // A first call while the user is elsewhere remembers that application.
    call(&up, "browser_open", json!({"url": "https://example.com"}));
    // The user then works in their own Ardia, which is in front for the next call.
    r.platform.ardia_comes_forward();
    open_shows_a_window(&r);
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.net"}));
    assert!(!error, "{text}");
    assert!(r.platform.activations.lock().unwrap().is_empty());
    assert_eq!(r.platform.hides.load(Ordering::SeqCst), 0);
    assert_eq!(front(&r), Some(ARDIA_APP));
}

#[test]
fn after_the_user_takes_ardia_in_the_grace_a_window_event_hands_nothing_back() {
    let r = rig(false);
    launched(&r);
    // Right after the launch the user clicks Ardia.
    r.platform.ardia_comes_forward();
    r.controller.note_event(&app_activated());
    assert_eq!(r.controller.owner(), Owner::User);
    // A window of Ardia then opens inside the restore grace: not zptah's to put right.
    r.controller.note_event(&window_opened());
    assert!(r.platform.activations.lock().unwrap().is_empty());
    assert_eq!(r.platform.hides.load(Ordering::SeqCst), 0);
    assert_eq!(front(&r), Some(ARDIA_APP));
}
