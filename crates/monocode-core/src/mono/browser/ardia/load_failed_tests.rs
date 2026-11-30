//! A page that did not load (Chromium's error page) or has not committed yet is not a page this
//! Mono may not use: it is a failed load, never a halt. Pages that really are off limits still
//! halt the tab.
use super::act_tests::{act, act_with, login_page, with_user_tab};
use super::fake_page::El;
use super::tests::*;
use serde_json::{json, Value};

const ERROR_PAGE: &str = "chrome-error://chromewebdata/";
const REFUSED: &str = "This is a browser page (or a file): zptah never reads it.";

fn rows(database: std::path::PathBuf) -> Vec<crate::mono::browser::AuditEntry> {
    crate::mono::browser::MonoBrowserStore::at(database).recent("mono-1", 50)
}

#[test]
fn an_empty_or_blank_bind_url_is_waited_for_until_the_page_commits() {
    for first in [json!(""), Value::Null, json!("about:blank")] {
        let (_dir, database) = audit_database();
        let r = rig(true);
        let up = upstream(&r, no_limits(), Some(database.clone()));
        up.note_user_domain(0, "https://example.com");
        {
            let mut st = r.runner.lock();
            st.bind_url = Some(first.clone());
            st.get_urls = [Value::Null, json!("https://example.com/")].into();
        }
        let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com/"}));
        assert!(!error, "{first}: {text}");
        assert!(text.contains("- Page URL: https://example.com/"), "{text}");
        assert_eq!(r.runner.count("get url"), 2, "{first}");
        assert!(rows(database)
            .iter()
            .all(|row| row.tool != "origin_blocked"));
        // Not halted: the tab keeps working.
        let (error, text) = call(&up, "browser_read", json!({}));
        assert!(!error, "{text}");
    }
}

#[test]
fn a_page_that_never_commits_closes_its_own_tab_and_does_not_halt() {
    let (_dir, database) = audit_database();
    let r = rig(true);
    let up = upstream(&r, no_limits(), Some(database.clone()));
    up.note_user_domain(0, "https://example.com");
    r.runner.lock().bind_url = Some(json!(""));
    r.runner.lock().get_urls = (0..100).map(|_| json!("")).collect();
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com/"}));
    assert!(error, "{text}");
    assert!(text.contains("did not load"), "{text}");
    assert!(
        !text.contains("browser page") && !text.contains("Stopped"),
        "{text}"
    );
    assert!(r.runner.lock().tabs.is_empty(), "the own tab is closed");
    assert_eq!(r.runner.count("tabs close"), 1);
    let rows = rows(database);
    assert!(rows.iter().any(|row| row.tool == "load_failed"));
    assert!(rows.iter().all(|row| row.tool != "origin_blocked"));
    // The next open in the same turn is allowed.
    {
        let mut st = r.runner.lock();
        st.bind_url = None;
        st.get_urls.clear();
    }
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com/"}));
    assert!(!error, "{text}");
}

#[test]
fn an_error_page_after_open_is_a_load_failure_and_the_new_tab_is_closed() {
    let (_dir, database) = audit_database();
    let r = rig(true);
    let up = upstream(&r, no_limits(), Some(database.clone()));
    up.note_user_domain(0, "https://vnexpress.net");
    r.runner.lock().bind_url = Some(json!(ERROR_PAGE));
    let (error, text) = call(
        &up,
        "browser_open",
        json!({"url": "https://vnexpress.net/"}),
    );
    assert!(error, "{text}");
    assert!(text.contains("The page did not load"), "{text}");
    assert!(text.contains("vnexpress.net"), "{text}");
    assert!(
        !text.contains("browser page") && !text.contains("Stopped"),
        "{text}"
    );
    assert!(r.runner.lock().tabs.is_empty(), "the own tab is closed");
    let rows = rows(database);
    let row = rows
        .iter()
        .find(|r| r.tool == "load_failed")
        .expect("audited");
    assert!(row.url.contains("vnexpress.net"), "{}", row.url);
    assert!(rows.iter().all(|row| row.tool != "origin_blocked"));
    // Not halted: the next open works.
    r.runner.lock().bind_url = None;
    let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com/"}));
    assert!(!error, "{text}");
}

#[test]
fn navigating_into_an_error_page_keeps_the_tab_open_and_usable() {
    let (_dir, database) = audit_database();
    let r = rig(true);
    let up = upstream(&r, no_limits(), Some(database.clone()));
    up.note_user_domain(0, "https://example.com");
    up.note_user_domain(0, "https://down.example");
    call(&up, "browser_open", json!({"url": "https://example.com/"}));
    r.runner
        .lock()
        .redirects
        .insert("https://down.example/".into(), ERROR_PAGE.into());
    let (error, text) = call(
        &up,
        "browser_navigate",
        json!({"url": "https://down.example/"}),
    );
    assert!(error, "{text}");
    assert!(text.contains("The page did not load"), "{text}");
    assert!(text.contains("down.example"), "{text}");
    assert!(
        !text.contains("This domain is for use"),
        "nothing of the page reaches the Mono: {text}"
    );
    assert_eq!(r.runner.lock().tabs.len(), 1, "the tab stays open");
    assert!(rows(database).iter().any(|row| row.tool == "load_failed"));
    // Usable: not halted.
    r.runner.lock().url = "https://example.com/".into();
    let (error, text) = call(&up, "browser_read", json!({}));
    assert!(!error, "{text}");
}

#[test]
fn a_navigation_that_never_commits_is_a_load_failure_and_the_tab_stays() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    up.note_user_domain(0, "https://example.com");
    call(&up, "browser_open", json!({"url": "https://example.com/"}));
    {
        let mut st = r.runner.lock();
        st.open_url = Some(Value::Null);
        st.get_urls = (0..100).map(|_| json!("")).collect();
    }
    let (error, text) = call(
        &up,
        "browser_navigate",
        json!({"url": "https://example.com/b"}),
    );
    assert!(error && text.contains("did not load"), "{text}");
    assert!(!text.contains("browser page"), "{text}");
    assert_eq!(r.runner.lock().tabs.len(), 1);
    {
        let mut st = r.runner.lock();
        st.open_url = None;
        st.get_urls.clear();
    }
    let (error, text) = call(&up, "browser_read", json!({}));
    assert!(!error, "not halted: {text}");
}

#[test]
fn a_navigation_that_commits_late_is_checked_on_the_address_the_tab_reports() {
    let origins =
        crate::mono::browser::gate::Origins::new(&[], &["https://blocked.example".into()]);
    let r = rig(true);
    let up = upstream(&r, origins, None);
    up.note_user_domain(0, "https://example.com");
    call(&up, "browser_open", json!({"url": "https://example.com/"}));
    {
        let mut st = r.runner.lock();
        st.open_url = Some(json!("about:blank"));
        st.get_urls = [json!(""), json!("https://blocked.example/x")].into();
    }
    let (error, text) = call(
        &up,
        "browser_navigate",
        json!({"url": "https://example.com/b"}),
    );
    assert!(error, "{text}");
    assert!(
        text.contains("Stopped") && text.contains("blocked.example"),
        "{text}"
    );
}

#[test]
fn browser_pages_and_files_are_still_refused_with_a_halt() {
    for landing in [
        "chrome://settings/",
        "file:///etc/passwd",
        "view-source:https://example.com/",
    ] {
        // After open.
        let (_dir, database) = audit_database();
        let r = rig(true);
        let up = upstream(&r, no_limits(), Some(database.clone()));
        up.note_user_domain(0, "https://example.com");
        r.runner.lock().bind_url = Some(json!(landing));
        let (error, text) = call(&up, "browser_open", json!({"url": "https://example.com/"}));
        assert!(error, "{landing}: {text}");
        assert!(text.contains(REFUSED), "{landing}: {text}");
        assert!(
            text.contains("tab was closed") && text.contains("withheld"),
            "{text}"
        );
        assert!(r.runner.lock().tabs.is_empty());
        let rows = rows(database);
        assert!(rows.iter().any(|row| row.tool == "origin_blocked"));
        assert!(rows.iter().all(|row| row.tool != "load_failed"));

        // After navigate.
        let r = rig(true);
        let up = upstream(&r, no_limits(), None);
        up.note_user_domain(0, "https://example.com");
        call(&up, "browser_open", json!({"url": "https://example.com/"}));
        r.runner
            .lock()
            .redirects
            .insert("https://example.com/go".into(), landing.into());
        let (error, text) = call(
            &up,
            "browser_navigate",
            json!({"url": "https://example.com/go"}),
        );
        assert!(error && text.contains(REFUSED), "{landing}: {text}");
        assert!(text.contains("tab was closed"), "{text}");
        let (error, _) = call(&up, "browser_read", json!({}));
        assert!(error, "halted for the turn");
    }
}

#[test]
fn back_with_an_empty_url_waits_for_the_page_instead_of_halting() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    up.note_user_domain(0, "https://example.com");
    call(&up, "browser_open", json!({"url": "https://example.com/"}));
    {
        let mut st = r.runner.lock();
        st.history_url = Some(json!(""));
        st.get_urls = [json!(""), json!("https://example.com/")].into();
    }
    let (error, text) = call(&up, "browser_back", json!({}));
    assert!(!error, "{text}");
    assert!(text.contains("https://example.com/"), "{text}");
    assert_eq!(r.runner.count("get url"), 2);
}

#[test]
fn back_onto_an_error_page_is_a_load_failure_without_a_halt() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    up.note_user_domain(0, "https://example.com");
    call(&up, "browser_open", json!({"url": "https://example.com/"}));
    r.runner.lock().history_url = Some(json!(ERROR_PAGE));
    let (error, text) = call(&up, "browser_reload", json!({}));
    assert!(error && text.contains("The page did not load"), "{text}");
    assert_eq!(r.runner.lock().tabs.len(), 1);
    r.runner.lock().history_url = None;
    let (error, text) = call(&up, "browser_read", json!({}));
    assert!(!error, "{text}");
}

#[test]
fn only_the_chrome_error_scheme_counts_as_a_load_failure() {
    use crate::mono::browser::gate::origins::load_failed;
    assert!(load_failed("chrome-error://chromewebdata/"));
    assert!(!load_failed("chrome://settings/"));
    assert!(!load_failed("chrome-error"));
    assert!(!load_failed("https://chrome-error.example/"));
    assert!(!load_failed("file:///etc/passwd"));
    assert!(load_failed("CHROME-ERROR://x"));
    assert!(!load_failed("view-source:chrome-error://x"));
    assert!(!load_failed("https://chrome-error.example/"));
    assert!(!load_failed(""));
}

fn with_link(a: &super::act_tests::Act, to: &str) {
    let mut page = login_page();
    page.elements.push(
        El::new("e50", "button", "Go")
            .attr("type", "button")
            .attr("navigates_to", to),
    );
    a.on(page);
}

/// How many `get url` calls one click makes in a fresh Mono, with the first answer after the click
/// being `first` (`None`: the real address).
fn click_gets(first: Option<Value>) -> (usize, String) {
    let a = act();
    with_link(&a, "https://shop.example/next");
    if let Some(first) = first {
        a.r.runner.lock().on_cmd = Some((
            "click".into(),
            Box::new(move |st| st.get_urls = [first].into()),
        ));
    }
    let before = a.r.runner.count("get url");
    let (error, text) = a.call("browser_click", json!({"ref": "e50"}));
    assert!(!error, "{text}");
    assert!(a.rows_of("origin_blocked").is_empty());
    let (error, read) = a.call("browser_read", json!({}));
    assert!(!error, "not halted: {read}");
    (a.r.runner.count("get url") - before, text)
}

#[test]
fn a_click_whose_url_is_empty_at_first_waits_for_the_page() {
    let (plain, _) = click_gets(None);
    let (waited, text) = click_gets(Some(json!("")));
    // The poll ran: exactly one more `get url` than a click that answered at once (the fake's
    // click reply names its target, which a build without the poll would have used instead).
    assert_eq!(waited, plain + 1);
    // What the reply says about the page is not shown: it was not tied to the checked address.
    assert!(
        !text.contains("### Added") && !text.contains("Sign in"),
        "{text}"
    );
}

#[test]
fn a_click_that_never_commits_is_a_load_failure_and_the_tab_stays() {
    let a = act();
    with_link(&a, "https://shop.example/next");
    a.r.runner.lock().on_cmd = Some((
        "click".into(),
        Box::new(|st| st.get_urls = (0..200).map(|_| json!("")).collect()),
    ));
    let (error, text) = a.call("browser_click", json!({"ref": "e50"}));
    assert!(
        error && text.contains("did not load in Ardia in time"),
        "{text}"
    );
    assert!(!text.contains("Stopped"), "{text}");
    assert_eq!(a.r.runner.lock().tabs.len(), 1);
    assert_eq!(a.rows_of("load_failed").len(), 1);
    assert!(a.rows_of("origin_blocked").is_empty());
    a.r.runner.lock().get_urls.clear();
    let (error, text) = a.call("browser_read", json!({}));
    assert!(!error, "not halted: {text}");
}

#[test]
fn a_click_that_never_commits_still_halts_on_a_blocked_target_in_its_reply() {
    let a = act_with(
        crate::mono::browser::BrowserLevel::Act,
        super::act_tests::blocked("https://bank.example"),
    );
    with_link(&a, "https://bank.example/login");
    a.r.runner.lock().on_cmd = Some((
        "click".into(),
        Box::new(|st| st.get_urls = (0..200).map(|_| json!("")).collect()),
    ));
    let (error, text) = a.call("browser_click", json!({"ref": "e50"}));
    assert!(
        error && text.contains("Stopped") && text.contains("bank.example"),
        "{text}"
    );
    assert_eq!(a.rows_of("origin_blocked").len(), 1);
    assert!(a.rows_of("load_failed").is_empty());
}

fn two_tabs(a: &super::act_tests::Act) {
    a.up.note_user_domain(0, "https://shop.example/two");
    let (error, text) = a.call("browser_open", json!({"url": "https://shop.example/two"}));
    assert!(!error, "{text}");
    let (error, text) = a.call(
        "browser_tabs",
        json!({"action": "select", "tab": "tab-fake-1"}),
    );
    assert!(!error, "{text}");
    a.snapshot();
}

fn binds_after_click(a: &super::act_tests::Act, tab: &str) -> bool {
    let calls = a.r.runner.calls();
    let at = calls
        .iter()
        .rposition(|c| c.contains("--json click"))
        .unwrap();
    calls[at..]
        .iter()
        .any(|c| c.contains(&format!("--json tab {tab}")))
}

#[test]
fn a_lost_browse_session_during_the_wait_is_bound_again_to_the_same_tab() {
    let a = act();
    with_link(&a, "https://shop.example/next");
    two_tabs(&a);
    a.r.runner.lock().on_cmd = Some((
        "click".into(),
        Box::new(|st| st.get_urls = [json!(""), json!({"fail": "no_session_tab"})].into()),
    ));
    let (error, text) = a.call("browser_click", json!({"ref": "e50"}));
    assert!(!error, "{text}");
    assert!(binds_after_click(&a, "tab-fake-1"));
    assert!(!binds_after_click(&a, "tab-fake-2"), "never the other tab");
}

#[test]
fn a_tab_lost_during_the_wait_is_not_replaced_by_another_one() {
    let a = act();
    with_link(&a, "https://shop.example/next");
    two_tabs(&a);
    a.r.runner.lock().on_cmd = Some((
        "click".into(),
        Box::new(|st| {
            st.get_urls = [json!(""), json!({"fail": "no_session_tab"})].into();
            // Ardia no longer has the tab the click ran in.
            st.tabs.retain(|t| t != "tab-fake-1");
        }),
    ));
    let (error, text) = a.call("browser_click", json!({"ref": "e50"}));
    assert!(error && text.contains("could not be read"), "{text}");
    assert!(!binds_after_click(&a, "tab-fake-2"), "never the other tab");
    assert_eq!(a.rows_of("origin_blocked").len(), 1);
}

#[test]
fn a_flow_whose_url_is_empty_at_first_waits_and_shows_no_data() {
    use super::flow_tests::{flow_act, run, NAME};
    let a = flow_act();
    {
        let mut st = a.r.runner.lock();
        st.flow_run_extra = Some(json!({"list": ["secret-row"], "total": 1}));
        st.on_cmd = Some((
            "flow".into(),
            Box::new(|st| st.get_urls = [json!("")].into()),
        ));
    }
    let plain = flow_act();
    plain.r.runner.lock().flow_run_extra = Some(json!({"list": ["secret-row"], "total": 1}));
    let (error, text) = run(&plain, json!({"name": NAME}));
    assert!(!error && text.contains("secret-row"), "{text}");
    let (error, text) = run(&a, json!({"name": NAME}));
    assert!(!error, "{text}");
    assert!(
        text.contains("not loaded") || text.contains("had not loaded"),
        "{text}"
    );
    assert!(!text.contains("secret-row"), "{text}");
}

#[test]
fn a_click_onto_an_error_page_is_a_load_failure_and_the_tab_stays() {
    let a = act();
    with_link(&a, ERROR_PAGE);
    let (error, text) = a.call("browser_click", json!({"ref": "e50"}));
    assert!(error, "{text}");
    assert!(text.contains("The page did not load"), "{text}");
    assert!(
        !text.contains("browser page") && !text.contains("Stopped"),
        "{text}"
    );
    assert!(!text.contains("Sign in"), "no page text: {text}");
    assert_eq!(a.r.runner.lock().tabs.len(), 1, "the tab stays open");
    assert_eq!(a.rows_of("load_failed").len(), 1);
    assert!(a.rows_of("origin_blocked").is_empty());
    // The target is unknown (the error page itself): the row says so and the text does not name
    // the page the click started on as the failed site.
    assert!(!text.contains("shop.example"), "{text}");
    // The user fixed the connection and the tab shows a page again: it is not halted.
    a.r.runner.lock().url = "https://shop.example/login".into();
    let (error, text) = a.call("browser_read", json!({}));
    assert!(!error, "not halted: {text}");
}

#[test]
fn the_page_before_an_error_page_is_kept() {
    let (_dir, database) = audit_database();
    let origins =
        crate::mono::browser::gate::Origins::new(&[], &["https://blocked.example".into()]);
    let r = rig(true);
    let up = upstream(&r, origins, Some(database.clone()));
    up.note_user_domain(0, "https://example.com");
    up.note_user_domain(0, "https://down.example");
    call(&up, "browser_open", json!({"url": "https://example.com/"}));
    r.runner
        .lock()
        .redirects
        .insert("https://down.example/".into(), ERROR_PAGE.into());
    let (error, _) = call(
        &up,
        "browser_navigate",
        json!({"url": "https://down.example/"}),
    );
    assert!(error);
    // A later hit names the page the tab was on before: the error page was not stored.
    r.runner.lock().redirects.insert(
        "https://example.com/go".into(),
        "https://blocked.example/".into(),
    );
    call(
        &up,
        "browser_navigate",
        json!({"url": "https://example.com/go"}),
    );
    let rows = rows(database);
    let row = rows
        .iter()
        .find(|r| r.tool == "origin_blocked")
        .expect("audited");
    assert!(
        row.summary.contains("from https://example.com/"),
        "{}",
        row.summary
    );
}

#[test]
fn an_adopted_user_tab_that_hits_an_error_page_stays_bound_and_open() {
    let a = act();
    a.on_login();
    with_user_tab(&a, "https://docs.example/page");
    let (error, text) = a.call("browser_tabs", json!({"action": "adopt_active"}));
    assert!(!error, "{text}");
    a.up.note_user_domain(0, "https://docs.example");
    a.r.runner
        .lock()
        .redirects
        .insert("https://docs.example/other".into(), ERROR_PAGE.into());
    let (error, text) = a.call(
        "browser_navigate",
        json!({"url": "https://docs.example/other"}),
    );
    assert!(error && text.contains("The page did not load"), "{text}");
    assert_eq!(a.r.runner.count("tabs close tab-user-1"), 0, "not closed");
    let (_, list) = a.call("browser_tabs", json!({"action": "list"}));
    assert!(
        list.contains("tab-user-1 (the user's tab) (current)"),
        "still bound: {list}"
    );
    assert!(a.rows_of("origin_blocked").is_empty());
}

#[test]
fn an_action_on_an_error_page_and_adopting_one_are_not_halts() {
    let a = act_with(crate::mono::browser::BrowserLevel::Act, no_limits());
    a.on_login();
    // The tab is on the error page when the Mono acts: nothing is done, nothing is halted.
    a.r.runner.lock().url = ERROR_PAGE.into();
    let (error, text) = a.call("browser_click", json!({"ref": "e9"}));
    assert!(
        error && text.contains("network error page (the page did not load)"),
        "{text}"
    );
    assert!(a.sent().is_empty());
    assert!(a.rows_of("origin_blocked").is_empty());
    // The tab list does not call it a page this Mono may not use.
    a.r.runner.lock().listed_url = Some(ERROR_PAGE.into());
    let (_, list) = a.call("browser_tabs", json!({"action": "list"}));
    assert!(list.contains("[the page did not load]"), "{list}");
    // Adopting a user tab that shows the error page.
    with_user_tab(&a, ERROR_PAGE);
    let (error, text) = a.call("browser_tabs", json!({"action": "adopt_active"}));
    assert!(
        error && text.contains("did not load") && !text.contains("browser page"),
        "{text}"
    );
    assert!(a.rows_of("origin_blocked").is_empty());
    assert!(a.rows_of("click").iter().all(|r| r.decision != "blocked"));
}

#[test]
fn a_reply_that_had_to_be_waited_for_shows_no_title_or_text() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    up.note_user_domain(0, "https://example.com");
    call(&up, "browser_open", json!({"url": "https://example.com/"}));
    {
        let mut st = r.runner.lock();
        st.open_url = Some(json!(""));
        st.get_urls = [json!(""), json!("https://example.com/b")].into();
    }
    let (error, text) = call(
        &up,
        "browser_navigate",
        json!({"url": "https://example.com/b"}),
    );
    assert!(!error, "{text}");
    assert!(!text.contains("This domain is for use"), "{text}");
    assert!(!text.contains("Example Domain"), "{text}");
}

#[test]
fn the_re_read_after_a_card_writes_no_load_failed_row() {
    let a = act();
    a.on_login();
    // The user answers the card, and meanwhile the tab ends up on the error page.
    *a.on_card.lock().unwrap() = Some(Box::new({
        let runner = a.r.runner.clone();
        move || runner.lock().url = ERROR_PAGE.into()
    }));
    let (error, text) = a.call("browser_click", json!({"ref": "e12"}));
    assert!(a.cards().len() == 1, "a card was shown: {text}");
    assert!(error, "{text}");
    assert!(a.rows_of("load_failed").is_empty(), "{:?}", a.rows());
    assert!(a.rows_of("origin_blocked").is_empty());
    assert!(a.sent().is_empty());
}
