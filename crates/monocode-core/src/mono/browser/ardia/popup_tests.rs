//! Popups a page of the Mono opens (a "Continue with Google" window): whose they are, working in
//! them, the way back to the opener, and that no check is weaker there. The page is the fake one:
//! nothing here touches a real Ardia or logs in anywhere.
use super::act_tests::{act, act_with, blocked, login_page, with_user_tab, Act};
use super::fake_page::{El, Page};
use super::review2_tests::page_with_links;
use super::tests::{wait_until, BOUND_TARGET, PROFILE, USER_TARGET};
use crate::mono::browser::gate::{Origins, Upstream};
use crate::mono::browser::trust::BrowserLevel;
use serde_json::json;

const CHOOSER: &str = "https://accounts.login.example/choose";
const APP_HOME: &str = "https://app.example/files";

fn page(title: &str, elements: Vec<El>) -> Page {
    Page {
        title: title.into(),
        elements,
        ..Page::default()
    }
}

fn button(r: &str, name: &str) -> El {
    El::new(r, "button", name).attr("type", "button")
}

/// A login page whose button opens the account chooser in a popup; choosing the account tells the
/// opener, which moves to the app's home, and closes the popup.
fn login_with_popup(a: &Act, lost: bool) {
    let mut login = login_page();
    login
        .elements
        .push(button("e60", "Continue with Google").attr("opens_popup", CHOOSER));
    let mut account = button("e70", "Test account").attr("logs_in_opener", APP_HOME);
    if lost {
        account = account.attr("reply_is_lost", "1");
    }
    {
        let mut st = a.r.runner.lock();
        st.pages.insert(
            CHOOSER.into(),
            page(
                "Choose an account",
                vec![
                    account,
                    button("e71", "Next page").attr("opens_popup", "https://help.login.example/"),
                ],
            ),
        );
        st.pages.insert(
            APP_HOME.into(),
            page("Files", vec![button("e80", "New file")]),
        );
    }
    a.on(login);
}

fn click(a: &Act, r: &str) -> String {
    let (error, text) = a.call("browser_click", json!({"ref": r}));
    assert!(!error, "{text}");
    text
}
fn tabs(a: &Act, action: &str, tab: &str) -> (bool, String) {
    a.call("browser_tabs", json!({"action": action, "tab": tab}))
}
fn list(a: &Act) -> String {
    tabs(a, "list", "").1
}
/// The next click opens these popups besides what the element does.
fn on_click(a: &Act, hook: impl FnOnce(&mut super::tests::State) + Send + 'static) {
    a.r.runner.lock().on_cmd = Some(("click".into(), Box::new(hook)));
}

// ---- the login flow ----

#[test]
fn a_login_in_a_popup_finishes_and_the_opener_is_logged_in() {
    for lost in [false, true] {
        let a = act_with(BrowserLevel::FullAuto, Origins::new(&[], &[]));
        login_with_popup(&a, lost);
        let text = click(&a, "e60");
        assert!(text.contains("opened a popup: tab POPUP0001"), "{text}");
        assert!(text.contains(CHOOSER), "{text}");
        let listed = list(&a);
        assert!(
            listed.contains("POPUP0001 (popup opened by tab-fake-1)"),
            "{listed}"
        );
        assert!(listed.contains("tab-fake-1 (current)"), "{listed}");

        let (error, text) = tabs(&a, "select", "POPUP0001");
        assert!(!error && text.contains(CHOOSER), "{text}");
        assert!(list(&a).contains("POPUP0001 (popup opened by tab-fake-1) (current)"));
        a.snapshot();
        let text = click(&a, "e70");
        assert!(text.contains("back in tab tab-fake-1"), "{text}");
        assert!(text.contains(&format!("Page URL: {APP_HOME}")), "{text}");

        let (error, text) = a.call("browser_snapshot", json!({}));
        assert!(!error && text.contains("New file"), "{text}");
        let listed = list(&a);
        assert!(!listed.contains("POPUP0001"), "{listed}");
        let st = a.r.runner.lock();
        assert!(st.target_closes.is_empty(), "zptah closed nothing");
        assert_eq!(st.tabs.len(), 1);
        drop(st);
        assert!(a.rows_of("origin_blocked").is_empty());
    }
}

#[test]
fn a_popup_that_closes_between_calls_leads_back_and_a_step_meant_for_it_is_not_run() {
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e60");
    tabs(&a, "select", "POPUP0001");
    a.snapshot();
    a.r.runner.lock().popups.clear();
    let sent = a.sent().len();
    let (error, text) = a.call("browser_press", json!({"key": "Enter"}));
    assert!(error && text.contains("Not done"), "{text}");
    assert!(text.contains("back in tab tab-fake-1"), "{text}");
    assert_eq!(a.sent().len(), sent, "no key went to the opener");
    // The next call is an ordinary one in the opener.
    let (error, text) = a.call("browser_snapshot", json!({"interactive": true}));
    assert!(!error && text.contains("Continue with Google"), "{text}");
    assert!(!text.contains("### Popups"), "told once: {text}");

    // A read is run in the opener, and says so.
    let b = act();
    login_with_popup(&b, false);
    click(&b, "e60");
    tabs(&b, "select", "POPUP0001");
    b.r.runner.lock().popups.clear();
    let (error, text) = b.call("browser_snapshot", json!({"interactive": true}));
    assert!(!error && text.contains("back in tab tab-fake-1"), "{text}");
}

// ---- when and how a popup appears ----

#[test]
fn a_popup_on_about_blank_is_seen_and_followed_to_its_address() {
    let a = act();
    login_with_popup(&a, false);
    on_click(&a, |st| {
        st.popups.push(("POPUPBLANK".into(), "about:blank".into()))
    });
    let text = click(&a, "e9");
    assert!(text.contains("tab POPUPBLANK (about:blank)"), "{text}");
    assert!(list(&a).contains("POPUPBLANK (popup opened by tab-fake-1) [no address yet]"));
    // Nothing is done in it while no site is known.
    tabs(&a, "select", "POPUPBLANK");
    a.r.runner.lock().page = page("", vec![button("e90", "Pay now")]);
    a.snapshot();
    let sent = a.sent().len();
    let (error, text) = a.call("browser_click", json!({"ref": "e90"}));
    assert!(error && text.contains("no address yet"), "{text}");
    assert_eq!(a.sent().len(), sent);
    tabs(&a, "select", "tab-fake-1");
    a.r.runner.lock().popups[0].1 = CHOOSER.into();
    let (error, text) = tabs(&a, "select", "POPUPBLANK");
    assert!(!error && text.contains(CHOOSER), "{text}");
}

#[test]
fn a_late_popup_is_reported_by_the_click_or_by_the_next_call() {
    // Within the looks of the click itself (the first read is the one before the click).
    let a = act();
    login_with_popup(&a, false);
    on_click(&a, |st| {
        st.late_popups = vec![(3, "POPUPLATE1".into(), CHOOSER.into())]
    });
    let text = click(&a, "e9");
    assert!(text.contains("tab POPUPLATE1"), "{text}");

    // After the click returned: the next call tells.
    let b = act();
    login_with_popup(&b, false);
    let text = click(&b, "e9");
    assert!(!text.contains("popup"), "{text}");
    b.r.runner
        .lock()
        .popups
        .push(("POPUPLATE2".into(), CHOOSER.into()));
    let listed = list(&b);
    assert!(
        listed.contains("opened a popup: tab POPUPLATE2"),
        "{listed}"
    );
    assert!(
        listed.contains("- POPUPLATE2 (popup opened by tab-fake-1)"),
        "{listed}"
    );
}

#[test]
fn a_popup_long_after_the_act_is_not_taken() {
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e9");
    a.r.minutes(2);
    // The user clicked in the Mono's tab: the opener alone proves nothing.
    a.r.runner
        .lock()
        .popups
        .push(("POPUPUSER1".into(), "https://private.example/".into()));
    let listed = list(&a);
    assert!(listed.contains("left it alone"), "{listed}");
    assert!(
        !listed.contains("POPUPUSER1") && !listed.contains("private.example"),
        "{listed}"
    );
    let (error, _) = tabs(&a, "select", "POPUPUSER1");
    assert!(error);
    a.up.end_conversation(0);
    assert_eq!(a.r.runner.lock().popups.len(), 1, "it stays open");
}

#[test]
fn a_window_with_no_opener_is_left_alone_and_the_mono_told() {
    let a = act();
    let mut page = page_with_links();
    page.elements.push(
        button("e61", "Open without opener")
            .attr("opens_popup", "https://private.example/")
            .attr("noopener", "1"),
    );
    a.on(page);
    let text = click(&a, "e61");
    assert!(text.contains("left it alone"), "{text}");
    assert!(!text.contains("private.example"), "{text}");
    let (error, text) = tabs(&a, "select", "POPUP0001");
    assert!(
        error && text.contains("not one this conversation opened"),
        "{text}"
    );
    assert!(a.r.runner.lock().target_closes.is_empty());
}

#[test]
fn several_popups_and_a_popup_of_a_popup_belong_to_the_conversation() {
    let a = act();
    login_with_popup(&a, false);
    on_click(&a, |st| {
        st.popups.push(("POPUPSECOND".into(), CHOOSER.into()));
        // Opened by the first popup itself, in the same act.
        st.popups
            .push(("POPUPCHILD".into(), "https://child.example/".into()));
        st.popup_openers
            .insert("POPUPCHILD".into(), "POPUPSECOND".into());
    });
    let text = click(&a, "e9");
    assert!(text.contains("tab POPUPSECOND"), "{text}");
    assert!(
        text.contains("tab POPUPCHILD (https://child.example/), opened by tab POPUPSECOND"),
        "{text}"
    );
    // One the Mono opens from a popup.
    tabs(&a, "select", "POPUPSECOND");
    a.snapshot();
    let text = click(&a, "e71");
    assert!(text.contains("opened by tab POPUPSECOND"), "{text}");
    let grandchild = a.r.runner.lock().popups.last().unwrap().0.clone();
    let (error, text) = tabs(&a, "select", &grandchild);
    assert!(!error, "{text}");
    // It closes together with the popup that opened it: back to the nearest tab still there.
    a.r.runner
        .lock()
        .popups
        .retain(|(id, _)| *id == "POPUPCHILD");
    let (error, text) = a.call("browser_snapshot", json!({"interactive": true}));
    assert!(!error && text.contains("back in tab tab-fake-1"), "{text}");
    assert!(list(&a).contains("POPUPCHILD"));
}

#[test]
fn the_tab_limit_counts_popups_and_one_too_many_is_closed() {
    let a = act();
    login_with_popup(&a, false);
    on_click(&a, |st| {
        for n in 1..=8 {
            st.popups
                .push((format!("POPUPMANY{n}"), "https://many.example/".into()));
        }
    });
    let text = click(&a, "e9");
    assert_eq!(text.matches("opened a popup: tab").count(), 7, "{text}");
    assert!(text.contains("already has 8 tabs"), "{text}");
    assert_eq!(a.r.runner.lock().target_closes, ["POPUPMANY8"]);
    let (error, text) = a.call("browser_open", json!({"url": "https://example.com/"}));
    assert!(error && text.contains("8 tabs open"), "{text}");
}

// ---- tabs that are not the conversation's ----

#[test]
fn a_tab_of_the_user_or_of_another_conversation_is_never_taken() {
    let a = act();
    login_with_popup(&a, false);
    with_user_tab(&a, "https://docs.example/page");
    on_click(&a, |st| {
        for (id, opener) in [
            ("USERTAB1", ""),
            ("USERTAB2", "TARGETUSER1"),
            ("OTHERCONV", BOUND_TARGET),
        ] {
            st.popups
                .push((id.into(), "https://private.example/".into()));
            st.popup_openers.insert(id.into(), opener.into());
        }
    });
    // Even with the right opener: another conversation has it already.
    a.r.controller.add_popup(
        "zptah-other-1",
        "other",
        super::controller::Popup {
            target: "OTHERCONV".into(),
            app_tab: None,
            opener: "tab-other".into(),
            profile: PROFILE.into(),
        },
    );
    let text = click(&a, "e9");
    assert!(text.contains("left it alone"), "{text}");
    assert!(!text.contains("private.example"), "{text}");
    let listed = list(&a);
    for id in ["USERTAB1", "USERTAB2", "OTHERCONV"] {
        assert!(!listed.contains(id), "{listed}");
        for action in ["select", "close"] {
            let (error, text) = tabs(&a, action, id);
            assert!(error, "{action} {id}: {text}");
        }
        assert_eq!(a.r.runner.count(&format!("--json tab {id}")), 0);
    }
    a.up.end_conversation(0);
    assert!(a.r.runner.lock().target_closes.is_empty());
}

#[test]
fn in_the_users_own_tab_only_a_popup_of_the_act_itself_is_taken() {
    let a = act();
    a.on_login();
    with_user_tab(&a, "https://docs.example/page");
    let (error, text) = a.call("browser_tabs", json!({"action": "adopt_active"}));
    assert!(!error, "{text}");
    a.snapshot();
    on_click(&a, |st| {
        st.popups.push(("POPUPACT".into(), CHOOSER.into()));
        st.popup_openers
            .insert("POPUPACT".into(), USER_TARGET.into());
    });
    let text = click(&a, "e9");
    assert!(text.contains("tab POPUPACT"), "{text}");
    // Right after the act, but the user works in that tab too.
    user_popup(&a, "POPUPUSER2", USER_TARGET);
    let listed = list(&a);
    assert!(
        listed.contains("POPUPACT (popup opened by tab-user-1)"),
        "{listed}"
    );
    assert!(!listed.contains("POPUPUSER2"), "{listed}");
}

/// The user opens a window by hand from the tab with this target id.
fn user_popup(a: &Act, id: &str, opener: &str) {
    let mut st = a.r.runner.lock();
    st.popups
        .push((id.into(), "https://private.example/".into()));
    st.popup_openers.insert(id.into(), opener.into());
}

#[test]
fn an_act_that_was_refused_does_not_make_the_users_next_popup_the_monos() {
    for own in [true, false] {
        let a = act();
        a.on_login();
        let mut opener = BOUND_TARGET;
        if !own {
            with_user_tab(&a, "https://docs.example/page");
            let (error, text) = a.call("browser_tabs", json!({"action": "adopt_active"}));
            assert!(!error, "{text}");
            a.snapshot();
            opener = USER_TARGET;
        }
        a.r.runner.lock().act_error = Some("The element is covered".into());
        let (error, text) = a.call("browser_click", json!({"ref": "e9"}));
        assert!(error && text.contains("covered"), "{text}");
        user_popup(&a, "POPUPUSER3", opener);
        let listed = list(&a);
        assert!(!listed.contains("POPUPUSER3"), "own tab {own}: {listed}");
        a.up.end_conversation(0);
        assert_eq!(a.r.runner.lock().popups.len(), 1, "own tab {own}");
    }
}

#[test]
fn a_refused_act_keeps_the_popup_of_the_act_before_it() {
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e9");
    a.r.runner.lock().act_error = Some("The element is covered".into());
    let (error, _) = a.call("browser_click", json!({"ref": "e9"}));
    assert!(error);
    a.r.runner
        .lock()
        .popups
        .push(("POPUPSLOW".into(), CHOOSER.into()));
    assert!(list(&a).contains("POPUPSLOW (popup opened by tab-fake-1)"));
}

#[test]
fn a_reload_meant_for_a_popup_that_closed_during_its_card_runs_nowhere() {
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e60");
    tabs(&a, "select", "POPUP0001");
    a.r.runner.lock().nav_history = Some((0, vec![(CHOOSER.into(), "form_submit".into())]));
    let runner = a.r.runner.clone();
    *a.on_card.lock().unwrap() = Some(Box::new(move || runner.lock().popups.clear()));
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(error && text.contains("back in tab tab-fake-1"), "{text}");
    assert_eq!(a.cards().len(), 1);
    assert_eq!(a.r.runner.count("--json reload"), 0);
}

#[test]
fn a_popup_the_user_opens_after_the_turn_or_a_stop_is_theirs() {
    for stop in [false, true] {
        let a = act();
        login_with_popup(&a, false);
        click(&a, "e9");
        let before = a.r.runner.count("Target.getTargets");
        if stop {
            a.up.stop_turn(0);
        } else {
            a.up.run_ended(0);
            assert!(wait_until(|| a.r.runner.count("Target.getTargets") > before));
        }
        // "Please log in yourself": the user clicks in the Mono's tab and answers.
        user_popup(&a, "POPUPUSER4", BOUND_TARGET);
        a.up.run_ended(0);
        a.up.run_started_by(0, "I did it, go on", true);
        let listed = list(&a);
        assert!(!listed.contains("POPUPUSER4"), "stop {stop}: {listed}");
        a.up.end_conversation(0);
        let st = a.r.runner.lock();
        assert!(st.target_closes.is_empty(), "stop {stop}");
        assert_eq!(st.popups.len(), 1, "stop {stop}");
    }
}

#[test]
fn adopt_active_never_takes_a_popup_nor_a_tab_that_left_the_approved_site() {
    let a = act();
    login_with_popup(&a, false);
    a.r.runner
        .lock()
        .popup_app_tabs
        .insert("POPUP0001".into(), "tab-popup-1".into());
    click(&a, "e60");
    tabs(&a, "select", "POPUP0001");
    a.r.runner.lock().user_tab = Some(("tab-popup-1".into(), CHOOSER.into(), "Choose".into()));
    let (error, text) = a.call("browser_tabs", json!({"action": "adopt_active"}));
    assert!(error && text.contains("one zptah opened"), "{text}");
    assert!(a.cards().is_empty());

    // The user's tab goes elsewhere while the card is open.
    let b = act();
    b.on_login();
    with_user_tab(&b, "https://docs.example/page");
    let runner = b.r.runner.clone();
    *b.on_card.lock().unwrap() = Some(Box::new(move || {
        runner.lock().user_tab = Some((
            "tab-user-1".into(),
            "https://mail.example/inbox".into(),
            "Inbox".into(),
        ));
    }));
    let (error, text) = b.call("browser_tabs", json!({"action": "adopt_active"}));
    assert!(error && text.contains("another site"), "{text}");
    assert!(!list(&b).contains("tab-user-1"));
}

// ---- the checks inside a popup ----

#[test]
fn a_popup_on_a_blocked_page_is_closed_whenever_it_gets_there() {
    let bank = "https://bank.example";
    let a = act_with(BrowserLevel::FullAuto, blocked(bank));
    login_with_popup(&a, false);
    on_click(&a, |st| {
        st.popups
            .push(("POPUPBLOCKED".into(), "https://bank.example/login".into()))
    });
    let text = click(&a, "e9");
    assert!(text.contains("may not use that page"), "{text}");
    assert_eq!(a.r.runner.lock().target_closes, ["POPUPBLOCKED"]);
    // One that goes there later.
    click(&a, "e60");
    let id = a.r.runner.lock().popups[0].0.clone();
    tabs(&a, "select", &id);
    a.r.runner.lock().url = "https://bank.example/login".into();
    let (error, text) = a.call("browser_press", json!({"key": "Enter"}));
    assert!(error && text.contains("back in tab tab-fake-1"), "{text}");
    assert!(a.r.runner.lock().popups.is_empty());
    assert!(a.rows_of("origin_blocked").len() >= 2);
}

#[test]
fn a_payment_and_a_password_in_a_popup_meet_the_same_rules() {
    let a = act_with(BrowserLevel::FullAuto, Origins::new(&[], &[]));
    login_with_popup(&a, false);
    let mut form = login_page();
    form.elements.push(button("e91", "Pay $49.00 now"));
    a.r.runner
        .lock()
        .pages
        .insert("https://shop.example/checkout".into(), form);
    on_click(&a, |st| {
        st.popups
            .push(("POPUPPAY".into(), "https://shop.example/checkout".into()))
    });
    click(&a, "e9");
    tabs(&a, "select", "POPUPPAY");
    a.snapshot();
    let cards = a.cards().len();
    click(&a, "e91");
    assert_eq!(a.cards().len(), cards + 1, "a payment asks at Full auto");
    // The password field of the login form.
    let password = login_page()
        .elements
        .iter()
        .find(|e| e.attrs.get("type").map(String::as_str) == Some("password"))
        .map(|e| e.r.clone())
        .expect("a password field");
    let (error, text) = a.call("browser_fill", json!({"ref": password, "text": "hunter2"}));
    assert!(error, "{text}");
    assert!(a.sent().iter().all(|c| c[0] != "fill"));
}

#[test]
fn a_popup_that_never_was_selected_is_not_taken_as_the_users_tab() {
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e60");
    // `windows` names no target id: only the bind tells that this tab is the popup.
    a.r.controller.add_popup(
        "zptah-other-2",
        "other",
        super::controller::Popup {
            target: USER_TARGET.into(),
            app_tab: None,
            opener: "tab-other".into(),
            profile: PROFILE.into(),
        },
    );
    with_user_tab(&a, "https://docs.example/page");
    let (error, text) = a.call("browser_tabs", json!({"action": "adopt_active"}));
    assert!(error && text.contains("is a popup"), "{text}");
    assert!(!list(&a).contains("tab-user-1"));
}

#[test]
fn a_popup_with_no_address_can_be_selected_and_stays_open() {
    for url in ["", "about:blank#login"] {
        let a = act();
        login_with_popup(&a, false);
        on_click(&a, move |st| {
            st.popups.push(("POPUPEMPTY".into(), url.into()))
        });
        click(&a, "e9");
        let (error, text) = tabs(&a, "select", "POPUPEMPTY");
        assert!(!error, "{url:?}: {text}");
        assert!(a.r.runner.lock().target_closes.is_empty(), "{url:?}");
        assert!(list(&a).contains("POPUPEMPTY"), "{url:?}");
    }
}

#[test]
fn a_popup_that_closes_while_the_card_waits_gets_nothing_sent_elsewhere() {
    let a = act();
    login_with_popup(&a, false);
    let mut form = login_page();
    form.elements.push(button("e91", "Pay $49.00 now"));
    a.r.runner
        .lock()
        .pages
        .insert("https://shop.example/checkout".into(), form);
    on_click(&a, |st| {
        st.popups
            .push(("POPUPPAY".into(), "https://shop.example/checkout".into()))
    });
    click(&a, "e9");
    tabs(&a, "select", "POPUPPAY");
    a.snapshot();
    let sent = a.sent().len();
    let runner = a.r.runner.clone();
    *a.on_card.lock().unwrap() = Some(Box::new(move || runner.lock().popups.clear()));
    let (error, text) = a.call("browser_click", json!({"ref": "e91"}));
    assert!(error, "{text}");
    assert_eq!(a.sent().len(), sent, "nothing was sent: {text}");
    let (error, text) = a.call("browser_snapshot", json!({"interactive": true}));
    assert!(!error && text.contains("Continue with Google"), "{text}");
}

#[test]
fn reloading_a_popup_a_payment_form_opened_asks_and_an_ordinary_one_does_not() {
    let answer = "https://pay.example/3ds";
    for (transition, asks) in [("form_submit", true), ("link", false)] {
        let a = act_with(BrowserLevel::FullAuto, Origins::new(&[], &[]));
        login_with_popup(&a, false);
        let mut form = login_page();
        form.elements
            .push(button("e91", "Pay $49.00 now").attr("opens_popup", answer));
        a.r.runner
            .lock()
            .pages
            .insert("https://shop.example/checkout".into(), form);
        let (error, text) = a.call(
            "browser_open",
            json!({"url": "https://shop.example/checkout"}),
        );
        assert!(!error, "{text}");
        a.r.runner.lock().page = {
            let mut form = login_page();
            form.elements
                .push(button("e91", "Pay $49.00 now").attr("opens_popup", answer));
            form
        };
        a.snapshot();
        let text = click(&a, "e91");
        assert!(text.contains("opened a popup"), "{text}");
        let id = a.r.runner.lock().popups[0].0.clone();
        tabs(&a, "select", &id);
        a.r.runner.lock().nav_history = Some((0, vec![(answer.into(), transition.into())]));
        let cards = a.cards().len();
        a.call("browser_reload", json!({}));
        assert_eq!(a.cards().len() - cards, usize::from(asks), "{transition}");
        // The history calls the entry `reload` from now on: the answer stays the same.
        a.r.runner.lock().nav_history = Some((0, vec![(answer.into(), "reload".into())]));
        let cards = a.cards().len();
        a.call("browser_reload", json!({}));
        assert_eq!(a.cards().len() - cards, usize::from(asks), "{transition}");
    }
}

#[test]
fn a_trusted_site_in_a_popup_stays_automatic_except_a_known_payment() {
    let a = act();
    a.up.set_trusted_origins(&["https://drive.example".to_owned()]);
    login_with_popup(&a, false);
    a.r.runner.lock().pages.insert(
        "https://drive.example/pick".into(),
        page(
            "Drive",
            vec![
                button("e95", "Delete file"),
                button("e96", "Pay $49.00 now"),
            ],
        ),
    );
    on_click(&a, |st| {
        st.popups
            .push(("POPUPDRIVE".into(), "https://drive.example/pick".into()))
    });
    click(&a, "e9");
    tabs(&a, "select", "POPUPDRIVE");
    a.snapshot();
    let cards = a.cards().len();
    click(&a, "e95");
    assert_eq!(a.cards().len(), cards, "trusted: no card");
    a.snapshot();
    click(&a, "e96");
    assert_eq!(a.cards().len(), cards + 1, "a known payment asks");
}

// ---- cleanup ----

#[test]
fn turning_the_browser_off_closes_a_late_popup_too() {
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e9");
    a.r.runner
        .lock()
        .popups
        .push(("POPUPLATE6".into(), CHOOSER.into()));
    a.up.end_mono_in_background();
    assert!(wait_until(|| {
        let st = a.r.runner.lock();
        st.popups.is_empty() && st.tabs.is_empty()
    }));
}

#[test]
fn a_changed_profile_closes_popups_also_a_late_one() {
    use super::upstream::Config;
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e60");
    a.r.runner
        .lock()
        .popups
        .push(("POPUPLATE5".into(), CHOOSER.into()));
    a.up.configure(Config {
        profiles: Vec::new(),
        profile: "another-profile".into(),
        ..Config::default()
    });
    assert!(wait_until(|| {
        let st = a.r.runner.lock();
        st.popups.is_empty() && st.tabs.is_empty()
    }));
}

#[test]
fn ending_the_conversation_closes_its_popups_also_a_late_one() {
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e60");
    a.r.runner
        .lock()
        .popups
        .push(("POPUPLATE3".into(), "about:blank".into()));
    a.up.end_conversation(0);
    let st = a.r.runner.lock();
    assert!(st.popups.is_empty(), "{:?}", st.popups);
    assert!(st.tabs.is_empty());
}

#[test]
fn a_popup_after_the_turn_ended_is_still_collected() {
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e9");
    a.r.runner
        .lock()
        .popups
        .push(("POPUPLATE4".into(), CHOOSER.into()));
    a.up.run_ended(0);
    assert!(wait_until(|| a.rows_of("popup_opened").len() == 1));
    a.r.minutes(5);
    assert!(list(&a).contains("POPUPLATE4 (popup opened by"));
}

#[test]
fn ending_the_mono_closes_popups_and_one_that_stays_open_is_tried_again() {
    let a = act();
    login_with_popup(&a, false);
    click(&a, "e60");
    a.r.runner.lock().close_target_fails = true;
    a.r.controller.end_mono(&a.mono, None);
    assert!(
        a.r.runner.lock().tabs.is_empty(),
        "its tabs close all the same"
    );
    assert_eq!(a.r.runner.lock().popups.len(), 1);
    a.r.runner.lock().close_target_fails = false;
    a.r.controller.sweep_stale_sessions();
    assert!(a.r.runner.lock().popups.is_empty());
}

#[test]
fn an_ordinary_click_is_not_slowed_when_the_page_changed() {
    let a = act();
    let mut page = login_page();
    page.elements
        .push(button("e62", "Go").attr("navigates_to", "https://app.example/next"));
    a.on(page);
    let before = a.r.runner.count("Target.getTargets");
    click(&a, "e62");
    assert_eq!(a.r.runner.count("Target.getTargets") - before, 2);
}

#[test]
fn a_flow_that_was_refused_midway_keeps_the_popup_of_the_steps_that_ran() {
    for (steps, ours) in [
        (
            json!([{"seq": 1, "ok": true}, {"seq": 2, "ok": false}]),
            true,
        ),
        (json!([{"seq": 1, "ok": false}]), false),
        (json!([]), false),
        (json!(null), false),
    ] {
        let a = super::flow_tests::flow_act();
        a.r.runner.lock().flow_run_refused = Some(steps.clone());
        let (error, text) = super::flow_tests::run(&a, json!({"name": super::flow_tests::NAME}));
        assert!(error && text.contains("a step failed"), "{text}");
        // It appears after the one look of the refused call.
        a.r.runner
            .lock()
            .popups
            .push(("POPUPSLOW".into(), CHOOSER.into()));
        assert_eq!(
            list(&a).contains("POPUPSLOW (popup opened by"),
            ours,
            "{steps}"
        );
    }
}
