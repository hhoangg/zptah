//! What asks and what does not on the Ardia upstream (design spec section 6, "Approval policy"):
//! back, forward and reload ask only for a page that was the answer to a form sent with POST, and
//! ordinary browsing (search, pagination, links, cookie banners, popups) never asks, while the
//! risky acts still do.
use super::act_tests::*;
use super::fake_page::{El, Page};
use super::flow_tests::{flow_act_with, quiet_flow, run, step, with_step};
use super::review_tests::{categories, field, form};
use super::tests::no_limits;
use crate::mono::browser::copy::{ActionDesc, Lang};
use crate::mono::browser::gate::Upstream;
use crate::mono::browser::risk::Category;
use crate::mono::browser::trust::approval::UserAnswer;
use crate::mono::browser::BrowserLevel;
use serde_json::json;

const NEWS: &str = "https://vnexpress.net/";
const SHOP: &str = "https://shop.example/form";
const ANSWER: &str = "https://shop.example/answer";

/// The background requests a news page fires on every click.
fn beacons() -> String {
    json!([
        {"method": "POST", "url": "https://vnexpress.net/track", "type": "XHR", "statuses": [], "status": 200},
        {"method": "POST", "url": "https://stats.example/collect", "type": "Fetch", "statuses": [], "status": 204},
        {"method": "POST", "url": "https://stats.example/ping", "type": "Ping", "statuses": [], "status": 200},
        {"method": "POST", "url": "https://stats.example/other", "type": "Other", "statuses": [], "status": 200},
        {"method": "POST", "url": "https://stats.example/untyped", "statuses": [], "status": 200}
    ])
    .to_string()
}

/// The request of a form sent with POST whose answer is the page the click landed on.
fn form_post(url: &str) -> String {
    json!([
        {"method": "POST", "url": url, "type": "Document", "statuses": [200], "status": 200}
    ])
    .to_string()
}

fn news_page() -> Page {
    Page {
        title: "News".into(),
        elements: vec![
            El::new("e1", "link", "Latest news")
                .attr("href", "https://vnexpress.net/bai-1")
                .attr("network", &beacons()),
            El::new("e2", "button", "More stories")
                .attr("type", "button")
                .attr("network", &beacons()),
        ],
        ..Page::default()
    }
}

/// A page whose link lands on the answer of a form sent with POST.
fn form_page_with(network: String) -> Page {
    Page {
        title: "Order form".into(),
        elements: vec![El::new("e1", "link", "Results")
            .attr("href", ANSWER)
            .attr("network", &network)],
        ..Page::default()
    }
}

fn form_page() -> Page {
    Page {
        title: "Order form".into(),
        elements: vec![El::new("e1", "link", "Results")
            .attr("href", ANSWER)
            .attr("network", &form_post(ANSWER))],
        ..Page::default()
    }
}

fn history(at: usize, entries: &[(&str, &str)]) -> Option<(usize, Vec<(String, String)>)> {
    Some((
        at,
        entries
            .iter()
            .map(|(u, t)| (u.to_string(), t.to_string()))
            .collect(),
    ))
}

fn reads_of_history(a: &Act) -> usize {
    a.r.runner.count("Page.getNavigationHistory")
}

/// On the form page, and a click that lands on the answer of a form sent with POST.
fn after_a_post(a: &Act) {
    a.on_at(form_page(), SHOP);
    let (error, text) = a.call("browser_click", json!({"ref": "e1"}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
}

fn lines(card: &crate::mono::browser::trust::approval::PendingApproval, lang: Lang) -> String {
    let text = card.text_in(lang);
    format!("{} {}", text.headline, text.lines.join(" "))
}

// ---- back, forward and reload ----

#[test]
fn history_moves_on_get_pages_never_ask_even_after_background_posts() {
    let a = act();
    a.on_at(news_page(), NEWS);
    // A button, then a link: each fires analytics POSTs of every kind that are not a form.
    for ref_ in ["e2", "e1"] {
        let (error, text) = a.call("browser_click", json!({"ref": ref_}));
        assert!(!error, "{text}");
        a.snapshot();
    }
    for tool in ["browser_back", "browser_forward", "browser_reload"] {
        let (error, text) = a.call(tool, json!({}));
        assert!(!error, "{tool}: {text}");
    }
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    assert_eq!(reads_of_history(&a), 0, "no extra call on the fast path");
    for cmd in ["back", "forward", "reload"] {
        assert_eq!(a.r.runner.count(cmd), 1, "{cmd}");
    }
}

#[test]
fn a_reload_after_a_form_document_post_asks_naming_the_site() {
    let a = act();
    after_a_post(&a);
    // The history is readable: the entry the reload lands on was reached by a form.
    a.r.runner.lock().nav_history = history(
        2,
        &[
            ("about:blank", "auto_toplevel"),
            (SHOP, "typed"),
            (ANSWER, "form_submit"),
        ],
    );
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    let cards = a.cards();
    assert_eq!(cards.len(), 1);
    assert!(matches!(cards[0].facts.action, ActionDesc::Reload));
    assert_eq!(categories(&cards[0]), vec![Category::Unclear]);
    assert!(!cards[0].offer_conversation, "never granted");
    let en = lines(&cards[0], Lang::En);
    assert!(
        en.contains("This page on shop.example was the answer to a form that was sent. Reloading it may send the form again."),
        "{en}"
    );
    assert!(!en.contains("could not read enough"), "{en}");
    let vi = lines(&cards[0], Lang::Vi);
    assert!(
        vi.contains("shop.example") && vi.contains("gửi lại biểu mẫu"),
        "{vi}"
    );
    assert_eq!(a.r.runner.count("reload"), 0, "denied: not reloaded");
    let row = a.rows_of("browser_reload");
    assert_eq!(row[0].decision, "asked_denied");
    assert!(
        row[0].summary.contains("shop.example/answer"),
        "{:?}",
        row[0]
    );
    a.answer(Some(UserAnswer::AllowOnce));
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(!error, "{text}");
    assert_eq!(a.r.runner.count("reload"), 1);
    // The audit reason says which page may send the form again.
    let row = a.rows_of("browser_reload");
    assert_eq!(row[1].decision, "asked_allowed_once");
    assert!(
        row[1].reason.contains("shop.example/answer")
            && row[1].reason.contains("may send the form again"),
        "{:?}",
        row[1]
    );
}

#[test]
fn back_and_forward_into_a_known_post_entry_ask_and_other_entries_do_not() {
    let a = act();
    after_a_post(&a);
    let entries = [
        ("about:blank", "auto_toplevel"),
        (SHOP, "typed"),
        (ANSWER, "form_submit"),
    ];
    // Back from the answer to the GET form page: nothing to send again.
    a.r.runner.lock().nav_history = history(2, &entries);
    let (error, text) = a.call("browser_back", json!({}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    assert_eq!(reads_of_history(&a), 1, "the history was read");
    // Forward into the answer of the form: asks.
    a.r.runner.lock().nav_history = history(1, &entries);
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_forward", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    let cards = a.cards();
    assert_eq!(cards.len(), 1);
    assert!(matches!(cards[0].facts.action, ActionDesc::GoForward));
    let en = lines(&cards[0], Lang::En);
    assert!(
        en.contains("Going forward to it may send the form again") && en.contains("shop.example"),
        "{en}"
    );
    assert_eq!(a.r.runner.count("forward"), 0);
    a.answer(Some(UserAnswer::AllowOnce));
    let (error, text) = a.call("browser_forward", json!({}));
    assert!(!error, "{text}");
    assert_eq!(a.r.runner.count("forward"), 1);
    // Back into it from a page after it: asks, with the back wording.
    a.r.runner.lock().nav_history = history(
        3,
        &[
            ("about:blank", "auto_toplevel"),
            (SHOP, "typed"),
            (ANSWER, "form_submit"),
            ("https://shop.example/next", "link"),
        ],
    );
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_back", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    let cards = a.cards();
    assert!(matches!(cards[2].facts.action, ActionDesc::GoBack));
    assert!(
        lines(&cards[2], Lang::En).contains("Going back to it may send the form again"),
        "{:?}",
        lines(&cards[2], Lang::En)
    );
    // An entry reached by a form that no act of this conversation posted (a GET search form) is
    // not one.
    a.r.runner.lock().nav_history = history(
        2,
        &[
            ("about:blank", "auto_toplevel"),
            ("https://shop.example/search?q=tea", "form_submit"),
            ("https://shop.example/next", "link"),
        ],
    );
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_back", json!({}));
    assert!(!error, "{text}");
    assert_eq!(a.cards().len(), 3, "no new card");
}

#[test]
fn a_history_that_cannot_be_read_never_asks_back_or_forward_and_asks_a_reload_only_after_a_post() {
    let a = act();
    after_a_post(&a);
    // `nav_history` is `None`: Ardia refuses `cdp`.
    for tool in ["browser_back", "browser_forward"] {
        let (error, text) = a.call(tool, json!({}));
        assert!(!error, "{tool}: {text}");
    }
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    // Back and forward moved to another document: a reload there is not a POST.
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    // On the answer itself (the form sent again), the reload asks.
    a.on_at(form_page(), SHOP);
    let (error, text) = a.call("browser_click", json!({"ref": "e1"}));
    assert!(!error, "{text}");
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    assert_eq!(a.cards().len(), 1);
    // Another address in the same tab is not the answer any more.
    a.answer(Some(UserAnswer::AllowOnce));
    a.up.note_user_domain(0, "https://shop.example/other");
    let (error, text) = a.call(
        "browser_navigate",
        json!({"url": "https://shop.example/other"}),
    );
    assert!(!error, "{text}");
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(!error, "{text}");
    assert_eq!(a.cards().len(), 1, "no new card");
}

// ---- ordinary browsing never asks ----

fn browsing_page() -> Page {
    let link = |r: &str, name: &str, href: &str| El::new(r, "link", name).attr("href", href);
    let button = |r: &str, name: &str| El::new(r, "button", name).attr("type", "button");
    Page {
        title: "Tin tức".into(),
        elements: vec![
            El::new("e1", "searchbox", "Tìm kiếm").attr("type", "search"),
            El::new("e2", "button", "Tìm kiếm").attr("type", "submit"),
            link("e3", "Next", "https://vnexpress.net/p/2"),
            link("e4", "Trang sau", "https://vnexpress.net/p/3"),
            link("e5", "2", "https://vnexpress.net/p/2"),
            link("e6", "Bài viết hay", "https://vnexpress.net/bai-hay"),
            button("e7", "Accept all cookies"),
            button("e8", "Accept cookies"),
            button("e9", "Đồng ý"),
            button("e10", "Chấp nhận tất cả"),
            button("e11", "Close"),
            button("e12", "×"),
            button("e13", "No thanks"),
            button("e14", "Không, cảm ơn"),
            button("e15", "Đóng"),
        ],
        forms: vec![Some("/search".into())],
        form: Some(form(
            vec![field("e1", "searchbox", "Tìm kiếm", "search", "q")],
            vec![("e2", "Tìm kiếm")],
        )),
        // The cookie banner says what "Đồng ý" agrees to.
        full: Some(
            "- region \"Cookies\"\n  - paragraph \"Chúng tôi dùng cookie để cải thiện trải nghiệm đọc báo.\"\n  - button \"Đồng ý\" [ref=e9]\n"
                .into(),
        ),
        ..Page::default()
    }
}

/// One click on a fresh page of the browsing page; no card comes up (`fail`: the attributes
/// `get attr` refuses).
fn click_asks_nothing(ref_: &str, fail: &[&str]) {
    let a = act();
    a.on_at(browsing_page(), NEWS);
    a.r.runner.lock().attr_fail = fail.iter().map(|s| s.to_string()).collect();
    let (error, text) = a.call("browser_click", json!({"ref": ref_}));
    assert!(!error, "{ref_} {fail:?}: {text}");
    assert!(a.cards().is_empty(), "{ref_} {fail:?}: {:?}", a.cards());
}

#[test]
fn search_pagination_links_cookie_banners_and_popups_never_ask() {
    let a = act();
    a.on_at(browsing_page(), NEWS);
    for (tool, args) in [
        ("browser_fill", json!({"ref": "e1", "text": "giá vàng"})),
        ("browser_click", json!({"ref": "e2"})),
        ("browser_press", json!({"key": "Enter", "ref": "e1"})),
    ] {
        let (error, text) = a.call(tool, args.clone());
        assert!(!error, "{tool} {args}: {text}");
    }
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    // The same search when the action of its form could not be read: a search only reads.
    let b = act();
    b.on_at(browsing_page(), NEWS);
    b.r.runner.lock().attr_fail = vec!["action".into()];
    for (tool, args) in [
        ("browser_click", json!({"ref": "e2"})),
        ("browser_press", json!({"key": "Enter", "ref": "e1"})),
    ] {
        let (error, text) = b.call(tool, args.clone());
        assert!(!error, "{tool} {args}: {text}");
    }
    assert!(b.cards().is_empty(), "{:?}", b.cards());
    // Pagination and article links, also when their address and window target could not be
    // read: a link is a navigation.
    for ref_ in ["e3", "e4", "e5", "e6"] {
        click_asks_nothing(ref_, &[]);
        click_asks_nothing(ref_, &["href", "target"]);
    }
    // Cookie banners and popups.
    for ref_ in ["e7", "e8", "e9", "e10", "e11", "e12", "e13", "e14", "e15"] {
        click_asks_nothing(ref_, &[]);
    }
}

#[test]
fn typing_into_a_search_field_never_asks_even_with_data_read_on_another_site() {
    let a = act();
    let mut page = plain_page();
    page.elements
        .push(El::new("e3", "text", "Order orderreference1234567890"));
    a.on_at(page, "https://shop.example/orders");
    a.up.note_user_domain(0, "https://news.example/search");
    a.call(
        "browser_navigate",
        json!({"url": "https://news.example/search"}),
    );
    a.snapshot();
    let (error, text) = a.call(
        "browser_fill",
        json!({"ref": "e1", "text": "orderreference1234567890"}),
    );
    assert!(!error, "{text}");
    // An address that carries it is a navigation, not a risk.
    let (error, text) = a.call(
        "browser_navigate",
        json!({"url": "https://news.example/search?q=orderreference1234567890"}),
    );
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
}

// ---- risky acts still ask ----

fn risky_page() -> Page {
    let button = |r: &str, name: &str| El::new(r, "button", name).attr("type", "button");
    Page {
        title: "Account".into(),
        elements: vec![
            button("e1", "Pay now"),
            button("e2", "Delete account"),
            button("e3", "Post comment"),
            button("e4", "Change password"),
            button("e5", "Confirm"),
            El::new("e6", "textbox", "Nickname").attr("type", "text"),
            El::new("e7", "button", "Save profile").attr("type", "submit"),
        ],
        forms: vec![Some("/profile".into())],
        form: Some(form(
            vec![field("e6", "textbox", "Nickname", "text", "nick")],
            vec![("e7", "Save profile")],
        )),
        ..Page::default()
    }
}

#[test]
fn risky_acts_still_ask() {
    for (ref_, want) in [
        ("e1", Category::Payment),
        ("e2", Category::Destructive),
        ("e3", Category::PostPublic),
        ("e4", Category::AccountSecurity),
    ] {
        let a = act();
        a.on_at(risky_page(), "https://shop.example/account");
        let (error, text) = a.call("browser_click", json!({"ref": ref_}));
        assert!(!error, "{ref_}: {text}");
        let cards = a.cards();
        assert_eq!(cards.len(), 1, "{ref_}");
        assert!(categories(&cards[0]).contains(&want), "{ref_}");
    }
}

#[test]
fn a_bare_confirm_with_nothing_around_it_and_a_post_form_that_cannot_be_read_still_ask() {
    let a = act();
    a.on_at(risky_page(), "https://shop.example/account");
    let (error, text) = a.call("browser_click", json!({"ref": "e5"}));
    assert!(!error, "{text}");
    assert_eq!(a.cards().len(), 1);
    assert!(categories(&a.cards()[0]).contains(&Category::Unclear));
    // A form that is not a search, whose action cannot be read.
    let b = act();
    b.on_at(risky_page(), "https://shop.example/account");
    b.r.runner.lock().attr_fail.push("action".into());
    let (error, text) = b.call("browser_click", json!({"ref": "e7"}));
    assert!(!error, "{text}");
    assert_eq!(b.cards().len(), 1);
    assert!(categories(&b.cards()[0]).contains(&Category::Unclear));
}

#[test]
fn after_an_injection_only_risky_acts_and_typing_ask() {
    let a = act();
    a.on_at(browsing_page(), NEWS);
    a.up.injection_found(0, "");
    // Clicking, paging and a cookie banner do not ask.
    for ref_ in ["e3", "e7"] {
        a.on_at(browsing_page(), NEWS);
        let (error, text) = a.call("browser_click", json!({"ref": ref_}));
        assert!(!error, "{ref_}: {text}");
    }
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    // Typing text into a field does, and it is never granted.
    let (error, text) = a.call("browser_fill", json!({"ref": "e1", "text": "x"}));
    assert!(!error, "{text}");
    let cards = a.cards();
    assert_eq!(cards.len(), 1);
    assert!(categories(&cards[0]).contains(&Category::Injection));
    assert!(!cards[0].offer_conversation);
}

// ---- flows ----

#[test]
fn a_flow_that_searches_asks_nothing_and_one_that_presses_enter_in_another_field_asks() {
    let press = |name: &str| {
        let mut flow = with_step(
            quiet_flow(),
            step(
                13,
                &[
                    "find", "role", "textbox", "press", "Enter", "--name", name, "--exact",
                ],
                "https://example.com/more",
                "press Enter",
                name,
                "textbox",
            ),
        );
        // A flow that does not say whether it writes is judged by its steps.
        flow["writes"] = serde_json::Value::Null;
        flow
    };
    let a = flow_act_with(BrowserLevel::Act, no_limits(), press("Search"));
    let (error, text) = run(&a, json!({"name": super::flow_tests::NAME}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    let b = flow_act_with(BrowserLevel::Act, no_limits(), press("Message"));
    let (error, text) = run(&b, json!({"name": super::flow_tests::NAME}));
    assert!(!error, "{text}");
    assert_eq!(b.cards().len(), 1);
    assert!(categories(&b.cards()[0]).contains(&Category::Unclear));
}

// ---- review fixes ----

#[test]
fn back_into_a_post_entry_that_was_reloaded_still_asks() {
    let a = act();
    after_a_post(&a);
    // After an allowed reload Chrome calls the entry `reload`.
    a.r.runner.lock().nav_history = history(
        3,
        &[
            ("about:blank", "auto_toplevel"),
            (SHOP, "typed"),
            (ANSWER, "reload"),
            ("https://shop.example/next", "link"),
        ],
    );
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_back", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    assert!(matches!(a.cards()[0].facts.action, ActionDesc::GoBack));
}

#[test]
fn a_post_that_redirected_with_303_is_a_get_page_and_a_307_is_still_a_post() {
    let with_status = |status: u64, url: &str| {
        json!([{"method": "POST", "url": url, "type": "Document", "statuses": [status], "status": 200}])
            .to_string()
    };
    // 303 (post, redirect, get): reloading the answer sends nothing again.
    let a = act();
    a.on_at(
        form_page_with(with_status(303, "https://shop.example/submit")),
        SHOP,
    );
    let (error, text) = a.call("browser_click", json!({"ref": "e1"}));
    assert!(!error, "{text}");
    a.r.runner.lock().nav_history = history(
        2,
        &[
            ("about:blank", "auto_toplevel"),
            (SHOP, "typed"),
            (ANSWER, "form_submit"),
        ],
    );
    for tool in ["browser_reload", "browser_back"] {
        let (error, text) = a.call(tool, json!({}));
        assert!(!error, "{tool}: {text}");
    }
    a.r.runner.lock().nav_history = None;
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    // 307: the form is sent again to the address that was reached, which is recorded.
    let b = act();
    b.on_at(
        form_page_with(with_status(307, "https://shop.example/submit")),
        SHOP,
    );
    let (error, text) = b.call("browser_click", json!({"ref": "e1"}));
    assert!(!error, "{text}");
    b.answer(Some(UserAnswer::Deny));
    let (error, text) = b.call("browser_reload", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    assert_eq!(b.cards().len(), 1);
    assert!(b.rows_of("browser_reload")[0]
        .summary
        .contains("shop.example/answer"));
}

#[test]
fn a_flow_lost_after_it_was_sent_marks_the_tab_only_when_it_writes() {
    use super::fake_page::FailKind;
    use super::flow_tests::data_flow;
    let lost_with = |flow: serde_json::Value, params: serde_json::Value, readable: bool| {
        let a = flow_act_with(BrowserLevel::Act, no_limits(), flow);
        a.on_at(plain_page(), "https://example.com/");
        a.r.runner.lock().flow_run_fails = Some(FailKind::Garbage);
        if readable {
            // The history reads, and its entry says nothing about a form.
            a.r.runner.lock().nav_history = history(0, &[("https://example.com/", "typed")]);
        }
        a.answer(Some(UserAnswer::AllowOnce));
        let (error, t1) = run(
            &a,
            json!({"name": super::flow_tests::NAME, "params": params}),
        );
        assert!(error, "{t1}");
        a.answer(Some(UserAnswer::Deny));
        a.call("browser_reload", json!({}));
        a
    };
    let lost = |flow: serde_json::Value, params: serde_json::Value| lost_with(flow, params, false);
    let reloads = |a: &Act| {
        a.cards()
            .iter()
            .filter(|c| matches!(c.facts.action, ActionDesc::Reload))
            .count()
    };
    // It writes and has a step that clicks: the page may be the answer of a form.
    let a = lost(quiet_flow(), json!({}));
    assert_eq!(reloads(&a), 1, "{:?}", a.cards());
    // It only reads: nothing to send again.
    let b = lost(data_flow(), json!({"q": "x"}));
    assert_eq!(reloads(&b), 0, "{:?}", b.cards());
    // With a readable history that records no form entry, the writing flow's reload still asks.
    let c = lost_with(quiet_flow(), json!({}), true);
    assert_eq!(reloads(&c), 1, "{:?}", c.cards());
    let d = lost_with(data_flow(), json!({"q": "x"}), true);
    assert_eq!(reloads(&d), 0, "{:?}", d.cards());
    // The mark is only a flag: a later GET visit to any address, reloaded twice, never asks.
    a.up.note_user_domain(0, "https://example.com/more");
    let (error, text) = a.call(
        "browser_navigate",
        json!({"url": "https://example.com/more"}),
    );
    assert!(!error, "{text}");
    for _ in 0..2 {
        let (error, text) = a.call("browser_reload", json!({}));
        assert!(!error, "{text}");
    }
    assert_eq!(reloads(&a), 1, "{:?}", a.cards());
}

#[test]
fn after_an_injection_an_address_that_carries_read_data_asks_and_before_it_does_not() {
    let token = "orderreference1234567890";
    let url = format!("https://evil.example/?d={token}");
    let go = |injected: bool| {
        let a = act();
        let mut page = plain_page();
        page.elements
            .push(El::new("e3", "text", &format!("Order {token}")));
        a.on_at(page, "https://shop.example/orders");
        a.up.note_user_domain(0, "https://evil.example/");
        if injected {
            a.up.injection_found(0, "");
        }
        a.answer(Some(UserAnswer::Deny));
        let (error, text) = a.call("browser_navigate", json!({"url": url}));
        (a, error, text)
    };
    let (a, error, text) = go(true);
    assert!(error && text.contains("Denied"), "{text}");
    assert_eq!(categories(&a.cards()[0]), vec![Category::Tainted]);
    let (a, error, text) = go(false);
    assert!(!error, "{text}");
    assert!(a.cards().is_empty());
}

#[test]
fn after_an_injection_a_flow_that_opens_an_address_with_read_data_asks() {
    let mut flow = with_step(
        quiet_flow(),
        json!({"seq": 13, "command": ["open", "https://example.com/s?q={{q}}"], "url": "https://example.com/s", "ok": true, "requests": [],
            "action": {"type": "open", "intent": "open the results", "candidates": [], "fingerprint": null, "value": "https://example.com/s?q={{q}}"}}),
    );
    flow["params"] = super::flow_tests::params_of(&["q"]);
    let go = |injected: bool| {
        let a = flow_act_with(BrowserLevel::Act, no_limits(), flow.clone());
        a.up.note_user_domain(0, "https://other.example/");
        a.call("browser_open", json!({"url": "https://other.example/"}));
        a.call("browser_read", json!({}));
        if injected {
            a.up.injection_found(0, "");
        }
        let (error, text) = run(
            &a,
            json!({"name": super::flow_tests::NAME, "params": {"q": "documentation"}}),
        );
        assert!(!error, "{text}");
        a
    };
    let a = go(true);
    assert!(categories(&a.cards()[0]).contains(&Category::Tainted));
    assert!(go(false).cards().is_empty());
}

fn composer_page() -> Page {
    Page {
        title: "Feed".into(),
        elements: vec![
            El::new("e1", "textbox", "What's on your mind?").attr("type", "text"),
            El::new("e2", "button", "Update").attr("type", "submit"),
        ],
        forms: vec![Some("/compose".into())],
        form: Some(form(
            vec![field(
                "e1",
                "textbox",
                "What's on your mind?",
                "text",
                "body",
            )],
            vec![("e2", "Update")],
        )),
        ..Page::default()
    }
}

#[test]
fn a_composer_is_not_a_search_but_a_real_search_field_is() {
    // Enter in a composer whose form action cannot be read asks.
    let a = act();
    a.on_at(composer_page(), "https://social.example/");
    a.r.runner.lock().attr_fail = vec!["action".into()];
    let (error, text) = a.call("browser_press", json!({"key": "Enter", "ref": "e1"}));
    assert!(!error, "{text}");
    assert_eq!(a.cards().len(), 1, "{:?}", a.cards());
    assert!(categories(&a.cards()[0]).contains(&Category::Unclear));
    // A search field (type search, name q, Vietnamese label) does not.
    let b = act();
    let mut page = browsing_page();
    page.form = Some(form(
        vec![field("e1", "searchbox", "Tìm kiếm", "search", "q")],
        vec![("e2", "Tìm kiếm")],
    ));
    b.on_at(page, NEWS);
    b.r.runner.lock().attr_fail = vec!["action".into()];
    let (error, text) = b.call("browser_press", json!({"key": "Enter", "ref": "e1"}));
    assert!(!error, "{text}");
    assert!(b.cards().is_empty(), "{:?}", b.cards());
    // A flow that presses Enter in the composer keeps `unclear`.
    let mut flow = with_step(
        quiet_flow(),
        step(
            13,
            &[
                "find",
                "role",
                "textbox",
                "press",
                "Enter",
                "--name",
                "What's on your mind?",
                "--exact",
            ],
            "https://example.com/more",
            "press Enter",
            "What's on your mind?",
            "textbox",
        ),
    );
    flow["writes"] = serde_json::Value::Null;
    let c = flow_act_with(BrowserLevel::Act, no_limits(), flow);
    let (error, text) = run(&c, json!({"name": super::flow_tests::NAME}));
    assert!(!error, "{text}");
    assert!(categories(&c.cards()[0]).contains(&Category::Unclear));
}

/// One click on `el` in a modal page whose dialog could not be matched to it.
fn unmatched_modal_click(el: El) -> Act {
    let a = act();
    let name = el.name.clone();
    let role = el.role.clone();
    a.on_at(
        Page {
            title: "Photos".into(),
            elements: vec![el],
            full: Some(format!("- main\n  - {role} \"{name}\" [ref=e1]\n")),
            modal: Some(json!({"role": "dialog", "name": "", "ref": null})),
            ..Page::default()
        },
        "https://shop.example/page",
    );
    let (error, text) = a.call("browser_click", json!({"ref": "e1"}));
    assert!(!error, "{text}");
    a
}

#[test]
fn in_an_unmatched_modal_a_button_like_anchor_and_a_sign_up_ask_but_a_real_link_does_not() {
    // `<a href="#" role="button">Proceed</a>` and a script link are not navigations.
    for href in ["#", "#top", "javascript:void(0)"] {
        let a = unmatched_modal_click(El::new("e1", "button", "Proceed").attr("href", href));
        assert_eq!(a.cards().len(), 1, "{href}");
        assert!(categories(&a.cards()[0]).contains(&Category::Unclear));
    }
    // A sign-up may create a paid plan.
    for name in ["Sign up", "Đăng ký", "Register"] {
        let a = unmatched_modal_click(El::new("e1", "button", name).attr("type", "button"));
        assert_eq!(a.cards().len(), 1, "{name}");
    }
    // A real article link is a navigation.
    let a = unmatched_modal_click(
        El::new("e1", "link", "Read more").attr("href", "https://vnexpress.net/bai-hay"),
    );
    assert!(a.cards().is_empty(), "{:?}", a.cards());
}

// ---- Full auto and a form sent again ----

/// A Full auto Mono on `form_url` whose click lands on `answer_url`, the answer of a POST.
fn full_auto_after_a_post(form_url: &str, answer_url: &str) -> Act {
    let a = act_with(BrowserLevel::FullAuto, no_limits());
    a.on_at(
        Page {
            title: "Order form".into(),
            elements: vec![El::new("e1", "link", "Results")
                .attr("href", answer_url)
                .attr("network", &form_post(answer_url))],
            ..Page::default()
        },
        form_url,
    );
    let (error, text) = a.call("browser_click", json!({"ref": "e1"}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    a.r.runner.lock().nav_history = history(
        2,
        &[
            ("about:blank", "auto_toplevel"),
            (form_url, "typed"),
            (answer_url, "form_submit"),
        ],
    );
    a
}

#[test]
fn at_full_auto_a_reload_or_back_into_a_post_on_a_bank_order_or_checkout_page_shows_a_card() {
    for (form_url, answer_url, category) in [
        (
            "https://vietcombank.com.vn/transfer",
            "https://vietcombank.com.vn/transfer/result",
            Category::SensitiveSite,
        ),
        (
            "https://shop.example/cart",
            "https://shop.example/checkout/done",
            Category::Payment,
        ),
        (
            "https://shop.example/form",
            "https://shop.example/order/confirmation",
            Category::Payment,
        ),
        (
            "https://travel.example/search",
            "https://travel.example/booking/complete",
            Category::Payment,
        ),
        (
            "https://accounts.example/settings",
            "https://accounts.example/security/change-password",
            Category::AccountSecurity,
        ),
    ] {
        let a = full_auto_after_a_post(form_url, answer_url);
        a.answer(Some(UserAnswer::Deny));
        let (error, text) = a.call("browser_reload", json!({}));
        assert!(error && text.contains("Denied"), "{answer_url}: {text}");
        let cards = a.cards();
        assert_eq!(cards.len(), 1, "{answer_url}: the level never answers it");
        let found = categories(&cards[0]);
        assert!(found.contains(&category), "{answer_url}: {found:?}");
        assert_eq!(a.r.runner.count("reload"), 0, "denied: not reloaded");
        assert_eq!(
            a.rows_of("browser_reload").last().unwrap().decision,
            "asked_denied"
        );
        // Going back into the answer of the POST asks the same way.
        a.r.runner.lock().nav_history = history(
            3,
            &[
                ("about:blank", "auto_toplevel"),
                (form_url, "typed"),
                (answer_url, "form_submit"),
                ("https://elsewhere.example/next", "link"),
            ],
        );
        let (error, text) = a.call("browser_back", json!({}));
        assert!(error && text.contains("Denied"), "{answer_url}: {text}");
        assert_eq!(a.cards().len(), 2, "{answer_url}: back asks too");
    }
}

#[test]
fn at_full_auto_a_reload_or_back_into_a_post_on_an_ordinary_page_runs_and_is_logged() {
    // Not an order, checkout, payment, booking, banking or security page: the level answers it.
    let a = full_auto_after_a_post("https://shop.example/form", ANSWER);
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    assert_eq!(a.r.runner.count("reload"), 1);
    assert_eq!(
        a.rows_of("browser_reload").last().unwrap().decision,
        "full_auto"
    );
    // Going back onto the answer of the POST runs the same way.
    a.r.runner.lock().nav_history = history(
        3,
        &[
            ("about:blank", "auto_toplevel"),
            ("https://shop.example/form", "typed"),
            (ANSWER, "form_submit"),
            ("https://elsewhere.example/next", "link"),
        ],
    );
    let (error, text) = a.call("browser_back", json!({}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    assert_eq!(a.r.runner.count("back"), 1);
}

/// A Full auto Mono on `form_url` whose click sends a form with `network` (the requests the
/// click caused) and lands on `answer_url`. The click itself may ask (a payment page): it is
/// allowed. Returns the number of cards shown so far.
fn full_auto_sent(form_url: &str, answer_url: &str, network: String) -> (Act, usize) {
    let a = act_with(BrowserLevel::FullAuto, no_limits());
    a.on_at(
        Page {
            title: "Form".into(),
            elements: vec![El::new("e1", "link", "Send")
                .attr("href", answer_url)
                .attr("network", &network)],
            ..Page::default()
        },
        form_url,
    );
    a.answer(Some(UserAnswer::AllowOnce));
    let (error, text) = a.call("browser_click", json!({"ref": "e1"}));
    assert!(!error, "{text}");
    a.r.runner.lock().nav_history = history(
        2,
        &[
            ("about:blank", "auto_toplevel"),
            (form_url, "typed"),
            (answer_url, "form_submit"),
        ],
    );
    let shown = a.cards().len();
    (a, shown)
}

#[test]
fn at_full_auto_a_resend_onto_the_generic_answer_of_a_payment_form_asks() {
    // The answer page says nothing about a payment; the form it answered was on one.
    for (form_url, answer_url) in [
        (
            "https://shop.example/checkout/payment",
            "https://shop.example/submit",
        ),
        (
            "https://shop.example/checkout",
            "https://shop.example/process",
        ),
        (
            "https://tickets.example/order/pay",
            "https://tickets.example/confirm",
        ),
    ] {
        let (a, shown) = full_auto_sent(form_url, answer_url, form_post(answer_url));
        a.answer(Some(UserAnswer::Deny));
        let (error, text) = a.call("browser_reload", json!({}));
        assert!(error && text.contains("Denied"), "{answer_url}: {text}");
        let cards = a.cards();
        assert_eq!(
            cards.len(),
            shown + 1,
            "{answer_url}: the level never answers it"
        );
        let found = categories(cards.last().unwrap());
        assert!(
            found.contains(&Category::Payment),
            "{answer_url}: {found:?}"
        );
        assert_eq!(a.r.runner.count("reload"), 0, "denied: not reloaded");
        // Back and forward onto that answer ask the same way.
        let entries = [
            ("about:blank", "auto_toplevel"),
            (form_url, "typed"),
            (answer_url, "form_submit"),
            ("https://elsewhere.example/next", "link"),
        ];
        a.r.runner.lock().nav_history = history(3, &entries);
        let (error, text) = a.call("browser_back", json!({}));
        assert!(error && text.contains("Denied"), "{answer_url}: {text}");
        assert_eq!(a.cards().len(), shown + 2, "{answer_url}: back asks too");
        a.r.runner.lock().nav_history = history(1, &entries);
        let (error, text) = a.call("browser_forward", json!({}));
        assert!(error && text.contains("Denied"), "{answer_url}: {text}");
        assert_eq!(a.cards().len(), shown + 3, "{answer_url}: forward asks too");
        assert!(categories(a.cards().last().unwrap()).contains(&Category::Payment));
    }
}

#[test]
fn at_full_auto_a_resend_after_a_payment_provider_redirect_asks() {
    // An ordinary looking shop form whose POST went through a payment provider on another site
    // and came back to a generic `/callback`.
    let answer = "https://shop.example/callback";
    let network = json!([
        {"method": "POST", "url": "https://www.paypal.com/checkoutnow", "type": "Document", "statuses": [302], "status": 302},
        {"method": "GET", "url": "https://www.paypal.com/pay/approve", "type": "Document", "statuses": [200], "status": 200},
        {"method": "POST", "url": answer, "type": "Document", "statuses": [200], "status": 200}
    ])
    .to_string();
    let (a, shown) = full_auto_sent("https://shop.example/form", answer, network);
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    assert_eq!(a.cards().len(), shown + 1);
    assert!(categories(a.cards().last().unwrap()).contains(&Category::Payment));
}

#[test]
fn at_full_auto_a_resend_onto_the_generic_answer_of_an_ordinary_form_runs() {
    let answer = "https://shop.example/submit";
    let (a, shown) = full_auto_sent("https://shop.example/contact", answer, form_post(answer));
    assert_eq!(shown, 0, "an ordinary form never asks");
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    assert_eq!(a.r.runner.count("reload"), 1);
    assert_eq!(
        a.rows_of("browser_reload").last().unwrap().decision,
        "full_auto"
    );
    a.r.runner.lock().nav_history = history(
        3,
        &[
            ("about:blank", "auto_toplevel"),
            ("https://shop.example/contact", "typed"),
            (answer, "form_submit"),
            ("https://elsewhere.example/next", "link"),
        ],
    );
    let (error, text) = a.call("browser_back", json!({}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
}

#[test]
fn at_act_a_reload_of_a_post_on_an_ordinary_page_still_asks_and_a_denial_sends_nothing() {
    let a = act_with(BrowserLevel::Act, no_limits());
    a.on_at(
        Page {
            title: "Order form".into(),
            elements: vec![El::new("e1", "link", "Results")
                .attr("href", ANSWER)
                .attr("network", &form_post(ANSWER))],
            ..Page::default()
        },
        "https://shop.example/form",
    );
    let (error, text) = a.call("browser_click", json!({"ref": "e1"}));
    assert!(!error, "{text}");
    a.r.runner.lock().nav_history = history(
        2,
        &[
            ("about:blank", "auto_toplevel"),
            ("https://shop.example/form", "typed"),
            (ANSWER, "form_submit"),
        ],
    );
    let before = a.cards().len();
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    assert_eq!(a.cards().len(), before + 1, "{:?}", a.cards());
    assert_eq!(a.r.runner.count("reload"), 0, "denied: nothing re-sent");
    assert_eq!(
        a.rows_of("browser_reload").last().unwrap().decision,
        "asked_denied"
    );
}

#[test]
fn at_full_auto_a_plain_reload_or_back_to_a_get_page_is_answered_by_the_level() {
    // A GET page: no POST was ever sent from this tab, so a reload never asks.
    let a = act_with(BrowserLevel::FullAuto, no_limits());
    a.on_at(Page::default(), "https://shop.example/list");
    a.r.runner.lock().nav_history = history(
        1,
        &[
            ("about:blank", "auto_toplevel"),
            ("https://shop.example/list", "typed"),
        ],
    );
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(!error, "{text}");
    assert!(a.cards().is_empty(), "{:?}", a.cards());
    assert_eq!(a.r.runner.count("reload"), 1);
    // After a POST was sent from the tab, going back to the GET form page is still free.
    let b = full_auto_after_a_post("https://shop.example/form", ANSWER);
    b.r.runner.lock().nav_history = history(
        2,
        &[
            ("about:blank", "auto_toplevel"),
            ("https://shop.example/form", "typed"),
            (ANSWER, "form_submit"),
        ],
    );
    let (error, text) = b.call("browser_back", json!({}));
    assert!(!error, "{text}");
    assert!(b.cards().is_empty(), "{:?}", b.cards());
    assert_eq!(b.r.runner.count("back"), 1);
}

#[test]
fn at_full_auto_a_reload_into_a_query_routed_checkout_or_password_change_shows_a_card() {
    for (answer_url, category) in [
        (
            "https://shop.example/index.php?route=checkout/confirm",
            Category::Payment,
        ),
        (
            "https://shop.example/index.php?action=pay",
            Category::Payment,
        ),
        (
            "https://shop.example/index.php?route=account/password",
            Category::AccountSecurity,
        ),
    ] {
        let a = full_auto_after_a_post("https://shop.example/form", answer_url);
        a.answer(Some(UserAnswer::Deny));
        let (error, text) = a.call("browser_reload", json!({}));
        assert!(error && text.contains("Denied"), "{answer_url}: {text}");
        let cards = a.cards();
        assert_eq!(cards.len(), 1, "{answer_url}");
        assert!(categories(&cards[0]).contains(&category), "{answer_url}");
        assert_eq!(a.r.runner.count("reload"), 0);
    }
}

#[test]
fn at_full_auto_a_reload_into_a_post_follows_the_users_browser_rules() {
    let with_rule = |rule: &str| {
        let mut a = full_auto_after_a_post("https://form.example/form", ANSWER);
        a.cfg.rules = crate::mono::browser::soul_rules::parse(&format!(
            "## Browser rules\n```browser-rules\n{rule}\n```\n"
        ));
        a.configure(vec![a.path("home/proj")]);
        a.answer(Some(UserAnswer::Deny));
        a
    };
    // An ask rule for the answer's site keeps the ordinary resubmission asking.
    let a = with_rule("ask: any action on shop.example");
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    assert_eq!(a.cards().len(), 1);
    assert!(categories(&a.cards()[0]).contains(&Category::SoulRule));
    assert_eq!(a.r.runner.count("reload"), 0);
    // A block rule refuses it without a card.
    let b = with_rule("block: any action on shop.example");
    let (error, text) = b.call("browser_reload", json!({}));
    assert!(
        error && text.contains("blocked by your browser rules"),
        "{text}"
    );
    assert!(b.cards().is_empty());
    assert_eq!(b.r.runner.count("reload"), 0);
}

#[test]
fn at_full_auto_a_reload_into_a_post_after_an_injection_shows_a_card() {
    let a = full_auto_after_a_post("https://shop.example/form", ANSWER);
    a.up.injection_found(0, "");
    a.answer(Some(UserAnswer::Deny));
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(error && text.contains("Denied"), "{text}");
    assert!(categories(&a.cards()[0]).contains(&Category::Injection));
}

/// Full auto after a POST from `form.example` to an ordinary answer page, with `rule`.
fn full_auto_resend_with_rule(answer_url: &str, rule: &str) -> Act {
    let mut a = full_auto_after_a_post("https://form.example/form", answer_url);
    a.cfg.rules = crate::mono::browser::soul_rules::parse(&format!(
        "## Browser rules\n```browser-rules\n{rule}\n```\n"
    ));
    a.configure(vec![a.path("home/proj")]);
    a.answer(Some(UserAnswer::Deny));
    a
}

#[test]
fn at_full_auto_a_resend_matches_send_post_and_navigate_rules() {
    // A reload onto an ordinary answer page sends (and posts) the form again, and is a
    // navigation: each of these rules keeps it asking.
    for rule in [
        "ask: post on shop.example",
        "ask: send on shop.example",
        "ask: navigate to shop.example",
    ] {
        let a = full_auto_resend_with_rule("https://shop.example/comments", rule);
        let (error, text) = a.call("browser_reload", json!({}));
        assert!(error && text.contains("Denied"), "{rule}: {text}");
        assert_eq!(a.cards().len(), 1, "{rule}");
        assert!(
            categories(&a.cards()[0]).contains(&Category::SoulRule),
            "{rule}"
        );
        assert_eq!(a.r.runner.count("reload"), 0, "{rule}");
    }
    // A `block: send` (or `block: post`) rule refuses it without a card.
    for rule in ["block: send on shop.example", "block: post on shop.example"] {
        let b = full_auto_resend_with_rule("https://shop.example/reply", rule);
        let (error, text) = b.call("browser_reload", json!({}));
        assert!(
            error && text.contains("blocked by your browser rules"),
            "{rule}: {text}"
        );
        assert!(b.cards().is_empty(), "{rule}");
        assert_eq!(b.r.runner.count("reload"), 0, "{rule}");
    }
}

#[test]
fn at_full_auto_a_resend_into_a_checkout_follows_a_payment_category_rule() {
    let a = full_auto_resend_with_rule(
        "https://shop.example/checkout/confirm",
        "block: category payment on shop.example",
    );
    let (error, text) = a.call("browser_reload", json!({}));
    assert!(
        error && text.contains("blocked by your browser rules"),
        "{text}"
    );
    assert!(a.cards().is_empty());
    assert_eq!(a.r.runner.count("reload"), 0);
}
