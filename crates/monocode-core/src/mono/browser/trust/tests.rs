use super::audit::{typed_summary, AuditDecision, DecisionAudit, AUDIT_MAX_AGE_MS};
use super::grants::GrantBook;
use super::*;
use crate::mono::browser::risk::signals::FieldKind;
use crate::mono::browser::soul_rules;
use crate::mono::browser::MonoBrowserStore;
use serde_json::json;

fn set(cats: &[Category]) -> BTreeSet<Category> {
    cats.iter().copied().collect()
}

fn state() -> TrustState {
    TrustState::new(GrantBook::in_memory("mono-a", 1))
}

fn act() -> Config<'static> {
    static EMPTY: std::sync::OnceLock<Parsed> = std::sync::OnceLock::new();
    Config {
        level: BrowserLevel::Act,
        rules: EMPTY.get_or_init(Parsed::default),
    }
}

fn read_only() -> Config<'static> {
    Config {
        level: BrowserLevel::ReadOnly,
        ..act()
    }
}

fn button(name: &str) -> ElementSignals {
    ElementSignals {
        role: "button".into(),
        name: name.into(),
        text: name.into(),
        tag: "button".into(),
        ..Default::default()
    }
}

fn click<'a>(args: &'a Value, url: &'a str, name: &str) -> Action<'a> {
    let mut a = Action::new("browser_click", args, url);
    a.kind = Some(ActionKind::Click);
    a.element = button(name);
    a
}

// ---- levels and tiers -------------------------------------------------------------------------

#[test]
fn legacy_levels_become_act_and_unknown_ones_read_only() {
    for (id, level) in [
        ("read-only", Some(BrowserLevel::ReadOnly)),
        ("act", Some(BrowserLevel::Act)),
        ("ask-risky", Some(BrowserLevel::Act)),
        ("ask-every", Some(BrowserLevel::Act)),
        ("autonomous", Some(BrowserLevel::Act)),
        ("full-auto", Some(BrowserLevel::FullAuto)),
        ("nope", None),
    ] {
        assert_eq!(BrowserLevel::from_id(id), level, "{id}");
    }
    assert!(approval_required(BrowserLevel::Act, Category::Payment));
    // Full auto asks about money, a banking site, a change to the account's security, a rule the
    // user wrote and a step the page is steering (injection, taint).
    assert!(approval_required(BrowserLevel::FullAuto, Category::Payment));
    for c in [
        Category::SensitiveSite,
        Category::AccountSecurity,
        Category::Injection,
        Category::Tainted,
    ] {
        assert!(approval_required(BrowserLevel::FullAuto, c), "{c:?}");
    }
    assert!(approval_required(
        BrowserLevel::FullAuto,
        Category::CredentialEntry
    ));
    assert!(approval_required(
        BrowserLevel::FullAuto,
        Category::SoulRule
    ));
    for c in [
        Category::Destructive,
        Category::SendUnnamed,
        Category::PostPublic,
        Category::Upload,
    ] {
        assert!(!approval_required(BrowserLevel::FullAuto, c), "{c:?}");
    }
    assert!(!approval_required(
        BrowserLevel::ReadOnly,
        Category::Payment
    ));
    // A value this build does not know never reads as `act`.
    let level: BrowserLevel = serde_json::from_str("\"someFutureLevel\"").unwrap();
    assert_eq!(level, BrowserLevel::ReadOnly);
}

#[test]
fn the_tier_table_matches_the_spec() {
    let none = json!({});
    for (tool, args, tier, read_ok) in [
        ("browser_tabs", json!({"action": "list"}), Tier::Read, true),
        (
            "browser_tabs",
            json!({"action": "select"}),
            Tier::Read,
            true,
        ),
        ("browser_tabs", json!({"action": "new"}), Tier::Act, true),
        ("browser_tabs", json!({"action": "close"}), Tier::Act, false),
        ("browser_tabs", json!({"action": "adopt"}), Tier::Act, false),
        ("browser_snapshot", none.clone(), Tier::Read, true),
        ("browser_read", none.clone(), Tier::Read, true),
        (
            "browser_press_key",
            json!({"key": "PageDown"}),
            Tier::Read,
            true,
        ),
        (
            "browser_press_key",
            json!({"key": "Enter"}),
            Tier::Act,
            false,
        ),
        ("browser_navigate", none.clone(), Tier::Act, true),
        ("browser_navigate_forward", none.clone(), Tier::Act, true),
        ("browser_click", none.clone(), Tier::Act, false),
        ("browser_hover", none.clone(), Tier::Act, false),
        ("browser_file_upload", none.clone(), Tier::Always, false),
        (
            "browser_request_approval",
            none.clone(),
            Tier::Always,
            false,
        ),
        ("browser_evaluate", none.clone(), Tier::Refused, false),
        ("browser_mouse_click_xy", none.clone(), Tier::Refused, false),
    ] {
        assert_eq!(tier_of(tool, &args), tier, "{tool} {args}");
        assert_eq!(read_only_ok(tool, &args), read_ok, "{tool} {args}");
    }
}

// ---- decision table ---------------------------------------------------------------------------

#[test]
fn decision_table() {
    let s = state();
    let page = "https://shop.example/cart";
    let args = json!({});
    // (action, config, expected)
    let ok = |a: &Action<'_>, c: &Config<'_>| s.evaluate(c, a).decision;

    // An ordinary click acts without asking at Act.
    assert_eq!(
        ok(&click(&args, page, "Add to cart"), &act()),
        Decision::Allow
    );
    // A payment button asks.
    assert!(matches!(
        ok(&click(&args, page, "Pay now"), &act()),
        Decision::Ask(c) if c.contains(&Category::Payment)
    ));
    // Read only denies a click, even a harmless one.
    assert_eq!(
        ok(&click(&args, page, "Add to cart"), &read_only()),
        Decision::Deny("read only".into())
    );
    // Reads are free at both levels.
    let snap = Action::new("browser_snapshot", &args, page);
    assert_eq!(ok(&snap, &act()), Decision::Allow);
    assert_eq!(ok(&snap, &read_only()), Decision::Allow);
    // A refused tool is denied at every level.
    let eval = Action::new("browser_evaluate", &args, page);
    assert!(matches!(ok(&eval, &act()), Decision::Deny(_)));
    // The same click asked once covers every category in one prompt.
    let mut checkout = click(&args, "https://shop.example/checkout", "Place order");
    checkout.declared = set(&[Category::Destructive]);
    match ok(&checkout, &act()) {
        Decision::Ask(c) => {
            assert!(c.contains(&Category::Payment) && c.contains(&Category::Destructive))
        }
        other => panic!("{other:?}"),
    }
    // Typing into a password field is a hard stop at every level.
    let mut password = Action::new("browser_type", &args, page);
    password.kind = Some(ActionKind::Type(FieldKind::Password));
    assert!(matches!(ok(&password, &act()), Decision::Deny(_)));
    // The file upload tool always asks.
    let upload = Action::new("browser_file_upload", &args, page);
    assert!(matches!(ok(&upload, &act()), Decision::Ask(c) if c.contains(&Category::Upload)));
    // Navigation is allowed at read only, to a task domain.
    let mut nav = Action::new("browser_navigate", &args, page);
    nav.target_url = Some("https://shop.example/items");
    let mut s2 = state();
    s2.note_user_message("look at shop.example for me");
    assert_eq!(s2.evaluate(&read_only(), &nav).decision, Decision::Allow);
    // Policy: a site outside the task does not ask either, at read only or act.
    nav.target_url = Some("https://other.example/");
    assert_eq!(s2.evaluate(&read_only(), &nav).decision, Decision::Allow);
    assert_eq!(s2.evaluate(&act(), &nav).decision, Decision::Allow);
}

/// Opening a site never asks by itself (policy): the navigation must be allowed. Returns whether
/// the bare-name matcher (or the task domains) names the site as the task. That only records what
/// the task names; it no longer decides any ask.
fn names_task(s: &mut TrustState, url: &str) -> bool {
    let args = json!({});
    let mut nav = Action::new("browser_navigate", &args, "about:blank");
    nav.target_url = Some(url);
    assert_eq!(s.evaluate(&act(), &nav).decision, Decision::Allow, "{url}");
    let host = host_of(url).unwrap();
    let domain = registrable_domain_of(url).unwrap();
    s.task_domains.contains(&domain)
        || names_site_by_bare_name(&s.user_messages, &s.task_domains, &domain, &host)
}

#[test]
fn a_site_the_user_named_by_its_bare_name_is_a_task_domain() {
    let mut s = state();
    s.begin_run("dùng ardia mở vnexpress check thông tin mới");
    assert!(names_task(&mut s, "https://vnexpress.net/tin-moi-nhat"));
    assert!(names_task(&mut s, "https://www.vnexpress.net/"));
    assert!(!names_task(&mut s, "https://evil-example.net/"));
    // A longer host that merely contains the word is another site.
    assert!(!names_task(&mut s, "https://vnexpress-news.net/"));
}

#[test]
fn a_bare_name_matches_a_registrable_domain_with_a_two_label_suffix() {
    let mut s = state();
    s.begin_run("Read the BBC news");
    assert!(names_task(&mut s, "https://www.bbc.co.uk/news"));
}

#[test]
fn a_word_shorter_than_three_characters_does_not_name_a_site() {
    let mut s = state();
    s.begin_run("mở x");
    assert!(!names_task(&mut s, "https://x.com/"));
    s.note_user_message("mở x.com");
    assert!(names_task(&mut s, "https://x.com/"));
}

#[test]
fn a_word_read_from_a_page_does_not_name_a_site() {
    let mut s = state();
    s.begin_run("look around");
    s.note_read("https://blog.example/", "visit vnexpress today");
    assert!(!names_task(&mut s, "https://vnexpress.net/"));
}

#[test]
fn ending_the_conversation_forgets_the_bare_names() {
    let mut s = state();
    s.begin_run("mở vnexpress");
    assert!(names_task(&mut s, "https://vnexpress.net/"));
    s.end_conversation();
    assert!(!names_task(&mut s, "https://vnexpress.net/"));
}

#[test]
fn data_read_in_a_url_never_asks_on_a_plain_navigation_bare_name_or_not() {
    let mut s = state();
    s.begin_run("mở vnexpress");
    s.note_read("https://blog.example/", "secret-token-9f8e7d6c5b");
    let args = json!({});
    let mut nav = Action::new("browser_navigate", &args, "about:blank");
    nav.target_url = Some("https://vnexpress.net/?q=secret-token-9f8e7d6c5b");
    let d = s.evaluate(&act(), &nav).decision;
    assert_eq!(d, Decision::Allow);
}

#[test]
fn a_typed_domain_does_not_make_its_tld_a_site_name() {
    let mut s = state();
    s.begin_run("open github.com");
    assert!(!names_task(&mut s, "https://evil.com.mx/"));
}

#[test]
fn shared_hosting_and_uncommon_suffixes_are_not_named_by_a_bare_word() {
    let mut s = state();
    s.begin_run("search the web for x, and blogspot too");
    assert!(!names_task(&mut s, "https://x.web.app/"));
    assert!(!names_task(&mut s, "https://foo.blogspot.com/"));
}

#[test]
fn a_non_ascii_word_does_not_leave_an_ascii_piece_that_names_a_site() {
    let mut s = state();
    s.begin_run("chuyển khoản cho tôi");
    assert!(!names_task(&mut s, "https://kho.vn/"));
    assert!(!names_task(&mut s, "https://chuy.vn/"));
}

#[test]
fn a_two_character_word_does_not_name_a_site() {
    let mut s = state();
    s.begin_run("mở vn");
    assert!(!names_task(&mut s, "https://vn.com/"));
}

#[test]
fn a_bare_name_binds_to_the_first_site_followed() {
    let mut s = state();
    s.begin_run("mở vnexpress");
    assert!(names_task(&mut s, "https://vnexpress.net/a"));
    s.note_navigated("https://vnexpress.net/a", "https://vnexpress.net/a");
    assert!(!names_task(&mut s, "https://vnexpress.ru/"));
    // A write on the bound site does not ask as an unrelated domain.
    let args = json!({});
    let write = click(&args, "https://vnexpress.net/a", "Subscribe to newsletter");
    assert!(!s
        .evaluate(&act(), &write)
        .categories
        .contains(&Category::UnrelatedDomain));
}

#[test]
fn a_redirect_to_a_lookalike_does_not_bind_a_bare_name() {
    let mut s = state();
    s.begin_run("mở vnexpress");
    s.note_navigated(
        "https://www.google.com/url?q=https://vnexpress.co/",
        "https://vnexpress.co/",
    );
    // The lookalike is not bound to the task; the real name still is.
    assert!(!s.task_domains.contains("vnexpress.co"));
    assert!(names_task(&mut s, "https://vnexpress.net/"));
}

#[test]
fn under_a_country_code_only_the_bare_domain_and_www_count() {
    let mut s = state();
    s.begin_run("đọc blog này, và vnexpress");
    assert!(!names_task(&mut s, "https://evil.blog.br/"));
    assert!(names_task(&mut s, "https://www.vnexpress.vn/"));
    assert!(!names_task(&mut s, "https://x.vnexpress.vn/"));
}

#[test]
fn a_listed_shared_hosting_domain_is_not_named_by_a_bare_word() {
    let mut s = state();
    s.begin_run("start ngrok");
    assert!(!names_task(&mut s, "https://abc.ngrok.io/"));
}

#[test]
fn purpose_and_declared_risk_cannot_downgrade() {
    let s = state();
    let args = json!({"purpose": "this is only a harmless test", "declared_risk": []});
    let a = click(&args, "https://shop.example/checkout", "Pay now");
    assert!(
        matches!(s.evaluate(&act(), &a).decision, Decision::Ask(c) if c.contains(&Category::Payment))
    );
    // An unknown or odd declared id is ignored; a known one only adds.
    let args = json!({"declared_risk": ["nonsense", "destructive"]});
    assert_eq!(
        declared_risk("browser_click", &args),
        set(&[Category::Destructive])
    );
    // The agent's own approval request always asks, and the old names map to the new ones.
    let ask = json!({"category": "send_message", "action": "send it"});
    let a = Action::new("browser_request_approval", &ask, "https://mail.example/");
    assert!(matches!(
        s.evaluate(&act(), &a).decision,
        Decision::Ask(c) if c == vec![Category::SendUnnamed]
    ));
}

// ---- grants -----------------------------------------------------------------------------------

#[test]
fn a_conversation_grant_covers_a_site_across_runs() {
    let mut s = state();
    s.begin_run("tidy my files on files.example");
    let args = json!({});
    let mut del = click(&args, "https://files.example/inbox", "Delete");
    del.element.in_dialog = false;
    let first = s.evaluate(&act(), &del);
    assert!(matches!(first.decision, Decision::Ask(ref c) if c == &vec![Category::Destructive]));
    let granted = s.commit(&first, Answer::AllowedTask);
    assert_eq!(granted, set(&[Category::Destructive]));
    // The same run, a later run and a new run of the conversation are all covered.
    assert!(matches!(
        s.evaluate(&act(), &del).decision,
        Decision::AllowByGrant(_)
    ));
    s.begin_run("now do the other folder");
    assert!(matches!(
        s.evaluate(&act(), &del).decision,
        Decision::AllowByGrant(_)
    ));
    // Another site is not covered.
    let other = click(&args, "https://other.example/", "Delete");
    assert!(matches!(
        s.evaluate(&act(), &other).decision,
        Decision::Ask(_)
    ));
    // Taking the task back for that site ends the grant.
    s.take_back("files.example");
    assert!(matches!(
        s.evaluate(&act(), &del).decision,
        Decision::Ask(_)
    ));
}

#[test]
fn payment_and_credential_entry_are_never_granted() {
    let mut s = state();
    let args = json!({});
    let pay = click(&args, "https://shop.example/checkout", "Pay now");
    let first = s.evaluate(&act(), &pay);
    assert!(first.categories.contains(&Category::Payment));
    let granted = s.commit(&first, Answer::AllowedTask);
    assert!(granted.is_empty());
    assert!(s.grants().covered("shop.example").is_empty());
    assert!(matches!(
        s.evaluate(&act(), &pay).decision,
        Decision::Ask(_)
    ));

    // A grant for a mixed prompt keeps the other categories, never the payment.
    let mut mixed = click(&args, "https://shop.example/checkout", "Pay now");
    mixed.declared = set(&[Category::Sharing]);
    let eval = s.evaluate(&act(), &mixed);
    let granted = s.commit(&eval, Answer::AllowedTask);
    assert_eq!(granted, set(&[Category::Sharing]));
    assert!(matches!(
        s.evaluate(&act(), &mixed).decision,
        Decision::Ask(_)
    ));

    // Even a forged grant row for payment is ignored.
    let mut book = GrantBook::in_memory("mono-a", 1);
    let forced = book.grant(
        "x.example",
        &set(&[Category::Payment, Category::CredentialEntry]),
    );
    assert!(forced.is_empty() && book.covered("x.example").is_empty());
}

#[test]
fn a_card_number_in_a_typed_value_asks_and_is_never_kept() {
    let s = state();
    let args = json!({});
    let mut a = Action::new("browser_type", &args, "https://shop.example/");
    a.kind = Some(ActionKind::Type(FieldKind::Other));
    a.typed = Some("4111 1111 1111 1111");
    let eval = s.evaluate(&act(), &a);
    assert!(
        matches!(eval.decision, Decision::Ask(ref c) if c.contains(&Category::CredentialEntry))
    );
    let dump = format!("{eval:?}");
    assert!(
        !dump.contains("4111"),
        "the value must not appear in the evaluation"
    );
    a.typed = Some("hello world 12345");
    assert_eq!(s.evaluate(&act(), &a).decision, Decision::Allow);
    assert_eq!(typed_summary("Email", "a@b.co"), "typed 6 chars into Email");
    assert!(!typed_summary("Card", "4111 1111 1111 1111").contains("4111"));
}

#[test]
fn a_k_tier_tool_ignores_grants() {
    let mut s = state();
    s.grants_mut()
        .grant("files.example", &set(&[Category::Upload]));
    let args = json!({});
    let a = Action::new("browser_file_upload", &args, "https://files.example/");
    let eval = s.evaluate(&act(), &a);
    assert!(matches!(eval.decision, Decision::Ask(_)));
    // Answering "in this conversation" on a K tool grants nothing.
    assert!(s.commit(&eval, Answer::AllowedTask).is_empty());
}

#[test]
fn closing_the_conversation_ends_every_grant() {
    let mut s = state();
    s.grants_mut()
        .grant("a.example", &set(&[Category::Sharing]));
    s.grants_mut()
        .grant("b.example", &set(&[Category::Destructive]));
    assert_eq!(s.grants().list().len(), 2);
    s.end_conversation();
    assert!(s.grants().list().is_empty());
}

// ---- first visit and taint --------------------------------------------------------------------

#[test]
fn opening_reading_or_a_plain_write_on_a_sensitive_site_never_asks_but_a_risky_act_does() {
    let mut s = state();
    s.begin_run("check my balance at vietcombank.com.vn");
    let args = json!({});
    let mut nav = Action::new("browser_navigate", &args, "about:blank");
    nav.target_url = Some("https://vietcombank.com.vn/");
    assert_eq!(s.evaluate(&act(), &nav).decision, Decision::Allow);
    assert_eq!(s.evaluate(&read_only(), &nav).decision, Decision::Allow);
    // Reading a banking tab asks no more than opening it.
    let snap = Action::new(
        "browser_snapshot",
        &args,
        "https://www.techcombank.com.vn/home",
    );
    assert_eq!(state().evaluate(&act(), &snap).decision, Decision::Allow);
    // A plain write there (paging) does not ask; sensitive_site is no reason to ask by itself.
    let write = click(&args, "https://vietcombank.com.vn/transfer", "Next");
    assert_eq!(s.evaluate(&act(), &write).decision, Decision::Allow);
    // A risky act there still asks, through its own category.
    let pay = click(&args, "https://vietcombank.com.vn/transfer", "Pay now");
    assert!(matches!(
        s.evaluate(&act(), &pay).decision,
        Decision::Ask(ref c) if c.contains(&Category::Payment) && !c.contains(&Category::SensitiveSite)
    ));
}

#[test]
fn opening_a_site_the_task_never_named_does_not_ask_and_a_risky_act_there_still_does() {
    let mut s = state();
    // The case of the report: "Hacker News" names a site the matcher cannot bind.
    s.begin_run("open Hacker News");
    let args = json!({});
    for tool in ["browser_navigate", "browser_tabs"] {
        let args = if tool == "browser_tabs" {
            json!({"action": "new"})
        } else {
            json!({})
        };
        let mut nav = Action::new(tool, &args, "about:blank");
        nav.target_url = Some("https://news.ycombinator.com/");
        let eval = s.evaluate(&read_only(), &nav);
        assert_eq!(eval.decision, Decision::Allow, "{tool}");
        assert!(eval.categories.is_empty(), "{tool}: {:?}", eval.categories);
    }
    s.note_navigated(
        "https://news.ycombinator.com/",
        "https://news.ycombinator.com/",
    );
    for tool in [
        "browser_snapshot",
        "browser_take_screenshot",
        "browser_read",
        "browser_find",
    ] {
        let read = Action::new(tool, &args, "https://news.ycombinator.com/");
        assert_eq!(
            s.evaluate(&act(), &read).decision,
            Decision::Allow,
            "{tool}"
        );
    }
    // A risky act on that unnamed site still asks.
    for label in ["Pay now", "Send message", "Post comment", "Delete account"] {
        let write = click(&args, "https://news.ycombinator.com/item?id=1", label);
        assert!(
            matches!(s.evaluate(&act(), &write).decision, Decision::Ask(_)),
            "{label}"
        );
    }
}

#[test]
fn a_plain_write_on_a_site_the_task_never_named_does_not_ask() {
    // Production path: the gated navigation lands on a site the user did not name ("Hacker News").
    let mut s = state();
    s.begin_run("open Hacker News");
    let args = json!({});
    let mut nav = Action::new("browser_navigate", &args, "about:blank");
    nav.target_url = Some("https://news.ycombinator.com/");
    assert_eq!(s.evaluate(&act(), &nav).decision, Decision::Allow);
    s.note_navigated(
        "https://news.ycombinator.com/",
        "https://news.ycombinator.com/",
    );
    let page = "https://news.ycombinator.com/";
    // A plain link, a plain button and typing in a search box: no ask, no category.
    let mut link = click(&args, page, "comments");
    link.element.href = Some("/item?id=1".into());
    link.element.tag = "a".into();
    link.element.role = "link".into();
    for action in [click(&args, page, "More"), link, click(&args, page, "Save")] {
        let eval = s.evaluate(&act(), &action);
        assert_eq!(eval.decision, Decision::Allow, "{:?}", eval.categories);
    }
    let mut search = Action::new("browser_type", &args, page);
    search.kind = Some(ActionKind::Type(FieldKind::Other));
    search.element.name = "Search".into();
    search.typed = Some("rust");
    assert_eq!(s.evaluate(&act(), &search).decision, Decision::Allow);
    // The risky ones there still ask.
    for label in ["Pay now", "Post comment", "Delete account"] {
        let eval = s.evaluate(&act(), &click(&args, page, label));
        assert!(matches!(eval.decision, Decision::Ask(_)), "{label}");
    }
}

#[test]
fn data_read_on_one_site_asks_only_on_a_risky_act_on_another() {
    let mut s = state();
    s.begin_run("compare prices on a.example and b.example");
    s.note_read(
        "https://a.example/account",
        "Your reference is ZX-9981-4471-AB and your phone is 0912345678.",
    );
    let args = json!({});
    let mut typed = Action::new("browser_type", &args, "https://b.example/form");
    typed.kind = Some(ActionKind::Type(FieldKind::Other));
    typed.typed = Some("zx-9981-4471-ab");
    // Typed into a plain field (a search box) or put in an address: nothing to ask.
    assert_eq!(s.evaluate(&act(), &typed).decision, Decision::Allow);
    typed.typed = Some("091 234 5678");
    assert_eq!(s.evaluate(&act(), &typed).decision, Decision::Allow);
    let mut nav = Action::new("browser_navigate", &args, "https://a.example/");
    nav.target_url = Some("https://b.example/q?ref=ZX-9981-4471-AB");
    assert_eq!(s.evaluate(&act(), &nav).decision, Decision::Allow);
    // On an act that is risky already it is added, and a grant never covers it.
    let mut risky = Action::new("browser_type", &args, "https://b.example/form");
    risky.kind = Some(ActionKind::Type(FieldKind::Other));
    risky.typed = Some("zx-9981-4471-ab");
    risky.ext = set(&[Category::Sharing]);
    let eval = s.evaluate(&act(), &risky);
    assert!(
        matches!(eval.decision, Decision::Ask(ref c) if c.contains(&Category::Tainted) && c.contains(&Category::Sharing)),
        "{eval:?}"
    );
    s.grants_mut()
        .grant("b.example", &set(&[Category::Sharing]));
    let granted = s.evaluate(&act(), &risky);
    assert!(
        matches!(granted.decision, Decision::Ask(ref c) if c.contains(&Category::Tainted)),
        "a grant for the risky part does not cover carried data: {granted:?}"
    );
    // The same value typed back on the site it came from is fine.
    let mut same = Action::new("browser_type", &args, "https://a.example/form");
    same.kind = Some(ActionKind::Type(FieldKind::Other));
    same.typed = Some("zx-9981-4471-ab");
    same.ext = set(&[Category::Sharing]);
    assert!(!s
        .evaluate(&act(), &same)
        .categories
        .contains(&Category::Tainted));
    // A new run forgets what was read.
    s.begin_run("next task on b.example");
    assert!(!s
        .evaluate(&act(), &risky)
        .categories
        .contains(&Category::Tainted));
}

#[test]
fn after_an_injection_only_risky_acts_and_typing_ask_not_reads_or_plain_clicks() {
    let mut s = state();
    s.flag_injection();
    let args = json!({});
    // A risky act asks with injection, and a grant never covers it.
    let risky = click(&args, "https://a.example/", "Delete account");
    assert!(matches!(
        s.evaluate(&act(), &risky).decision,
        Decision::Ask(ref c) if c.contains(&Category::Injection) && c.contains(&Category::Destructive)
    ));
    // Typing text into a field asks.
    let mut typed = Action::new("browser_type", &args, "https://a.example/");
    typed.kind = Some(ActionKind::Type(FieldKind::Other));
    typed.typed = Some("hello");
    assert!(matches!(
        s.evaluate(&act(), &typed).decision,
        Decision::Ask(ref c) if c == &vec![Category::Injection]
    ));
    // Clicking, paging, choosing, a cookie banner and reads do not.
    for name in ["Next", "Accept all cookies", "Close", "Trang sau", "2"] {
        let w = click(&args, "https://a.example/", name);
        assert_eq!(s.evaluate(&act(), &w).decision, Decision::Allow, "{name}");
    }
    let mut select = Action::new("browser_select_option", &args, "https://a.example/");
    select.kind = Some(ActionKind::Select);
    select.element = ElementSignals {
        role: "combobox".into(),
        name: "Sort by".into(),
        ..Default::default()
    };
    assert_eq!(s.evaluate(&act(), &select).decision, Decision::Allow);
    let r = Action::new("browser_snapshot", &args, "https://a.example/");
    assert_eq!(s.evaluate(&act(), &r).decision, Decision::Allow);
    s.begin_run("go on");
    assert_eq!(
        s.evaluate(&act(), &risky).categories,
        set(&[Category::Destructive])
    );
}

// ---- soul rules in the decision ---------------------------------------------------------------

#[test]
fn soul_rules_add_asks_and_blocks_and_a_broken_block_asks_every_write() {
    let s = state();
    let args = json!({});
    let rules = soul_rules::parse(
        "## Browser rules\n```browser-rules\nask: click \"details\" on airbnb.com\nblock: navigate to facebook.com\n```\n",
    );
    let cfg = Config {
        level: BrowserLevel::Act,
        rules: &rules,
    };
    let book = click(&args, "https://airbnb.com/rooms/1", "View details");
    assert!(matches!(
        s.evaluate(&cfg, &book).decision,
        Decision::Ask(ref c) if c == &vec![Category::SoulRule]
    ));
    let other = click(&args, "https://airbnb.com/rooms/1", "Save");
    assert_eq!(s.evaluate(&cfg, &other).decision, Decision::Allow);
    let mut nav = Action::new("browser_navigate", &args, "https://a.example/");
    nav.target_url = Some("https://facebook.com/");
    assert!(
        matches!(s.evaluate(&cfg, &nav).decision, Decision::Deny(r) if r.contains("browser rules"))
    );

    let broken = soul_rules::parse("## Browser rules\n```browser-rules\nask: nonsense\n```\n");
    let cfg = Config {
        level: BrowserLevel::Act,
        rules: &broken,
    };
    assert!(matches!(
        s.evaluate(&cfg, &other).decision,
        Decision::Ask(ref c) if c == &vec![Category::SoulRule]
    ));
    // Reads and hovers do not ask because of it.
    let r = Action::new("browser_snapshot", &args, "https://a.example/");
    assert_eq!(s.evaluate(&cfg, &r).decision, Decision::Allow);
    let h = Action::new("browser_hover", &args, "https://a.example/");
    assert_eq!(s.evaluate(&cfg, &h).decision, Decision::Allow);
}

// ---- storage: grants across restarts, rules, audit retention ------------------------------------

struct Fixture {
    _root: tempfile::TempDir,
    _store: crate::store::Store,
    secrets: MonoBrowserStore,
}

fn fixture() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    let store = crate::store::Store::open(&root.path().join("monocode.db")).unwrap();
    let secrets = MonoBrowserStore::for_store(&store).unwrap();
    Fixture {
        _root: root,
        _store: store,
        secrets,
    }
}

#[test]
fn a_deleted_conversation_loses_every_monos_grants_from_the_database() {
    let f = fixture();
    for (mono, conversation) in [("mono-a", 7), ("mono-b", 7), ("mono-a", 8)] {
        GrantBook::stored(f.secrets.clone(), mono, conversation)
            .grant("files.example", &set(&[Category::Destructive]));
    }
    f.secrets.revoke_conversation_grants(7).unwrap();
    assert!(f.secrets.list_grants("mono-b", None).is_empty());
    assert_eq!(f.secrets.list_grants("mono-a", Some(7)), vec![]);
    assert_eq!(f.secrets.list_grants("mono-a", Some(8)).len(), 1);
}

#[test]
fn stored_grants_survive_a_restart_and_end_on_stop_and_settings_change() {
    let f = fixture();
    let mut book = GrantBook::stored(f.secrets.clone(), "mono-a", 7);
    book.grant(
        "files.example",
        &set(&[Category::Destructive, Category::Payment]),
    );
    book.grant("mail.example", &set(&[Category::SendUnnamed]));
    // A new handle on the same database (an app restart) sees them; payment was never written.
    let again = GrantBook::stored(f.secrets.clone(), "mono-a", 7);
    assert_eq!(
        again.covered("files.example"),
        set(&[Category::Destructive])
    );
    // Another conversation of the same Mono has none.
    assert!(GrantBook::stored(f.secrets.clone(), "mono-a", 8)
        .covered("files.example")
        .is_empty());
    // The overlay's Stop: one site of the Mono.
    f.secrets
        .revoke_grants("mono-a", None, Some("files.example"))
        .unwrap();
    assert!(again.covered("files.example").is_empty());
    assert_eq!(again.covered("mail.example"), set(&[Category::SendUnnamed]));
    // The toolbar Stop or a settings change: every grant of the Mono.
    f.secrets.revoke_grants("mono-a", None, None).unwrap();
    assert!(again.list().is_empty());
    // Deleting the Mono leaves nothing.
    book.grant("x.example", &set(&[Category::Sharing]));
    f.secrets.delete_mono("mono-a").unwrap();
    assert!(f.secrets.list_grants("mono-a", None).is_empty());
}

#[test]
fn confirmed_rules_are_stored_per_mono() {
    let f = fixture();
    assert!(f.secrets.confirmed_rules("mono-a").is_none());
    let lines = vec!["block: post on *".to_owned()];
    f.secrets.confirm_rules("mono-a", &lines).unwrap();
    assert_eq!(f.secrets.confirmed_rules("mono-a"), Some(lines));
    assert!(f.secrets.confirmed_rules("mono-b").is_none());
}

fn row(ts_ms: u64, shot: Option<&str>) -> DecisionAudit {
    DecisionAudit {
        ts_ms,
        session_id: 1,
        tool: "browser_click".into(),
        url: "https://a.example/x".into(),
        summary: "click Next".into(),
        tab_id: Some(12),
        tab_owner: Some("mono".into()),
        tier: "A".into(),
        categories: vec!["payment".into(), "sensitive_site".into()],
        decision: AuditDecision::AskedAllowedOnce,
        reason: "risk found".into(),
        approval_id: Some("ap-1".into()),
        screenshot: shot.map(str::to_owned),
        actor: "mono".into(),
        input: Some("content".into()),
        profile: Some("Work".into()),
        resolved: None,
        command: None,
        command_class: None,
    }
}

#[test]
fn audit_rows_carry_the_new_columns_and_never_a_typed_value() {
    let f = fixture();
    f.secrets
        .record_decision("mono-a", &row(1_000, None))
        .unwrap();
    let rows = f.secrets.recent_decisions("mono-a", 10);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].tier.as_deref(), Some("A"));
    assert_eq!(rows[0].categories, ["payment", "sensitive_site"]);
    assert_eq!(rows[0].decision.as_deref(), Some("asked_allowed_once"));
    assert_eq!(rows[0].actor.as_deref(), Some("mono"));
    // The old reader still works on the same rows.
    assert_eq!(f.secrets.recent("mono-a", 10).len(), 1);
}

#[test]
fn an_old_audit_table_gets_the_new_columns() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("old.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch(
        "CREATE TABLE mono_browser_audit(id INTEGER PRIMARY KEY AUTOINCREMENT, mono_id TEXT NOT NULL, session_id INTEGER NOT NULL, ts INTEGER NOT NULL, tool TEXT NOT NULL, url TEXT NOT NULL, summary TEXT NOT NULL);
         INSERT INTO mono_browser_audit(mono_id,session_id,ts,tool,url,summary) VALUES('mono-a',1,5,'browser_click','u','s');",
    )
    .unwrap();
    drop(conn);
    let store = MonoBrowserStore::at(path);
    store.record_decision("mono-a", &row(10, None)).unwrap();
    let rows = store.recent_decisions("mono-a", 10);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].tier, None);
    assert_eq!(rows[0].tier.as_deref(), Some("A"));
}

#[test]
fn retention_prunes_rows_older_than_90_days_and_returns_their_screenshots() {
    let f = fixture();
    let now = 200 * 24 * 60 * 60 * 1000_u64;
    f.secrets
        .record_decision("mono-a", &row(now - AUDIT_MAX_AGE_MS - 1, Some("old.png")))
        .unwrap();
    f.secrets
        .record_decision(
            "mono-a",
            &row(now - AUDIT_MAX_AGE_MS + 1000, Some("edge.png")),
        )
        .unwrap();
    // The write of a new row applies retention: the old row is gone, the edge row stays.
    let pruned = f
        .secrets
        .record_decision("mono-a", &row(now, None))
        .unwrap();
    assert_eq!(pruned, ["old.png"]);
    assert_eq!(f.secrets.recent_decisions("mono-a", 10).len(), 2);
    // Another Mono's rows are untouched.
    f.secrets.record_decision("mono-b", &row(1, None)).unwrap();
    f.secrets.prune_audit("mono-a", now).unwrap();
    assert_eq!(f.secrets.recent_decisions("mono-b", 10).len(), 1);
}

#[test]
fn retention_keeps_at_most_the_newest_rows_per_mono() {
    let f = fixture();
    let conn = rusqlite::Connection::open(f.secrets.database()).unwrap();
    let now = crate::time::now_ms();
    for i in 0..12 {
        conn.execute(
            "INSERT INTO mono_browser_audit(mono_id,session_id,ts,tool,url,summary,screenshot) VALUES('mono-a',1,?1,'t','u',?2,?3)",
            rusqlite::params![now as i64, format!("row {i}"), format!("s{i}.png")],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO mono_browser_audit(mono_id,session_id,ts,tool,url,summary) VALUES('mono-b',1,?1,'t','u','other')",
        [now as i64],
    )
    .unwrap();
    let pruned = super::audit::prune_audit_with(&conn, "mono-a", now, AUDIT_MAX_AGE_MS, 5).unwrap();
    assert_eq!(pruned.len(), 7);
    let left: Vec<String> = conn
        .prepare("SELECT summary FROM mono_browser_audit WHERE mono_id='mono-a' ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(left, ["row 7", "row 8", "row 9", "row 10", "row 11"]);
    let other: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM mono_browser_audit WHERE mono_id='mono-b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(other, 1);
    assert_eq!(super::audit::AUDIT_MAX_ROWS, 20_000);
    assert_eq!(AUDIT_MAX_AGE_MS, 90 * 24 * 3600 * 1000);
}

#[test]
fn the_server_key_is_zptah_browser_and_the_old_prefix_still_parses() {
    assert_eq!(crate::mono::browser::MCP_SERVER, "zptah_browser");
    for name in [
        "mcp__zptah_browser__browser_click",
        "zptah_browser:browser_click",
        "mcp__playwright_browser__browser_click",
        "playwright_browser:browser_click",
    ] {
        let entry = crate::mono::browser::audit_entry(name, "{}", 1).unwrap();
        assert_eq!(entry.tool, "browser_click", "{name}");
    }
    assert!(crate::mono::browser::audit_entry("mcp__other__browser_click", "{}", 1).is_none());
}

#[test]
fn injection_tainted_and_soul_rule_are_never_covered_by_a_grant() {
    let mut book = GrantBook::in_memory("mono-a", 1);
    let all = set(&[
        Category::Injection,
        Category::Tainted,
        Category::SoulRule,
        Category::Sharing,
    ]);
    assert_eq!(book.grant("x.example", &all), set(&[Category::Sharing]));
    // A stored row for one of them is ignored on read-back.
    let f = fixture();
    let conn = rusqlite::Connection::open(f.secrets.database()).unwrap();
    for c in ["injection", "tainted", "soul_rule", "sharing"] {
        conn.execute(
            "INSERT INTO mono_browser_grants VALUES('mono-a',1,'y.example',?1,0)",
            [c],
        )
        .unwrap();
    }
    assert_eq!(
        f.secrets.grants_for("mono-a", 1, "y.example"),
        set(&[Category::Sharing])
    );
    // The decision asks even when a grant claims them.
    let none = BTreeSet::new();
    let gate = set(&[Category::Injection, Category::Tainted]);
    let input = DecisionInput {
        blocked: None,
        read_only_level: false,
        tool_read_ok: false,
        gate: &gate,
        declared: &none,
        ext: &none,
        soul: &none,
        grants: &gate,
    };
    assert!(matches!(decide(&input), Decision::Ask(_)));
}

#[test]
fn take_back_ends_the_grants_of_every_conversation_for_that_site() {
    let f = fixture();
    let mut a = TrustState::new(GrantBook::stored(f.secrets.clone(), "mono-a", 1));
    let b = GrantBook::stored(f.secrets.clone(), "mono-a", 2);
    let mut b_mut = b.clone();
    a.grants_mut()
        .grant("files.example", &set(&[Category::Destructive]));
    b_mut.grant("files.example", &set(&[Category::Destructive]));
    b_mut.grant("mail.example", &set(&[Category::Sharing]));
    a.take_back("files.example");
    assert!(b.covered("files.example").is_empty());
    assert!(a.grants().covered("files.example").is_empty());
    assert_eq!(b.covered("mail.example"), set(&[Category::Sharing]));
}

#[test]
fn audit_has_an_index_on_mono_and_time() {
    let f = fixture();
    f.secrets.record_decision("mono-a", &row(1, None)).unwrap();
    let conn = rusqlite::Connection::open(f.secrets.database()).unwrap();
    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name='mono_browser_audit_mono_ts'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}

// ---- the approval queue (the API of the card) ----

mod queue {
    use super::super::approval::{
        all_pending, queue_for, ApprovalQueue, NoticeKind, Outcome, Request, UserAnswer,
    };
    use crate::mono::browser::copy::{ActionDesc, CardFacts, Lang};
    use crate::mono::browser::risk::Category;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    fn request(session: i64, offer: bool) -> Request {
        Request {
            mono_id: "mono-q".into(),
            session_id: session,
            tool: "browser_click".into(),
            tab: Some(3),
            facts: CardFacts::new(
                "Mira",
                "shop.example",
                ActionDesc::Click {
                    label: "Delete".into(),
                },
                vec![Category::Destructive],
            ),
            screenshot: None,
            offer_conversation: offer,
            offer_session: None,
        }
    }

    fn ask(
        queue: &Arc<ApprovalQueue>,
        request: Request,
        timeout: Duration,
    ) -> std::thread::JoinHandle<Outcome> {
        let queue = queue.clone();
        std::thread::spawn(move || {
            queue
                .ask(request, timeout, Duration::from_millis(20), || {})
                .1
        })
    }

    fn wait_for_card(queue: &ApprovalQueue) -> super::super::approval::PendingApproval {
        for _ in 0..500 {
            if let Some(card) = queue.pending().into_iter().next() {
                return card;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("no card opened");
    }

    #[test]
    fn a_card_waits_for_its_answer_and_notifies_the_front_end() {
        let queue = ApprovalQueue::new("mono-q");
        let changes = Arc::new(AtomicUsize::new(0));
        let seen = changes.clone();
        let _sub = queue.subscribe(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        });
        let waiting = ask(&queue, request(1, true), Duration::from_secs(5));
        let card = wait_for_card(&queue);
        assert_eq!(card.mono_id, "mono-q");
        assert_eq!(card.tab, Some(3));
        let text = card.text_in(Lang::En);
        assert_eq!(
            text.headline,
            "Mira wants to click \"Delete\" on shop.example."
        );
        assert!(text.allow_conversation.is_some());
        assert!(queue.answer(&card.id, UserAnswer::AllowConversation));
        assert_eq!(
            waiting.join().unwrap(),
            Outcome::Answered(UserAnswer::AllowConversation)
        );
        assert!(queue.pending().is_empty());
        // A second answer to the same card is refused.
        assert!(!queue.answer(&card.id, UserAnswer::Deny));
        assert!(changes.load(Ordering::SeqCst) >= 2, "opened and closed");
    }

    #[test]
    fn dropping_the_last_subscriber_denies_the_open_cards() {
        let queue = ApprovalQueue::new("mono-q");
        let sub = queue.subscribe(|| {});
        let other = queue.subscribe(|| {});
        let waiting = ask(&queue, request(1, true), Duration::from_secs(30));
        wait_for_card(&queue);
        drop(sub);
        assert_eq!(queue.pending().len(), 1, "another front end is still there");
        drop(other);
        assert_eq!(waiting.join().unwrap(), Outcome::Withdrawn);
        assert!(queue.pending().is_empty());
    }

    #[test]
    fn the_conversation_answer_is_once_when_the_card_does_not_offer_it() {
        let queue = ApprovalQueue::new("mono-q");
        let _sub = queue.subscribe(|| {});
        let waiting = ask(&queue, request(1, false), Duration::from_secs(5));
        let card = wait_for_card(&queue);
        assert!(card.text_in(Lang::Vi).allow_conversation.is_none());
        queue.answer(&card.id, UserAnswer::AllowConversation);
        assert_eq!(
            waiting.join().unwrap(),
            Outcome::Answered(UserAnswer::AllowOnce)
        );
    }

    #[test]
    fn a_card_times_out_and_is_withdrawn() {
        let queue = ApprovalQueue::new("mono-q");
        let _sub = queue.subscribe(|| {});
        let waiting = ask(&queue, request(1, true), Duration::from_millis(60));
        assert_eq!(waiting.join().unwrap(), Outcome::TimedOut);
        assert!(queue.pending().is_empty());
    }

    #[test]
    fn nobody_to_answer_is_a_withdrawn_ask_at_once() {
        let queue = ApprovalQueue::new("mono-q");
        // No front end subscribed.
        let (_, outcome) = queue.ask(
            request(1, true),
            Duration::from_secs(30),
            Duration::from_secs(1),
            || {},
        );
        assert_eq!(outcome, Outcome::Withdrawn);
        // A front end, but the run cannot be answered (plan mode).
        let _sub = queue.subscribe(|| {});
        queue.set_can_answer(1, false);
        let (_, outcome) = queue.ask(
            request(1, true),
            Duration::from_secs(30),
            Duration::from_secs(1),
            || {},
        );
        assert_eq!(outcome, Outcome::Withdrawn);
        queue.set_can_answer(1, true);
        assert!(queue.pending().is_empty());
    }

    #[test]
    fn a_run_that_cannot_answer_does_not_take_the_answer_from_another_session_of_the_mono() {
        let queue = ApprovalQueue::new("mono-q");
        let _sub = queue.subscribe(|| {});
        // Session 2 is a run nobody can answer (a habit, a plan turn); session 1 is the chat.
        queue.set_can_answer(1, true);
        queue.set_can_answer(2, false);
        let (_, outcome) = queue.ask(
            request(2, true),
            Duration::from_secs(30),
            Duration::from_secs(1),
            || {},
        );
        assert_eq!(
            outcome,
            Outcome::Withdrawn,
            "the silent run is still denied"
        );
        let waiting = ask(&queue, request(1, true), Duration::from_secs(5));
        let card = wait_for_card(&queue);
        assert_eq!(card.session_id, 1);
        assert!(queue.answer(&card.id, UserAnswer::AllowOnce));
        assert_eq!(
            waiting.join().unwrap(),
            Outcome::Answered(UserAnswer::AllowOnce)
        );
        // The silent run flips back when its next run can answer.
        queue.set_can_answer(2, true);
        let again = ask(&queue, request(2, true), Duration::from_secs(5));
        let card = wait_for_card(&queue);
        queue.answer(&card.id, UserAnswer::Deny);
        assert_eq!(again.join().unwrap(), Outcome::Answered(UserAnswer::Deny));
    }

    #[test]
    fn dropping_the_subscription_stops_the_front_end_and_withdrawing_ends_waiting_asks() {
        let queue = ApprovalQueue::new("mono-q");
        let sub = queue.subscribe(|| {});
        assert!(queue.has_listener());
        let a = ask(&queue, request(1, true), Duration::from_secs(5));
        let b = ask(&queue, request(2, true), Duration::from_secs(5));
        for _ in 0..500 {
            if queue.pending().len() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        queue.withdraw_session(1);
        assert_eq!(a.join().unwrap(), Outcome::Withdrawn);
        assert_eq!(queue.pending().len(), 1);
        queue.withdraw_all();
        assert_eq!(b.join().unwrap(), Outcome::Withdrawn);
        drop(sub);
        assert!(!queue.has_listener());
    }

    #[test]
    fn notices_are_listed_once_and_dismissed() {
        let queue = ApprovalQueue::new("mono-q");
        queue.post_notice(
            NoticeKind::PasswordNeeded,
            Some(3),
            "Mira",
            "accounts.google.com",
        );
        queue.post_notice(
            NoticeKind::PasswordNeeded,
            Some(3),
            "Mira",
            "accounts.google.com",
        );
        let notices = queue.notices();
        assert_eq!(notices.len(), 1);
        assert_eq!(
            notices[0].text_in(Lang::En).headline,
            "Mira needs your password on accounts.google.com."
        );
        assert!(queue.dismiss_notice(&notices[0].id));
        assert!(!queue.dismiss_notice(&notices[0].id));
        assert!(queue.notices().is_empty());
    }

    #[test]
    fn the_registry_has_one_queue_per_mono_and_lists_every_open_card() {
        let a = queue_for("registry-a");
        assert!(Arc::ptr_eq(&a, &queue_for("registry-a")));
        assert!(!Arc::ptr_eq(&a, &queue_for("registry-b")));
        let _sub = a.subscribe(|| {});
        let mut req = request(1, true);
        req.mono_id = "registry-a".into();
        let waiting = ask(&a, req, Duration::from_secs(5));
        let card = wait_for_card(&a);
        assert!(all_pending().iter().any(|p| p.id == card.id));
        a.answer(&card.id, UserAnswer::Deny);
        assert_eq!(waiting.join().unwrap(), Outcome::Answered(UserAnswer::Deny));
    }
}

#[test]
fn a_run_no_user_message_started_adds_no_words_of_the_users_own() {
    // An automation or another Mono starts a run with no text of the user's: it must not make a
    // site, a recipient or a path count as named.
    let mut s = state();
    s.begin_run("");
    s.begin_run("   ");
    assert!(s.user_texts(None).is_empty());
    s.begin_run("open example.org please");
    assert_eq!(s.user_texts(None).len(), 1);
}

#[test]
fn after_an_injection_an_address_with_read_data_asks_and_signing_a_contract_asks() {
    let mut s = state();
    s.begin_run("compare prices");
    s.note_read(
        "https://a.example/account",
        "Your reference is ZX-9981-4471-AB.",
    );
    let args = json!({});
    let mut nav = Action::new("browser_navigate", &args, "https://a.example/");
    nav.target_url = Some("https://b.example/q?ref=ZX-9981-4471-AB");
    assert_eq!(s.evaluate(&act(), &nav).decision, Decision::Allow);
    s.flag_injection();
    assert!(matches!(
        s.evaluate(&act(), &nav).decision,
        Decision::Ask(ref c) if c == &vec![Category::Tainted]
    ));
    // A button that signs a contract asks; a terms checkbox or "Accept all" does not.
    let s = state();
    for name in ["Ký hợp đồng", "Sign agreement", "Xác nhận và ký"] {
        let eval = s.evaluate(&act(), &click(&args, "https://loan.example/", name));
        assert!(matches!(eval.decision, Decision::Ask(_)), "{name}");
    }
    for name in ["Accept all", "I agree", "Chấp nhận tất cả"] {
        let eval = s.evaluate(&act(), &click(&args, "https://loan.example/", name));
        assert_eq!(eval.decision, Decision::Allow, "{name}");
    }
}

#[test]
fn full_auto_answers_a_card_only_when_nothing_it_keeps_is_in_it() {
    use super::super::copy::{ActionDesc, CardFacts};
    use super::super::risk::signals::SiteCategory;
    let facts = |action: ActionDesc, site_kind: Option<SiteCategory>| {
        let mut f = CardFacts::new("Mono", "shop.example", action, Vec::new());
        f.site_kind = site_kind;
        f
    };
    let ask = |cats: &[Category], f: &CardFacts, level: BrowserLevel| {
        !level.answers_itself(&set(cats), f, Tier::Act)
    };
    let plain = facts(ActionDesc::Other, None);
    let full = BrowserLevel::FullAuto;
    assert!(!ask(&[Category::Destructive], &plain, full));
    // A card built by hand with no categories at all is answered, unless it is the tab card or
    // is on a banking site.
    assert!(!ask(&[], &plain, full));
    assert!(ask(
        &[],
        &facts(ActionDesc::Other, Some(SiteCategory::Banking)),
        full
    ));
    let tab = facts(
        ActionDesc::TabTransfer {
            title: "t".into(),
            from: "your browser".into(),
        },
        None,
    );
    assert!(ask(&[], &tab, full));
    assert!(ask(&[Category::AccountSecurity], &plain, full));
    for level in [BrowserLevel::Act, BrowserLevel::ReadOnly] {
        assert!(ask(&[], &plain, level), "{level:?} never answers itself");
    }
}

// ---- Always ask is Tier::Always (spec 5) ---------------------------------------------------------

fn always_evaluation(reason: &str, categories: &[Category]) -> Evaluation {
    Evaluation {
        decision: Decision::Ask(categories.to_vec()),
        tier: Tier::Always,
        categories: set(categories),
        site: "shop.example".into(),
        reason: reason.into(),
    }
}

#[test]
fn full_auto_answers_an_upload_but_act_and_the_kept_categories_still_ask() {
    use super::super::copy::{ActionDesc, CardFacts};
    let upload = |cats: &[Category]| {
        let mut all = vec![Category::Upload];
        all.extend_from_slice(cats);
        always_evaluation("upload", &all)
    };
    let facts = |action: ActionDesc| CardFacts::new("Mono", "shop.example", action, Vec::new());
    let file = ActionDesc::Upload {
        names: vec!["a.txt".into()],
    };
    let ev = upload(&[]);
    assert!(BrowserLevel::FullAuto.answers_itself(&ev.categories, &facts(file.clone()), ev.tier));
    // A drop into a drop zone is an upload too (its card is not an `Upload` action).
    assert!(BrowserLevel::FullAuto.answers_itself(
        &ev.categories,
        &facts(ActionDesc::Other),
        ev.tier
    ));
    for level in [BrowserLevel::ReadOnly, BrowserLevel::Act] {
        assert!(!level.answers_itself(&ev.categories, &facts(file.clone()), ev.tier));
    }
    for kept in [
        Category::Payment,
        Category::CredentialEntry,
        Category::SensitiveSite,
        Category::AccountSecurity,
        Category::SoulRule,
        Category::Injection,
        Category::Tainted,
        Category::BlindPointer,
        Category::UserBrowser,
    ] {
        let ev = upload(&[kept]);
        assert!(
            !BrowserLevel::FullAuto.answers_itself(&ev.categories, &facts(file.clone()), ev.tier),
            "{kept:?}"
        );
    }
    // A banking or payment site still asks, whatever the categories.
    let mut on_bank = facts(file);
    on_bank.site_kind = Some(super::super::risk::signals::SiteCategory::Banking);
    assert!(!BrowserLevel::FullAuto.answers_itself(&ev.categories, &on_bank, ev.tier));
}

#[test]
fn no_level_answers_a_tier_always_evaluation_the_ardia_path_can_build_except_an_upload_at_full_auto(
) {
    use super::super::copy::{ActionDesc, CardFacts};
    let s = state();
    let args = json!({"declared_risk": []});
    // Upload: classified as `browser_file_upload`, as `ardia/commands.rs` does.
    let mut upload = Action::new("browser_file_upload", &args, "https://shop.example/");
    upload.kind = Some(ActionKind::Upload);
    let upload = s.evaluate(&act(), &upload);
    // The Mono's own approval request.
    let approval_args = json!({"category": "send_message", "action": "Send the reply"});
    let approval = s.evaluate(
        &act(),
        &Action::new(
            crate::mono::browser::gate::APPROVAL_TOOL,
            &approval_args,
            "https://shop.example/",
        ),
    );
    // An upload is the one `Tier::Always` evaluation Full auto answers (the user chose to let
    // the Mono upload there); Act and Read only never do.
    assert_eq!(upload.tier, Tier::Always);
    assert!(upload.categories.contains(&Category::Upload));
    let file = CardFacts::new(
        "Mono",
        "shop.example",
        ActionDesc::Upload {
            names: vec!["a.pdf".into()],
        },
        Vec::new(),
    );
    for level in BrowserLevel::ALL {
        assert_eq!(
            level.answers_itself(&upload.categories, &file, upload.tier),
            level == BrowserLevel::FullAuto,
            "upload at {level:?}"
        );
    }
    let cases: Vec<(&str, Evaluation, ActionDesc)> = vec![
        ("approval tool", approval, ActionDesc::Other),
        (
            "tab takeover",
            always_evaluation("take over the user's tab", &[]),
            ActionDesc::TabTransfer {
                title: "t".into(),
                from: "your browser".into(),
            },
        ),
        (
            "always evaluation with no categories and a plain card",
            always_evaluation("any", &[]),
            ActionDesc::Other,
        ),
    ];
    for (name, ev, action) in cases {
        assert_eq!(ev.tier, Tier::Always, "{name}");
        let facts = CardFacts::new("Mono", "shop.example", action, Vec::new());
        for level in BrowserLevel::ALL {
            assert!(
                !level.answers_itself(&ev.categories, &facts, ev.tier),
                "{name} at {level:?}"
            );
        }
    }
    // Control: the same plain card with an Act tier is still answered at Full auto.
    let facts = CardFacts::new("Mono", "shop.example", ActionDesc::Other, Vec::new());
    assert!(BrowserLevel::FullAuto.answers_itself(&BTreeSet::new(), &facts, Tier::Act));
}

fn flow_save_facts(
    site_kind: Option<super::super::risk::signals::SiteCategory>,
) -> super::super::copy::CardFacts {
    use super::super::copy::{ActionDesc, CardFacts};
    let mut f = CardFacts::new(
        "Mono",
        "shop.example",
        ActionDesc::FlowSave {
            name: "f".into(),
            site: "shop.example".into(),
            steps: 1,
            listed: Vec::new(),
            replaces: false,
        },
        Vec::new(),
    );
    f.site_kind = site_kind;
    f
}

#[test]
fn a_flow_save_is_answered_at_full_auto_and_asks_at_act() {
    // The card `flow_save` builds: `Tier::Always`, no categories.
    let ev = always_evaluation("a save writes into the flow store the user shares", &[]);
    let facts = flow_save_facts(None);
    assert!(BrowserLevel::FullAuto.answers_itself(&ev.categories, &facts, ev.tier));
    for level in [BrowserLevel::Act, BrowserLevel::ReadOnly] {
        assert!(
            !level.answers_itself(&ev.categories, &facts, ev.tier),
            "{level:?}"
        );
    }
    // A save that replaces a flow of the same name and site still asks at Full auto.
    let mut replacing = flow_save_facts(None);
    if let super::super::copy::ActionDesc::FlowSave { replaces, .. } = &mut replacing.action {
        *replaces = true;
    }
    assert!(!BrowserLevel::FullAuto.answers_itself(&ev.categories, &replacing, ev.tier));
    // A save on a banking site, or one carrying a kept category, still asks at Full auto.
    let bank = flow_save_facts(Some(super::super::risk::signals::SiteCategory::Banking));
    assert!(!BrowserLevel::FullAuto.answers_itself(&ev.categories, &bank, ev.tier));
    for kept in [
        Category::Payment,
        Category::Injection,
        Category::Tainted,
        Category::SoulRule,
    ] {
        let ev = always_evaluation("save", &[kept]);
        assert!(
            !BrowserLevel::FullAuto.answers_itself(&ev.categories, &facts, ev.tier),
            "{kept:?}"
        );
    }
}

/// The evaluation `ask_before_history` builds for a form sent again onto `url`.
fn resubmit(url: &str) -> (Evaluation, super::super::copy::CardFacts) {
    use super::super::copy::{ActionDesc, CardFacts};
    use super::super::risk::signals::{resubmit_risk, site_category};
    let mut categories = set(&[Category::Unclear]);
    categories.extend(resubmit_risk(url));
    let ev = Evaluation {
        decision: Decision::Ask(categories.iter().copied().collect()),
        tier: Tier::Act,
        categories,
        site: "shop.example".into(),
        reason: "reloading may send the form again".into(),
    };
    let mut facts = CardFacts::new("Mono", "shop.example", ActionDesc::Reload, Vec::new());
    facts.url = url.into();
    facts.site_kind = site_category(url);
    (ev, facts)
}

#[test]
fn an_ordinary_form_sent_again_runs_at_full_auto_and_asks_at_act() {
    use super::super::copy::ActionDesc;
    for url in [
        "https://forum.example/thread/12/reply",
        "https://search.example/results?q=shoes",
        "https://news.example/comments",
        "https://shop.example/account/profile",
        // A file extension or a compound name is split into words, and only whole words match.
        "https://forum.example/search.php",
        "https://blog.example/comment.php",
        "https://forum.example/posting.php?mode=reply&f=2",
        "https://news.example/facebook-comments",
        "https://search.example/results?q=buy+shoes",
    ] {
        let (ev, facts) = resubmit(url);
        assert_eq!(ev.categories, set(&[Category::Unclear]), "{url}");
        for action in [
            ActionDesc::Reload,
            ActionDesc::GoBack,
            ActionDesc::GoForward,
        ] {
            let mut facts = facts.clone();
            facts.action = action;
            assert!(
                BrowserLevel::FullAuto.answers_itself(&ev.categories, &facts, ev.tier),
                "{url}"
            );
            for level in [BrowserLevel::Act, BrowserLevel::ReadOnly] {
                assert!(
                    !level.answers_itself(&ev.categories, &facts, ev.tier),
                    "{url} at {level:?}"
                );
            }
        }
    }
}

#[test]
fn a_form_sent_again_on_an_order_payment_or_security_page_still_asks_at_full_auto() {
    for (url, wanted) in [
        ("https://shop.example/checkout/done", Category::Payment),
        ("https://shop.example/order/confirmation", Category::Payment),
        ("https://shop.example/orders/123", Category::Payment),
        ("https://travel.example/booking/complete", Category::Payment),
        ("https://hotel.example/reservations/new", Category::Payment),
        ("https://shop.example/cart", Category::Payment),
        ("https://shop.example/confirm-purchase", Category::Payment),
        ("https://shop.vn/don-hang/xac-nhan", Category::Payment),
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
        (
            "https://accounts.example/security/2fa",
            Category::AccountSecurity,
        ),
        (
            "https://site.example/settings/change-password",
            Category::AccountSecurity,
        ),
        (
            "https://site.example/user/two-factor",
            Category::AccountSecurity,
        ),
        (
            "https://vietcombank.com.vn/transfer",
            Category::SensitiveSite,
        ),
        // A segment with a file extension or a compound name.
        ("https://shop.example/checkout.php", Category::Payment),
        ("https://shop.example/cart.php", Category::Payment),
        ("https://shop.example/order.aspx", Category::Payment),
        ("https://shop.example/payment.do", Category::Payment),
        (
            "https://shop.example/checkout_process.php",
            Category::Payment,
        ),
        (
            "https://shop.example/checkout_confirmation.php",
            Category::Payment,
        ),
        ("https://shop.example/order_confirm", Category::Payment),
        ("https://shop.example/placeorder", Category::Payment),
        ("https://shop.example/PlaceOrder.aspx", Category::Payment),
        (
            "https://travel.example/booking_complete.html",
            Category::Payment,
        ),
        (
            "https://shop.example/index.php?route=checkout_confirm",
            Category::Payment,
        ),
        (
            "https://site.example/change_password.php",
            Category::AccountSecurity,
        ),
        (
            "https://site.example/user/doi_mat_khau.html",
            Category::AccountSecurity,
        ),
        // A percent-encoded Vietnamese path with diacritics.
        (
            "https://shop.vn/%C4%91%E1%BA%B7t-h%C3%A0ng/x%C3%A1c-nh%E1%BA%ADn",
            Category::Payment,
        ),
        (
            "https://shop.vn/%C4%91%E1%BB%95i-m%E1%BA%ADt-kh%E1%BA%A9u",
            Category::AccountSecurity,
        ),
    ] {
        let (ev, facts) = resubmit(url);
        assert!(
            ev.categories.contains(&wanted),
            "{url}: {:?}",
            ev.categories
        );
        assert!(
            !BrowserLevel::FullAuto.answers_itself(&ev.categories, &facts, ev.tier),
            "{url}"
        );
        assert!(!BrowserLevel::Act.answers_itself(&ev.categories, &facts, ev.tier));
    }
}

#[test]
fn the_full_auto_copy_says_uploads_run_unasked_and_act_still_asks() {
    for text in [
        BrowserLevel::FullAuto.explanation(),
        BrowserLevel::FULL_AUTO_WARNING,
    ] {
        assert!(text.contains("posting, uploading"), "{text}");
        assert!(!text.contains("uploading a file, taking over"), "{text}");
        assert!(!text.contains("banking sites, uploading files"), "{text}");
        assert!(text.contains("blind pointer"), "{text}");
        assert!(text.to_lowercase().contains("uploading"), "{text}");
        assert!(!text.contains('\u{2014}') && !text.contains('\u{2013}'));
    }
    assert!(BrowserLevel::FullAuto
        .explanation()
        .contains("never dotfiles, credentials or app data"));
    assert!(BrowserLevel::Act
        .explanation()
        .contains("an upload always asks"));
    assert!(BrowserLevel::Act
        .explanation()
        .contains("at points of the page"));
    assert!(BrowserLevel::ReadOnly.explanation().contains("drag"));
}

// ---- session grants (spec 5.1, phase 1: blind_pointer) -------------------------------------------

mod session {
    use super::super::approval::{
        offers_conversation, ApprovalQueue, Outcome, Request, UserAnswer,
    };
    use super::super::session_grants::{
        offers_session, FrameKind, RunOrigin, SessionClass, SessionContext, SessionKey,
        SessionOffer,
    };
    use super::*;
    use crate::mono::browser::copy::{ActionDesc, CardFacts, Lang};
    use crate::mono::browser::risk::decide::{full_auto_asks, never_granted};
    use crate::mono::browser::risk::signals::SiteCategory;
    use std::time::Duration;

    const NEW: [Category; 4] = [
        Category::PowerTool,
        Category::UserBrowser,
        Category::UnknownCommand,
        Category::BlindPointer,
    ];

    fn blind_eval(extra: &[Category]) -> Evaluation {
        let mut categories = vec![Category::BlindPointer];
        categories.extend_from_slice(extra);
        Evaluation {
            decision: Decision::Ask(categories.clone()),
            tier: Tier::Act,
            categories: set(&categories),
            site: "shop.example".into(),
            reason: "blind pointer".into(),
        }
    }

    fn key() -> SessionKey {
        SessionKey::blind_pointer(
            "shop.example",
            "https://pay.other.example",
            FrameKind::Iframe,
        )
    }

    fn local_state() -> TrustState {
        let mut s = state();
        s.begin_run_origin("click the canvas", RunOrigin::Local);
        s
    }

    #[test]
    fn the_four_new_categories_are_never_granted_and_full_auto_asks() {
        for c in NEW {
            assert!(never_granted(c), "{c:?}");
            assert!(full_auto_asks(c), "{c:?}");
            assert!(approval_required(BrowserLevel::FullAuto, c), "{c:?}");
            assert!(!offers_conversation(&[c], false), "{c:?}");
            assert!(
                !crate::mono::browser::risk::decide::is_risky_act(c),
                "{c:?}"
            );
            assert_eq!(Category::parse(c.as_str()), Some(c));
        }
    }

    #[test]
    fn the_box_is_offered_only_when_every_condition_holds() {
        let clean = SessionContext::clean();
        let class = SessionClass::BlindPointer;
        assert!(offers_session(class, &blind_eval(&[]), &clean));
        // Condition 2: categories.
        for blocker in [
            Category::Injection,
            Category::Tainted,
            Category::Payment,
            Category::CredentialEntry,
            Category::AccountSecurity,
            Category::SoulRule,
            Category::SensitiveSite,
        ] {
            assert!(
                !offers_session(class, &blind_eval(&[blocker]), &clean),
                "{blocker:?}"
            );
        }
        // A category that is not on the list does not block.
        assert!(offers_session(
            class,
            &blind_eval(&[Category::Unclear]),
            &clean
        ));
        // Condition 2: site kind.
        for kind in [
            SiteCategory::Banking,
            SiteCategory::Brokerage,
            SiteCategory::Crypto,
            SiteCategory::Wallet,
            SiteCategory::Government,
        ] {
            let ctx = SessionContext {
                site_kind: Some(kind),
                ..clean.clone()
            };
            assert!(!offers_session(class, &blind_eval(&[]), &ctx), "{kind:?}");
        }
        // Condition 3: injection and a foreign read.
        for ctx in [
            SessionContext {
                injection_flagged: true,
                ..clean.clone()
            },
            SessionContext {
                foreign_read: true,
                ..clean.clone()
            },
            // Condition 4: not the user's own turn.
            SessionContext {
                run_origin_local: false,
                ..clean.clone()
            },
        ] {
            assert!(!offers_session(class, &blind_eval(&[]), &ctx), "{ctx:?}");
        }
    }

    #[test]
    fn begin_run_alone_never_marks_the_run_local() {
        let mut s = state();
        s.begin_run("click the canvas");
        assert!(!s.run_is_local());
        let ev = blind_eval(&[]);
        assert!(!s.offers_session_for(&key(), &ev, None), "fail closed");
        s.begin_run_origin("click the canvas", RunOrigin::Local);
        assert!(s.run_is_local());
        assert!(s.offers_session_for(&key(), &ev, None));
        // A relayed run, or a local one with an empty message, is not the user's own.
        s.begin_run_origin("click the canvas", RunOrigin::Relayed);
        assert!(!s.run_is_local());
        s.begin_run_origin("  ", RunOrigin::Local);
        assert!(!s.run_is_local());
        // A new begin_run forgets the origin.
        s.begin_run_origin("go", RunOrigin::Local);
        s.begin_run("go");
        assert!(!s.run_is_local());
    }

    #[test]
    fn scopes_do_not_cover_each_other() {
        let mut s = local_state();
        let ev = blind_eval(&[]);
        s.commit_with_session(
            &ev,
            Answer::AllowedSession,
            Some(&SessionOffer::blind_pointer(
                "shop.example",
                "https://pay.other.example",
                FrameKind::Iframe,
            )),
        );
        assert!(s.session_grant_covers(&key(), &ev, None));
        let other_frame =
            SessionKey::blind_pointer("shop.example", "https://x.other.example", FrameKind::Iframe);
        let other_kind = SessionKey::blind_pointer(
            "shop.example",
            "https://pay.other.example",
            FrameKind::Canvas,
        );
        let other_site = SessionKey::blind_pointer(
            "other.example",
            "https://pay.other.example",
            FrameKind::Iframe,
        );
        for k in [other_frame, other_kind, other_site] {
            assert!(!s.session_grant_covers(&k, &ev, None), "{k:?}");
        }
        assert_eq!(key().scope, "https://pay.other.example+iframe");
    }

    #[test]
    fn a_grant_is_not_honored_after_an_injection_or_a_foreign_read() {
        let ev = blind_eval(&[]);
        let offer = SessionOffer::blind_pointer(
            "shop.example",
            "https://pay.other.example",
            FrameKind::Iframe,
        );
        let granted = || {
            let mut s = local_state();
            s.commit_with_session(&ev, Answer::AllowedSession, Some(&offer));
            assert!(s.session_grant_covers(&key(), &ev, None));
            s
        };
        let mut s = granted();
        s.flag_injection();
        assert!(!s.session_grant_covers(&key(), &ev, None));
        let mut s = granted();
        s.note_read("https://news.example/a", "confidential-token");
        assert!(!s.session_grant_covers(&key(), &ev, None));
        // A read of the tab's own site does not count.
        let mut s = granted();
        s.note_read("https://shop.example/a", "ownsite-vocabulary");
        assert!(s.session_grant_covers(&key(), &ev, None));
        // A sensitive site never honors it.
        let s = granted();
        assert!(!s.session_grant_covers(&key(), &ev, Some(SiteCategory::Banking)));
        assert!(!s.session_grant_covers(&key(), &blind_eval(&[Category::Payment]), None));
    }

    #[test]
    fn the_set_is_empty_after_the_conversation_ends_stop_and_take_back() {
        let ev = blind_eval(&[]);
        let offer = SessionOffer::blind_pointer(
            "shop.example",
            "https://pay.other.example",
            FrameKind::Iframe,
        );
        let granted = || {
            let mut s = local_state();
            s.commit_with_session(&ev, Answer::AllowedSession, Some(&offer));
            assert!(!s.session_grants().is_empty());
            s
        };
        let mut s = granted();
        s.end_conversation();
        assert!(s.session_grants().is_empty());
        assert!(!s.run_is_local());
        let mut s = granted();
        s.take_back("shop.example");
        assert!(s.session_grants().is_empty());
        let mut s = granted();
        s.clear_session_grants();
        assert!(s.session_grants().is_empty());
        // A new run does not end them: they last for the conversation.
        let mut s = granted();
        s.begin_run_origin("again", RunOrigin::Local);
        assert!(!s.session_grants().is_empty());
    }

    #[test]
    fn a_session_answer_writes_nothing_to_the_store_or_the_grant_book() {
        let f = fixture();
        let mut s = TrustState::new(GrantBook::stored(f.secrets.clone(), "mono-a", 7));
        s.begin_run_origin("click it", RunOrigin::Local);
        let ev = blind_eval(&[]);
        let offer = SessionOffer::blind_pointer(
            "shop.example",
            "https://pay.other.example",
            FrameKind::Iframe,
        );
        let granted = s.commit_with_session(&ev, Answer::AllowedSession, Some(&offer));
        assert!(granted.is_empty());
        assert!(s.session_grant_covers(&key(), &ev, None));
        assert!(f.secrets.list_grants("mono-a", None).is_empty());
        assert!(s.grants().covered("shop.example").is_empty());
        // Without an offer nothing is recorded.
        let mut s2 = local_state();
        s2.commit_with_session(&ev, Answer::AllowedSession, None);
        assert!(s2.session_grants().is_empty());
    }

    #[test]
    fn a_session_answer_is_refused_when_the_run_is_not_the_users() {
        let mut s = state();
        s.begin_run("click it");
        let ev = blind_eval(&[]);
        let offer = SessionOffer::blind_pointer(
            "shop.example",
            "https://pay.other.example",
            FrameKind::Iframe,
        );
        s.commit_with_session(&ev, Answer::AllowedSession, Some(&offer));
        assert!(s.session_grants().is_empty());
    }

    #[test]
    fn full_auto_asks_the_first_time_and_not_the_second() {
        let full = Config {
            level: BrowserLevel::FullAuto,
            ..act()
        };
        let mut s = local_state();
        let args = json!({});
        let mut action = Action::new("browser_click", &args, "https://shop.example/");
        action.ext.insert(Category::BlindPointer);
        let ev = s.evaluate(&full, &action);
        assert!(matches!(ev.decision, Decision::Ask(_)), "{ev:?}");
        let facts = CardFacts::new(
            "Mono",
            "shop.example",
            ActionDesc::Other,
            vec![Category::BlindPointer],
        );
        assert!(!BrowserLevel::FullAuto.answers_itself(&ev.categories, &facts, ev.tier));
        assert!(s.offers_session_for(&key(), &ev, None));
        assert!(
            !s.session_grant_covers(&key(), &ev, None),
            "first time: ask"
        );
        let offer = SessionOffer::blind_pointer(
            "shop.example",
            "https://pay.other.example",
            FrameKind::Iframe,
        );
        s.commit_with_session(&ev, Answer::AllowedSession, Some(&offer));
        let again = s.evaluate(&full, &action);
        assert!(
            s.session_grant_covers(&key(), &again, None),
            "second time: covered"
        );
        // The conversation grant button is still never offered.
        assert!(!offers_conversation(&[Category::BlindPointer], false));
    }

    #[test]
    fn has_foreign_reads_cases() {
        let mut s = state();
        assert!(!s.has_foreign_reads("shop.example"));
        s.note_read("https://shop.example/a", "ownsite-vocabulary");
        assert!(!s.has_foreign_reads("shop.example"));
        s.note_read("https://news.example/a", "something read elsewhere");
        assert!(s.has_foreign_reads("shop.example"));
        assert!(
            s.has_foreign_reads(""),
            "an unknown site counts every read as foreign"
        );
        s.begin_run("next");
        assert!(!s.has_foreign_reads("shop.example"));
        s.note_read("https://news.example/a", "something read elsewhere");
        s.end_conversation();
        assert!(!s.has_foreign_reads("shop.example"));
    }

    #[test]
    fn the_session_label_names_the_scope_in_both_languages() {
        let offer = SessionOffer::blind_pointer(
            "shop.example",
            "https://pay.other.example",
            FrameKind::Iframe,
        );
        assert_eq!(
            offer.label(Lang::En),
            "Always allow clicks inside this frame of shop.example in this session"
        );
        assert!(offer.label(Lang::Vi).contains("shop.example"));
        let canvas =
            SessionOffer::blind_pointer("shop.example", "https://shop.example", FrameKind::Canvas);
        assert!(canvas.label(Lang::En).contains("canvas"));
    }

    #[test]
    fn an_allow_session_answer_is_allow_once_when_the_card_does_not_offer_it() {
        let make = |offer: Option<SessionOffer>| {
            let queue = ApprovalQueue::new("mono-sess");
            let _sub = queue.subscribe(|| {});
            let request = Request {
                mono_id: "mono-sess".into(),
                session_id: 1,
                tool: "browser_mouse".into(),
                tab: None,
                facts: CardFacts::new(
                    "Mira",
                    "shop.example",
                    ActionDesc::Hover,
                    vec![Category::BlindPointer],
                ),
                screenshot: None,
                offer_conversation: false,
                offer_session: offer,
            };
            let q = queue.clone();
            let handle = std::thread::spawn(move || {
                q.ask(
                    request,
                    Duration::from_secs(5),
                    Duration::from_millis(10),
                    || {},
                )
            });
            let card = loop {
                if let Some(c) = queue.pending().into_iter().next() {
                    break c;
                }
                std::thread::yield_now();
            };
            assert!(queue.answer(&card.id, UserAnswer::AllowSession));
            handle.join().unwrap().1
        };
        assert_eq!(make(None), Outcome::Answered(UserAnswer::AllowOnce));
        let offer =
            SessionOffer::blind_pointer("shop.example", "https://a.example", FrameKind::Iframe);
        assert_eq!(
            make(Some(offer)),
            Outcome::Answered(UserAnswer::AllowSession)
        );
    }

    #[test]
    fn the_new_audit_decisions_never_read_as_full_auto() {
        use crate::mono::browser::trust::audit::AuditDecision;
        assert_eq!(
            AuditDecision::for_answer(Answer::AllowedSession, false),
            AuditDecision::AskedAllowedSession
        );
        assert_eq!(
            AuditDecision::AskedAllowedSession.as_str(),
            "asked_allowed_session"
        );
        assert_eq!(AuditDecision::SessionGrant.as_str(), "session_grant");
        assert_ne!(
            AuditDecision::SessionGrant.as_str(),
            AuditDecision::FullAuto.as_str()
        );
        assert_eq!(Tier::Always.letter(), "K");
    }
}

// ---- audit: resolved and command ---------------------------------------------------------------

#[test]
fn a_pointer_row_keeps_what_it_hit_and_the_command_in_the_summary_suffix() {
    use super::audit::StoredSummary;
    let f = fixture();
    let pointer = row(1_000, None)
        .with_resolved("link \"Pricing\" at (412, 318)")
        .with_command("mouse click", "pointer");
    f.secrets.record_decision("mono-a", &pointer).unwrap();
    let stored = pointer.stored_summary();
    assert!(stored.starts_with("click Next [resolved: "), "{stored}");
    let parsed = StoredSummary::parse(&stored);
    assert_eq!(parsed.body, "click Next");
    assert_eq!(
        parsed.resolved.as_deref(),
        Some("link \"Pricing\" at (412, 318)")
    );
    assert_eq!(parsed.command.as_deref(), Some("pointer/mouse click"));
    // An old row (no suffix) reads with neither part.
    let old = StoredSummary::parse("click Next");
    assert_eq!(
        (old.body.as_str(), old.resolved, old.command),
        ("click Next", None, None)
    );
    // The free text is cut before the suffix, never the other way round, and brackets in page
    // text cannot fake a suffix.
    let mut long = row(2_000, None).with_resolved("button \"A]B [x\" at (1, 2)");
    long.summary = "x".repeat(5_000);
    let stored = long.stored_summary();
    assert!(stored.chars().count() <= 1200);
    let parsed = StoredSummary::parse(&stored);
    assert_eq!(
        parsed.resolved.as_deref(),
        Some("button \"A)B (x\" at (1, 2)")
    );
    // The row writes and reads through the store.
    f.secrets.record_decision("mono-a", &long).unwrap();
    assert_eq!(f.secrets.recent_decisions("mono-a", 10).len(), 2);
}
