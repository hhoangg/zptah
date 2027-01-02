//! A Mono that may use several Ardia profiles, through the fake `ardia`. The fixtures' profiles
//! are "Secondary" ([`PROFILE`], the default here) and "Main" (id `default`).
use super::act_tests::*;
use super::fake_page::{El, Page};
use super::tests::*;
use super::upstream::Config;
use crate::mono::browser::risk::Category;
use crate::mono::browser::trust::approval::UserAnswer;
use crate::mono::browser::{BrowserLevel, ProfileRef};
use serde_json::{json, Value};
use std::time::Duration;

pub(super) const MAIN: &str = "default";
const SHOP: &str = "https://shop.example/account";
pub(super) const NEWS: &str = "https://news.example/";

pub(super) fn allow(a: &Act, default: &str, ids: &[&str]) {
    let name = |id: &str| if id == MAIN { "Main" } else { "Secondary" };
    a.up.configure(Config {
        profile: default.into(),
        profiles: ids
            .iter()
            .map(|id| ProfileRef {
                id: (*id).into(),
                name: name(id).into(),
            })
            .collect(),
        origins: a.origins.clone(),
        output_dir: Some(a.path("out")),
        database: Some(a.db.clone()),
        act: Some(a.cfg.clone()),
        project_dirs: Vec::new(),
        home: Some(a.path("home")),
        staging_dir: Some(a.path("staging")),
    });
}

fn both() -> Act {
    let a = act();
    allow(&a, PROFILE, &[PROFILE, MAIN]);
    a
}

fn shop_page() -> Page {
    Page {
        title: "Shop".into(),
        elements: vec![
            El::new("e1", "button", "Pay now").attr("type", "button"),
            El::new("e2", "button", "Delete account").attr("type", "button"),
        ],
        ..Page::default()
    }
}

fn open(a: &Act, url: &str, profile: Option<&str>) -> (bool, String) {
    a.set_page(shop_page());
    a.up.note_user_domain(0, url);
    let mut args = json!({"url": url});
    if let Some(profile) = profile {
        args["profile"] = Value::String(profile.into());
    }
    a.call("browser_open", args)
}

pub(super) fn opened(a: &Act, url: &str, profile: Option<&str>) -> String {
    let (error, text) = open(a, url, profile);
    assert!(!error, "{text}");
    text
}

fn last_entry(a: &Act) -> String {
    rusqlite::Connection::open(&a.db)
        .unwrap()
        .query_row(
            "SELECT summary FROM mono_browser_audit WHERE mono_id=?1 ORDER BY id DESC LIMIT 1",
            [&a.mono],
            |row| row.get(0),
        )
        .unwrap()
}

fn open_tabs(a: &Act) -> Vec<String> {
    a.r.runner.lock().tabs.clone()
}

#[test]
fn a_tab_opens_in_the_default_profile_when_none_is_named() {
    let a = both();
    let text = opened(&a, SHOP, None);
    assert_eq!(a.r.runner.count(&format!("--profile {PROFILE}")), 1);
    assert!(text.contains("Ardia profile: Secondary"), "{text}");
}

#[test]
fn a_named_profile_opens_by_name_or_id_and_the_tab_list_shows_it() {
    let a = both();
    let text = opened(&a, SHOP, Some("main"));
    assert!(text.contains("Ardia profile: Main"), "{text}");
    opened(&a, NEWS, Some(PROFILE));
    assert_eq!(a.r.runner.count(&format!("--profile {MAIN}")), 1);
    assert_eq!(a.r.runner.count(&format!("--profile {PROFILE}")), 1);
    let (error, listed) = a.call("browser_tabs", json!({"action": "list"}));
    assert!(!error, "{listed}");
    assert!(listed.contains("tab-fake-1 {profile: Main}"), "{listed}");
    assert!(
        listed.contains("tab-fake-2 (current) {profile: Secondary}"),
        "{listed}"
    );
}

#[test]
fn a_profile_the_mono_may_not_use_is_refused_and_nothing_opens() {
    let a = act();
    allow(&a, PROFILE, &[PROFILE]);
    for wanted in ["Main", MAIN, "Nobody"] {
        let (error, text) = open(&a, SHOP, Some(wanted));
        assert!(
            error && text.contains("is not a profile you may use"),
            "{text}"
        );
        assert!(text.contains("\"Secondary\""), "{text}");
    }
    assert_eq!(a.r.runner.count("tabs open"), 0);
}

#[test]
fn later_actions_stay_in_the_tabs_profile() {
    let a = both();
    opened(&a, NEWS, None);
    opened(&a, SHOP, Some("Main"));
    a.snapshot();
    assert!(
        last_entry(&a).ends_with("(profile Main)"),
        "{}",
        last_entry(&a)
    );
    let (error, text) = a.call(
        "browser_tabs",
        json!({"action": "select", "tab": "tab-fake-1"}),
    );
    assert!(!error, "{text}");
    a.snapshot();
    assert!(
        last_entry(&a).ends_with("(profile Secondary)"),
        "{}",
        last_entry(&a)
    );
    // The tab closed: the other profile's tab is not taken in its place.
    let (error, text) = a.call(
        "browser_tabs",
        json!({"action": "close", "tab": "tab-fake-1"}),
    );
    assert!(!error, "{text}");
    let (error, text) = a.call("browser_snapshot", json!({}));
    assert!(error && text.contains("No tab is open"), "{text}");
}

#[test]
fn a_popup_of_a_tab_in_a_second_profile_belongs_to_that_profile() {
    let a = both();
    let mut page = shop_page();
    page.elements.push(
        El::new("e3", "button", "Continue with Google")
            .attr("type", "button")
            .attr("opens_popup", "https://accounts.example/choose"),
    );
    a.set_page(page);
    a.up.note_user_domain(0, SHOP);
    let (error, text) = a.call("browser_open", json!({"url": SHOP, "profile": "Main"}));
    assert!(!error, "{text}");
    a.snapshot();
    let (error, text) = a.call("browser_click", json!({"ref": "e3"}));
    assert!(!error, "{text}");
    assert!(text.contains("opened a popup"), "{text}");
    let session = a.r.controller.sessions().remove(0);
    let popups = a.r.controller.session_popups(&session, None);
    assert_eq!(popups.len(), 1);
    assert_eq!(popups[0].profile, MAIN);
    let listed = a.call("browser_tabs", json!({"action": "list"})).1;
    assert!(listed.contains("popup opened by tab-fake-1"), "{listed}");
}

#[test]
fn a_payment_asks_in_either_profile_and_the_card_names_it() {
    let a = both();
    a.up.set_trusted_origins(&["https://shop.example".to_owned()]);
    a.answer(Some(UserAnswer::Deny));
    for (profile, name) in [(None, "Secondary"), (Some("Main"), "Main")] {
        opened(&a, SHOP, profile);
        a.snapshot();
        let before = a.cards().len();
        let (error, text) = a.call("browser_click", json!({"ref": "e1"}));
        assert!(error && text.contains("Denied by the user"), "{text}");
        let cards = a.cards();
        assert_eq!(cards.len(), before + 1, "{name}");
        let card = cards.last().unwrap();
        assert!(card.facts.categories.contains(&Category::Payment));
        assert!(!card.offer_conversation);
        assert_eq!(card.facts.profile.as_deref(), Some(name));
        // The trusted site answers what is not a payment, in this profile as in the other.
        let (error, text) = a.call("browser_click", json!({"ref": "e2"}));
        assert!(!error, "{text}");
        assert_eq!(a.cards().len(), before + 1, "{name}");
    }
}

#[test]
fn taking_a_profile_away_closes_only_its_tabs() {
    let a = both();
    opened(&a, NEWS, None);
    opened(&a, SHOP, Some("Main"));
    allow(&a, PROFILE, &[PROFILE]);
    for _ in 0..500 {
        if open_tabs(&a).len() == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(open_tabs(&a), ["tab-fake-1"]);
    let (error, text) = a.call(
        "browser_tabs",
        json!({"action": "select", "tab": "tab-fake-2"}),
    );
    assert!(error, "{text}");
    let (error, text) = a.call(
        "browser_tabs",
        json!({"action": "select", "tab": "tab-fake-1"}),
    );
    assert!(!error, "{text}");
}

#[test]
fn a_profile_deleted_in_ardia_is_an_error_not_another_profile() {
    let a = both();
    a.r.runner.lock().profile_ids = Some(vec![PROFILE.into()]);
    let (error, text) = open(&a, SHOP, Some("Main"));
    assert!(error && text.contains("does not use another one"), "{text}");
    assert_eq!(a.r.runner.count("tabs open"), 0);
}

#[test]
fn read_only_monos_may_still_name_a_profile_they_are_allowed() {
    let a = act_with(BrowserLevel::ReadOnly, no_limits());
    allow(&a, PROFILE, &[PROFILE, MAIN]);
    opened(&a, SHOP, Some("Main"));
    assert_eq!(a.r.runner.count(&format!("--profile {MAIN}")), 1);
}

#[test]
fn losing_the_profile_in_use_does_not_move_the_next_step_to_another_account() {
    let a = both();
    opened(&a, NEWS, None);
    opened(&a, SHOP, Some("Main"));
    a.snapshot();
    allow(&a, PROFILE, &[PROFILE]);
    for (tool, args) in [
        ("browser_snapshot", json!({})),
        ("browser_navigate", json!({"url": SHOP})),
    ] {
        let (error, text) = a.call(tool, args);
        assert!(error && text.contains("not"), "{tool}: {text}");
    }
    // Choosing a tab, or opening one, says which account is meant.
    let (error, text) = a.call(
        "browser_tabs",
        json!({"action": "select", "tab": "tab-fake-1"}),
    );
    assert!(!error, "{text}");
    a.snapshot();
}

#[test]
fn an_approval_given_after_the_profile_was_taken_away_does_nothing() {
    let a = both();
    opened(&a, SHOP, Some("Main"));
    a.snapshot();
    let up = a.up.clone();
    let (origins, out, db, cfg) = (
        a.origins.clone(),
        a.path("out"),
        a.db.clone(),
        a.cfg.clone(),
    );
    *a.on_card.lock().unwrap() = Some(Box::new(move || {
        up.configure(Config {
            profile: PROFILE.into(),
            origins,
            output_dir: Some(out),
            database: Some(db),
            act: Some(cfg),
            ..Default::default()
        });
    }));
    let (error, text) = a.call("browser_click", json!({"ref": "e1"}));
    assert!(error, "{text}");
    assert!(a.sent().is_empty(), "{:?}", a.sent());
}

#[test]
fn a_session_that_moves_to_another_profiles_tab_returns_nothing_and_says_so_in_the_log() {
    let a = both();
    opened(&a, NEWS, None);
    opened(&a, SHOP, Some("Main"));
    // The session is on the Main tab; the load leaves it on the Secondary one.
    a.r.runner.lock().strays_to = Some("tab-fake-1".into());
    let (error, text) = a.call(
        "browser_navigate",
        json!({"url": "https://private.example/"}),
    );
    assert!(
        error && text.contains("not on this conversation's tab"),
        "{text}"
    );
    assert!(!text.contains("private.example"), "{text}");
    let tool: String = rusqlite::Connection::open(&a.db)
        .unwrap()
        .query_row(
            "SELECT tool FROM mono_browser_audit ORDER BY id DESC LIMIT 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tool, "wrong_tab");
}
