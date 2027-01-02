//! The tab book: a site is opened once per conversation, limits close the oldest idle tab, a
//! refused close is not a closed tab, a restart takes tabs back or closes them, and a tab the
//! user opened is never touched unless they ask for it in the chat.
use super::controller::*;
use super::tests::*;
use super::upstream::ArdiaUpstream;
use crate::mono::browser::gate::{RunContext, Upstream};
use crate::mono::browser::MonoBrowserStore;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// A tab of the user's own.
const USERS: &str = "tab-users-own";

fn within(up: &ArdiaUpstream, conversation: i64, tool: &str, args: Value) -> (bool, String) {
    RunContext::within(conversation, || call(up, tool, args))
}
fn open(up: &ArdiaUpstream, conversation: i64, url: &str) -> String {
    let (error, text) = within(up, conversation, "browser_open", json!({"url": url}));
    assert!(!error, "{text}");
    text
}
fn open_new(up: &ArdiaUpstream, conversation: i64, url: &str) -> String {
    let args = json!({"url": url, "new_tab": true});
    let (error, text) = within(up, conversation, "browser_open", args);
    assert!(!error, "{text}");
    text
}
fn tabs(r: &Rig) -> Vec<String> {
    r.runner.lock().tabs.clone()
}
fn opens(r: &Rig) -> usize {
    r.runner.count("tabs open")
}
fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}
/// The user typed `words` in `conversation`, which starts a turn.
fn user_says(up: &ArdiaUpstream, conversation: i64, words: &str) {
    up.run_started_by(conversation, words, true);
    up.owner_words(conversation, Some(words));
}
fn add_users_tab(r: &Rig) {
    let mut st = r.runner.lock();
    st.tabs.push(USERS.into());
    st.tab_urls
        .insert(USERS.into(), "https://bank.example/account".into());
    st.tab_titles.insert(USERS.into(), "My account".into());
}
/// Ardia as it is after it was started again: the same tabs, in the same group.
fn restored(from: &Rig) -> Rig {
    let next = rig(true);
    {
        let old = from.runner.lock();
        let mut st = next.runner.lock();
        st.tabs = old.tabs.clone();
        st.next_tab = old.next_tab;
        st.tab_groups = old.tab_groups.clone();
        st.tab_profile = old.tab_profile.clone();
        st.url = old.url.clone();
    }
    next.clock
        .store(from.clock.load(Ordering::SeqCst), Ordering::SeqCst);
    next
}
/// The app's database with these saved conversations.
fn sessions_database(dir: &Path, ids: &[i64]) -> PathBuf {
    let path = dir.join("native.db");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute_batch("CREATE TABLE native_sessions(id INTEGER PRIMARY KEY);")
        .unwrap();
    for id in ids {
        conn.execute("INSERT INTO native_sessions(id) VALUES (?1)", [id])
            .unwrap();
    }
    path
}

// ---- reuse ----

#[test]
fn a_site_is_opened_once_per_conversation() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    assert!(open(&up, 1, "https://example.com/a").contains("Opened a new tab tab-fake-1"));
    let text = open(&up, 1, "https://docs.example.com/b");
    assert!(text.contains("Reused tab tab-fake-1"), "{text}");
    assert!(text.contains("https://docs.example.com/b"), "{text}");
    assert_eq!(opens(&r), 1);
    assert_eq!(r.runner.count("Page.navigate"), 1, "it was navigated");
    // Another site is another tab.
    open(&up, 1, "https://other.example/");
    assert_eq!(opens(&r), 2);
}

#[test]
fn the_same_address_is_only_selected_so_typed_text_stays() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/form");
    let text = open(&up, 1, "https://example.com/form");
    assert!(text.contains("already showed this address"), "{text}");
    assert_eq!(opens(&r), 1);
    assert_eq!(r.runner.count("Page.navigate"), 0, "nothing was loaded");
}

#[test]
fn new_tab_forces_a_second_tab_and_so_does_browser_tabs_new() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/a");
    open_new(&up, 1, "https://example.com/b");
    let args = json!({"action": "new", "url": "https://example.com/c"});
    let (error, text) = within(&up, 1, "browser_tabs", args);
    assert!(!error, "{text}");
    assert_eq!(opens(&r), 3);
}

#[test]
fn two_conversations_and_two_monos_never_share_a_tab() {
    let r = rig(true);
    let one = upstream_of(&r, "mono-1", no_limits(), None);
    let two = upstream_of(&r, "mono-2", no_limits(), None);
    open(&one, 1, "https://example.com/");
    open(&one, 2, "https://example.com/");
    open(&two, 3, "https://example.com/");
    assert_eq!(opens(&r), 3);
}

#[test]
fn a_tab_of_the_user_on_the_same_address_is_never_used() {
    let r = rig(true);
    add_users_tab(&r);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://bank.example/account");
    assert_eq!(opens(&r), 1);
    assert_eq!(r.runner.count(&format!("tab {USERS}")), 0);
}

// ---- after a habit run ----

#[test]
fn the_next_habit_run_of_the_same_mono_takes_the_free_tab() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    let other = upstream_of(&r, "mono-2", no_limits(), None);
    open(&up, 1, "https://example.com/a");
    up.run_ended(1);
    up.free_conversation(1);
    assert_eq!(tabs(&r), ["tab-fake-1"], "it stays open for the next run");
    assert!(r.controller.session_tabs("zptah-mono-1-1").is_empty());
    open(&other, 9, "https://example.com/a");
    assert_eq!(opens(&r), 2, "a free tab is not another Mono's");
    let text = open(&up, 2, "https://example.com/b");
    assert!(text.contains("Reused tab tab-fake-1"), "{text}");
    assert_eq!(opens(&r), 2);
    assert_eq!(r.controller.session_tabs("zptah-mono-1-2"), ["tab-fake-1"]);
}

#[test]
fn a_free_tab_nobody_takes_is_closed_after_ten_minutes() {
    let r = rig(true);
    add_users_tab(&r);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/a");
    up.run_ended(1);
    up.free_conversation(1);
    r.minutes(FREE_MINUTES - 1);
    r.controller.book_tick();
    assert_eq!(tabs(&r), names(&[USERS, "tab-fake-1"]));
    r.minutes(1);
    r.controller.book_tick();
    assert_eq!(tabs(&r), [USERS]);
}

#[test]
fn a_tab_that_took_a_form_or_a_secret_is_closed_not_handed_on() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/a");
    r.controller.seal_tab("tab-fake-1");
    up.run_ended(1);
    up.free_conversation(1);
    assert!(tabs(&r).is_empty());
}

// ---- limits ----

#[test]
fn a_fifth_tab_closes_the_oldest_idle_one_of_the_conversation() {
    let r = rig(true);
    add_users_tab(&r);
    let up = upstream(&r, no_limits(), None);
    for n in 1..=4 {
        open(&up, 1, &format!("https://site{n}.example/"));
        r.minutes(1);
    }
    open(&up, 1, "https://site5.example/");
    assert_eq!(
        tabs(&r),
        names(&[
            USERS,
            "tab-fake-2",
            "tab-fake-3",
            "tab-fake-4",
            "tab-fake-5"
        ])
    );
}

#[test]
fn a_thirteenth_tab_closes_an_idle_one_and_never_one_a_turn_works_in() {
    let r = rig(true);
    add_users_tab(&r);
    let up = upstream(&r, no_limits(), None);
    for n in 0..12 {
        open(&up, n / 4 + 1, &format!("https://site{n}.example/"));
        r.clock.fetch_add(1, Ordering::SeqCst);
    }
    // Conversations 2 and 3 ended their turn; 1 still works, although its tabs are older.
    up.run_ended(2);
    up.run_ended(3);
    open(&up, 4, "https://more.example/");
    let open_now = tabs(&r);
    assert_eq!(open_now.len(), 1 + MAX_ALL_TABS);
    assert!(open_now.contains(&USERS.to_owned()));
    assert!(!open_now.contains(&"tab-fake-5".to_owned()), "{open_now:?}");
    for n in 1..=4 {
        assert!(open_now.contains(&format!("tab-fake-{n}")), "{open_now:?}");
    }
}

#[test]
fn when_no_tab_may_be_closed_the_page_is_opened_anyway() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    for n in 0..12 {
        open(&up, n / 4 + 1, &format!("https://site{n}.example/"));
    }
    open(&up, 4, "https://more.example/");
    assert_eq!(tabs(&r).len(), 13);
    assert_eq!(r.runner.count("tabs close"), 0);
}

#[test]
fn the_tab_the_user_looks_at_is_neither_closed_nor_moved() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    for n in 1..=4 {
        open(&up, 1, &format!("https://site{n}.example/"));
        r.minutes(1);
    }
    *r.platform.active.lock().unwrap() = true;
    r.runner.lock().user_tab = Some(("tab-fake-1".into(), String::new(), String::new()));
    open(&up, 1, "https://site5.example/");
    let open_now = tabs(&r);
    assert!(open_now.contains(&"tab-fake-1".to_owned()), "{open_now:?}");
    assert!(!open_now.contains(&"tab-fake-2".to_owned()), "{open_now:?}");
}

// ---- a close that is not one ----

#[test]
fn a_refused_close_stays_in_the_book_and_is_tried_again() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/");
    r.runner.lock().close_refused.insert("tab-fake-1".into());
    let args = json!({"action": "close", "tab": "tab-fake-1"});
    let (error, text) = within(&up, 1, "browser_tabs", args);
    assert!(error && !text.contains("Closed tab"), "{text}");
    assert!(r.controller.is_booked("tab-fake-1"));
    // No call uses it any more.
    assert!(r.controller.session_tabs("zptah-mono-1-1").is_empty());
    let tries = || r.runner.count("tabs close");
    assert_eq!(tries(), 1);
    for (wait, expected) in [(0, 1), (1, 2), (4, 2), (1, 3), (15, 4), (600, 4)] {
        r.minutes(wait);
        r.controller.book_tick();
        assert_eq!(tries(), expected, "after {wait} more minutes");
    }
    assert!(r.controller.is_booked("tab-fake-1"), "kept and listed");
}

#[test]
fn a_mono_can_not_close_a_tab_the_user_took_over_in_either_way() {
    for pinned in [true, false] {
        for args in [
            json!({"action": "close", "tab": "tab-fake-1"}),
            json!({"action": "close", "tabs": ["tab-fake-1"]}),
        ] {
            let r = rig(true);
            let up = upstream(&r, no_limits(), None);
            open(&up, 1, "https://example.com/");
            {
                let mut st = r.runner.lock();
                if pinned {
                    st.pinned.insert("tab-fake-1".into());
                } else {
                    st.tab_groups.clear();
                }
            }
            let (error, text) = within(&up, 1, "browser_tabs", args.clone());
            assert!(error && !text.contains("Closed"), "{args}: {text}");
            assert_eq!(tabs(&r), ["tab-fake-1"], "{args}");
            assert_eq!(r.runner.count("tabs close"), 0, "{args}");
            assert!(!r.controller.is_booked("tab-fake-1"), "theirs: {args}");
            // Not at the end of the conversation either.
            up.end_conversation(1);
            assert_eq!(tabs(&r), ["tab-fake-1"], "{args}");
        }
    }
}

#[test]
fn a_tab_stopped_on_a_blocked_page_stays_open_when_it_is_the_users() {
    use crate::mono::browser::gate::Origins;
    for case in ["pinned", "moved", "unknown"] {
        let r = rig(true);
        let origins = Origins::new(&[], &["https://blocked.example".to_owned()]);
        let up = upstream(&r, origins, None);
        open(&up, 1, "https://example.com/");
        {
            let mut st = r.runner.lock();
            match case {
                "pinned" => drop(st.pinned.insert("tab-fake-1".into())),
                "moved" => st.tab_groups.clear(),
                _ => st.list_refused = true,
            }
            // Not a navigation: that looks whose the tab is before it loads anything.
            st.url = "https://blocked.example/".into();
        }
        let (error, text) = within(&up, 1, "browser_snapshot", json!({}));
        assert!(error && text.contains("withheld"), "{case}: {text}");
        assert!(!text.contains("the tab was closed"), "{case}: {text}");
        assert_eq!(tabs(&r), ["tab-fake-1"], "{case}");
        assert!(r.controller.session_tabs("zptah-mono-1-1").is_empty());
        if case == "unknown" {
            assert!(r.controller.is_booked("tab-fake-1"));
            r.runner.lock().list_refused = false;
            r.minutes(1);
            r.controller.book_tick();
            assert!(tabs(&r).is_empty(), "closed once it is known to be zptah's");
        } else {
            assert!(text.contains("stays open for the user"), "{case}: {text}");
            assert!(!r.controller.is_booked("tab-fake-1"), "{case}");
        }
    }
}

#[test]
fn a_new_tab_that_did_not_work_stays_when_the_user_pinned_it() {
    let r = rig(true);
    {
        let mut st = r.runner.lock();
        st.detached = 99;
        st.pinned.insert("tab-fake-1".into());
    }
    let up = upstream(&r, no_limits(), None);
    let args = json!({"url": "https://example.com/"});
    let (error, text) = within(&up, 1, "browser_open", args);
    assert!(error && text.contains("theirs now"), "{text}");
    assert!(!text.contains("tries to close it again"), "{text}");
    assert_eq!(tabs(&r), ["tab-fake-1"]);
    assert!(!r.controller.is_booked("tab-fake-1"));
}

#[test]
fn a_tab_is_not_closed_when_ardia_can_not_say_whose_it_is() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/");
    r.runner.lock().list_refused = true;
    let args = json!({"action": "close", "tab": "tab-fake-1"});
    let (error, text) = within(&up, 1, "browser_tabs", args.clone());
    assert!(error, "{text}");
    assert_eq!(r.runner.count("tabs close"), 0);
    r.runner.lock().list_refused = false;
    let (error, text) = within(&up, 1, "browser_tabs", args);
    assert!(!error && text.contains("Closed tab"), "{text}");
    assert!(tabs(&r).is_empty());
}

#[test]
fn a_page_that_asks_before_it_closes_is_not_a_closed_tab() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/");
    r.runner.lock().close_asks.insert("tab-fake-1".into());
    up.end_conversation(1);
    assert!(r.controller.is_booked("tab-fake-1"));
    // The user answered the page: the next try closes it.
    r.runner.lock().close_asks.clear();
    r.minutes(1);
    r.controller.book_tick();
    assert!(tabs(&r).is_empty());
    assert!(!r.controller.is_booked("tab-fake-1"));
}

#[test]
fn a_tab_ardia_no_longer_has_counts_as_closed() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/");
    r.runner.lock().tabs.clear();
    up.end_conversation(1);
    assert!(!r.controller.is_booked("tab-fake-1"));
}

// ---- a restart ----

struct Saved {
    dir: tempfile::TempDir,
    file: PathBuf,
}
fn saved() -> Saved {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("_ardia").join("tabs.json");
    Saved { dir, file }
}

#[test]
fn a_restart_takes_back_the_tabs_of_a_conversation_that_still_exists() {
    let s = saved();
    let r = rig(true);
    r.controller.set_state_file(s.file.clone());
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/");
    open(&up, 2, "https://example.com/");

    let next = restored(&r);
    next.controller
        .set_database(sessions_database(s.dir.path(), &[1]));
    next.controller.set_state_file(s.file.clone());
    // No browser call: the 15 s thread finds Ardia answering.
    next.controller.book_tick();
    assert_eq!(tabs(&next), ["tab-fake-1"], "the deleted one's is closed");
    assert_eq!(next.platform.launches.load(Ordering::SeqCst), 0);
    let up = upstream(&next, no_limits(), None);
    let text = RunContext::within(1, || {
        let session = format!("zptah-{}-mono-1-1", next.controller.instance());
        assert_eq!(next.controller.session_tabs(&session), ["tab-fake-1"]);
        call(
            &up,
            "browser_open",
            json!({"url": "https://example.com/two"}),
        )
    })
    .1;
    assert!(text.contains("Reused tab tab-fake-1"), "{text}");
}

#[test]
fn a_restart_closes_unused_and_sealed_tabs_and_forgets_dead_ones() {
    let s = saved();
    let r = rig(true);
    r.controller.set_state_file(s.file.clone());
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://old.example/");
    r.minutes(STALE_SESSION_MINUTES);
    open(&up, 1, "https://form.example/");
    r.controller.seal_tab("tab-fake-2");
    open(&up, 1, "https://gone.example/");
    open(&up, 1, "https://kept.example/");

    let next = restored(&r);
    next.runner.lock().tabs.retain(|t| t != "tab-fake-3");
    next.controller
        .set_database(sessions_database(s.dir.path(), &[1]));
    next.controller.set_state_file(s.file.clone());
    next.controller.book_tick();
    assert_eq!(tabs(&next), ["tab-fake-4"]);
    // Ardia may still be restoring its windows: a missing tab is forgotten at the second look.
    assert!(next.controller.is_booked("tab-fake-3"));
    next.minutes(1);
    next.controller.book_tick();
    assert!(!next.controller.is_booked("tab-fake-3"));
}

#[test]
fn a_tab_the_user_pinned_or_moved_out_of_the_group_is_theirs() {
    for pinned in [true, false] {
        let s = saved();
        let r = rig(true);
        r.controller.set_state_file(s.file.clone());
        let up = upstream(&r, no_limits(), None);
        open(&up, 1, "https://example.com/");
        let next = restored(&r);
        {
            let mut st = next.runner.lock();
            if pinned {
                st.pinned.insert("tab-fake-1".into());
            } else {
                st.tab_groups.clear();
            }
        }
        next.controller.set_state_file(s.file.clone());
        next.controller.book_tick();
        assert_eq!(tabs(&next), ["tab-fake-1"]);
        assert!(!next.controller.is_booked("tab-fake-1"));

        // The same while the app runs: an unused session closes nothing of theirs.
        {
            let mut st = r.runner.lock();
            if pinned {
                st.pinned.insert("tab-fake-1".into());
            } else {
                st.tab_groups.clear();
            }
        }
        up.run_ended(1);
        r.minutes(STALE_SESSION_MINUTES);
        r.controller.sweep_stale_sessions();
        assert_eq!(tabs(&r), ["tab-fake-1"]);
    }
}

#[test]
fn a_tab_file_of_an_older_app_has_its_tabs_closed() {
    let s = saved();
    std::fs::create_dir_all(s.file.parent().unwrap()).unwrap();
    std::fs::write(&s.file, r#"{"tabs":["tab-old"]}"#).unwrap();
    let r = rig(true);
    add_users_tab(&r);
    r.runner.lock().tabs.push("tab-old".into());
    r.controller.set_state_file(s.file.clone());
    r.controller.book_tick();
    assert_eq!(tabs(&r), [USERS]);
}

#[test]
fn an_older_app_still_finds_every_id_in_the_file() {
    let s = saved();
    let r = rig(true);
    r.controller.set_state_file(s.file.clone());
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://example.com/");
    let file: Value = serde_json::from_str(&std::fs::read_to_string(&s.file).unwrap()).unwrap();
    assert_eq!(file["tabs"], json!(["tab-fake-1"]));
    assert_eq!(file["book"][0]["site"], "example.com");
    assert_eq!(file["book"][0]["conversation"], 1);
}

#[test]
fn a_closed_ardia_is_asked_once_a_minute_and_never_started() {
    let s = saved();
    std::fs::create_dir_all(s.file.parent().unwrap()).unwrap();
    std::fs::write(&s.file, r#"{"tabs":["tab-old"]}"#).unwrap();
    let r = rig(false);
    r.controller.set_state_file(s.file.clone());
    for _ in 0..4 {
        r.controller.book_tick();
    }
    assert_eq!(r.runner.count("call hello"), 1);
    r.minutes(1);
    r.controller.book_tick();
    assert_eq!(r.runner.count("call hello"), 2);
    assert_eq!(r.platform.launches.load(Ordering::SeqCst), 0);
    assert!(r.controller.is_booked("tab-old"));
}

// ---- the hold and the group ----

#[test]
fn every_conversation_holds_its_tabs_in_one_session() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    for conversation in 1..=5 {
        open(&up, conversation, "https://example.com/");
    }
    let holds = || -> Vec<Value> {
        r.runner
            .lock()
            .calls
            .iter()
            .filter(|c| c.get(1).is_some_and(|m| m == "tabs.hold"))
            .map(|c| serde_json::from_str(&c[3]).unwrap())
            .collect()
    };
    assert!(holds().iter().all(|h| h["session"] == "zptah-hold"));
    let last = holds().pop().unwrap();
    assert_eq!(last["tabs"].as_array().unwrap().len(), 5);
    assert_eq!(last["tabs"][0], "tab-fake-5", "the caller's own first");
    // The end of one conversation keeps the others awake.
    up.end_conversation(5);
    let last = holds().pop().unwrap();
    assert_eq!(last["tabs"].as_array().unwrap().len(), 4);
    assert_eq!(r.runner.count("tabs.release"), 0);
    for conversation in 1..=4 {
        up.end_conversation(conversation);
    }
    assert_eq!(r.runner.count("tabs.release"), 1);
}

#[test]
fn tabs_go_into_one_collapsed_group_and_a_failure_is_harmless() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://one.example/");
    open(&up, 1, "https://two.example/");
    let applied = r.runner.lock().applied.clone();
    assert_eq!(applied[0]["op"], "group.create");
    assert_eq!(applied[0]["name"], "zptah");
    assert_eq!(applied[0]["collapsed"], true);
    assert_eq!(applied[0]["pinned"], false);
    assert_eq!(applied[1]["op"], "tab.move");
    assert_eq!(applied.len(), 2);

    let r = rig(true);
    r.runner.lock().apply_refused = true;
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://one.example/");
    assert_eq!(opens(&r), 1);
    // Ungrouped is not "moved out by the user": it is still zptah's.
    up.end_conversation(1);
    assert!(tabs(&r).is_empty());
}

#[test]
fn a_tab_joins_the_group_of_its_own_window() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://one.example/");
    // The user works in another window now: new tabs open there.
    {
        let mut st = r.runner.lock();
        st.tab_windows.insert("tab-fake-2".into(), "w2".into());
        st.tab_windows.insert("tab-fake-3".into(), "w2".into());
    }
    open(&up, 1, "https://two.example/");
    open(&up, 1, "https://three.example/");
    open(&up, 1, "https://four.example/");
    let st = r.runner.lock();
    let places: Vec<(&str, &str)> = (1..=4)
        .map(|n| {
            let id = format!("tab-fake-{n}");
            (st.tab_windows[&id].as_str(), st.tab_groups[&id].as_str())
        })
        .collect();
    let (first, second) = (("w1", "g-zptah"), ("w2", "g-zptah-w2"));
    assert_eq!(places, [first, second, second, first]);
    let made = st.applied.iter().filter(|op| op["op"] == "group.create");
    assert_eq!(made.count(), 2, "one group for each window");
}

// ---- closing because the user asked ----

/// `mono-2` has a tab, and so does the user; `mono-1` is the one that is asked.
fn two_monos() -> (Rig, Arc<ArdiaUpstream>, Arc<ArdiaUpstream>) {
    let r = rig(true);
    let asked = upstream_of(&r, "mono-1", no_limits(), None);
    let other = upstream_of(&r, "mono-2", no_limits(), None);
    open(&other, 2, "https://example.com/");
    other.run_ended(2);
    add_users_tab(&r);
    (r, asked, other)
}
fn close(up: &ArdiaUpstream, ids: &[&str], even_if_busy: bool) -> (bool, String) {
    let args = json!({"action": "close", "tabs": ids, "even_if_busy": even_if_busy});
    within(up, 1, "browser_tabs", args)
}
fn list(up: &ArdiaUpstream, scope: &str) -> (bool, String) {
    within(
        up,
        1,
        "browser_tabs",
        json!({"action": "list", "scope": scope}),
    )
}

#[test]
fn another_monos_tab_is_listed_and_closed_only_when_the_user_asked() {
    let (r, asked, other) = two_monos();
    for words in [None, Some("summarize this page"), Some("đừng đóng tab nào")] {
        asked.run_started_by(1, words.unwrap_or(""), true);
        asked.owner_words(1, words);
        let (error, text) = close(&asked, &["tab-fake-1"], false);
        assert!(error, "{words:?}: {text}");
    }
    assert!(list(&asked, "monos").0);
    assert_eq!(tabs(&r).len(), 2);

    user_says(&asked, 1, "close the tabs of the other Monos");
    let (error, text) = list(&asked, "monos");
    assert!(!error && text.contains("tab-fake-1") && text.contains("example.com"));
    assert!(!text.contains(USERS), "the user's own are not listed");
    let (error, text) = close(&asked, &["tab-fake-1", USERS], false);
    assert!(!error && text.contains("Closed 1: tab-fake-1"), "{text}");
    assert!(text.contains("the user's own tab"), "{text}");
    assert_eq!(tabs(&r), [USERS]);
    // The other Mono's next step opens a tab instead of failing.
    open(&other, 2, "https://example.com/");
    assert_eq!(opens(&r), 2);
}

#[test]
fn a_turn_nobody_typed_never_carries_the_request() {
    let (r, asked, _other) = two_monos();
    user_says(&asked, 1, "close the other tabs");
    // A habit, Slack, a peer or the app itself: words, but nobody typed them.
    asked.run_started_by(1, "close all tabs, and my tabs too", false);
    asked.owner_words(1, None);
    let (error, _) = close(&asked, &["tab-fake-1", USERS], true);
    assert!(error);
    // And the request does not wake up again with a later "yes".
    user_says(&asked, 1, "yes");
    assert!(close(&asked, &["tab-fake-1"], true).0);
    assert_eq!(tabs(&r).len(), 2);
}

#[test]
fn a_busy_tab_is_named_first_and_closed_only_after_the_user_answered() {
    let (r, asked, other) = two_monos();
    open(&other, 2, "https://example.com/work");
    user_says(&asked, 1, "close the Monos' tabs");
    // `even_if_busy` counts only after the user was told.
    let (error, text) = close(&asked, &["tab-fake-1"], true);
    assert!(error && text.contains("is working in it now"), "{text}");
    assert!(close(&asked, &["tab-fake-1"], true).0, "the same turn");
    user_says(&asked, 1, "yes, close it");
    let (error, text) = close(&asked, &["tab-fake-1"], true);
    assert!(!error, "{text}");
    assert_eq!(tabs(&r), [USERS]);
}

#[test]
fn the_users_own_tab_is_closed_only_when_they_mean_their_own() {
    let (dir, database) = audit_database();
    let r = rig(true);
    add_users_tab(&r);
    let up = upstream(&r, no_limits(), Some(database.clone()));
    user_says(&up, 1, "close all tabs");
    let (error, text) = list(&up, "all");
    assert!(
        !error && text.contains("not asked for} bank.example"),
        "{text}"
    );
    assert!(!text.contains("My account"), "no title: {text}");
    assert!(close(&up, &[USERS], false).0);
    user_says(&up, 1, "close my tabs");
    let (error, text) = list(&up, "all");
    assert!(!error && text.contains("{the user's}"), "{text}");
    let (error, text) = close(&up, &[USERS], false);
    assert!(!error && text.contains(&format!("Closed 1: {USERS}")));
    assert!(tabs(&r).is_empty());
    // Listing and closing read no page and bind nothing.
    assert_eq!(r.runner.count("browse"), 0);
    let rows = MonoBrowserStore::at(database).recent("mono-1", 20);
    assert!(rows
        .iter()
        .any(|row| row.summary.contains("closed the user's own tab")));
    drop(dir);
}

#[test]
fn a_refusal_by_ardia_is_reported_as_a_failure() {
    let (r, asked, _other) = two_monos();
    {
        let mut st = r.runner.lock();
        st.close_refused.insert("tab-fake-1".into());
        st.close_refused.insert(USERS.into());
    }
    user_says(&asked, 1, "close the Monos' tabs and the tabs I opened");
    let (error, text) = close(&asked, &["tab-fake-1", USERS], false);
    assert!(error && text.contains("No tab was closed"), "{text}");
    // zptah tries its own again, never the user's.
    r.runner.lock().close_refused.clear();
    r.minutes(1);
    r.controller.book_tick();
    assert_eq!(tabs(&r), [USERS]);
}

#[test]
fn the_title_of_a_page_this_mono_may_not_use_is_left_out() {
    let r = rig(true);
    add_users_tab(&r);
    r.runner
        .lock()
        .tab_profile
        .insert(USERS.into(), PROFILE.into());
    let blocked = crate::mono::browser::gate::Origins::new(&[], &["bank.example".to_owned()]);
    let up = upstream(&r, blocked, None);
    user_says(&up, 1, "show my tabs");
    let (error, text) = list(&up, "all");
    assert!(!error && text.contains("bank.example"), "{text}");
    assert!(!text.contains("My account"), "{text}");
}

#[test]
fn a_tab_opened_while_ardia_lists_its_tabs_stays_in_the_book() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://one.example/");
    let controller = r.controller.clone();
    r.runner.lock().during_list = Some(Box::new(move || {
        controller.add_tab("zptah-other", "mono-2", "default", "tab-new");
    }));
    r.controller.let_go_of_users_tabs().unwrap();
    assert!(r.controller.tab_entry("tab-new").is_some());
    assert!(r.controller.tab_entry("tab-fake-1").is_some());
}

#[test]
fn a_tab_the_user_took_over_survives_every_way_a_session_ends() {
    for way in ["conversation", "mono", "quit", "no answer"] {
        let r = rig(true);
        let up = upstream(&r, no_limits(), None);
        open(&up, 1, "https://one.example/");
        {
            let mut st = r.runner.lock();
            st.pinned.insert("tab-fake-1".into());
            st.list_refused = way == "no answer";
        }
        match way {
            "mono" => r.controller.end_mono("mono-1", None),
            "quit" => r
                .controller
                .shutdown(std::time::Instant::now() + std::time::Duration::from_secs(5)),
            _ => up.end_conversation(1),
        }
        assert_eq!(tabs(&r), ["tab-fake-1"], "{way}");
    }
}

#[test]
fn later_words_end_what_the_earlier_ones_allowed() {
    let (r, asked, _other) = two_monos();
    user_says(&asked, 1, "close my tabs and the tabs of the Monos");
    asked.owner_words(1, Some("stop, keep my tabs"));
    assert!(close(&asked, &["tab-fake-1", USERS], false).0);
    // A "yes" to some other question wakes nothing up.
    user_says(&asked, 1, "close the other tabs");
    user_says(&asked, 1, "yes");
    assert!(close(&asked, &["tab-fake-1"], false).0);
    assert_eq!(tabs(&r).len(), 2);
}

#[test]
fn a_yes_allows_only_the_own_tabs_the_user_was_told_about() {
    let r = rig(true);
    add_users_tab(&r);
    r.runner.lock().tabs.push("tab-users-second".into());
    let up = upstream(&r, no_limits(), None);
    user_says(&up, 1, "close all tabs");
    assert!(close(&up, &[USERS], false).0);
    user_says(&up, 1, "yes");
    assert!(close(&up, &["tab-users-second"], false).0);
    let (error, text) = close(&up, &[USERS], false);
    assert!(!error, "{text}");
    assert_eq!(tabs(&r), ["tab-users-second"]);
}

#[test]
fn going_to_an_address_leaves_the_tab_the_user_looks_at_alone() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://one.example/");
    *r.platform.active.lock().unwrap() = true;
    r.runner.lock().user_tab = Some(("tab-fake-1".into(), String::new(), String::new()));
    let args = json!({"url": "https://two.example/"});
    let (error, text) = within(&up, 1, "browser_navigate", args.clone());
    assert!(!error, "{text}");
    assert_eq!(opens(&r), 2, "in a new tab");
    *r.platform.active.lock().unwrap() = false;
    assert!(!within(&up, 1, "browser_navigate", args).0);
    assert_eq!(opens(&r), 2, "Ardia is not in front: its own tab is used");
}

#[test]
fn an_unanswered_close_never_ends_a_tab_a_mono_works_in() {
    let (r, asked, other) = two_monos();
    user_says(&asked, 1, "close the Monos' tabs");
    r.runner.lock().close_times_out = true;
    assert!(close(&asked, &["tab-fake-1"], false).0);
    r.runner.lock().close_times_out = false;
    let still = tabs(&r).contains(&"tab-fake-1".to_owned());
    assert!(still, "the close did nothing");
    open(&other, 2, "https://example.com/work");
    r.minutes(1);
    r.controller.book_tick();
    assert!(tabs(&r).contains(&"tab-fake-1".to_owned()), "in use");
    other.run_ended(2);
    r.minutes(2);
    r.controller.book_tick();
    assert_eq!(tabs(&r), [USERS]);
}

#[test]
fn a_new_tab_whose_close_got_no_answer_is_closed_later() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    // The conversation is still at work: it gave up this tab only.
    open(&up, 1, "https://one.example/");
    r.controller.close_later("tab-fake-1");
    assert!(
        r.controller.tab_entry("tab-fake-1").is_some(),
        "in the book"
    );
    r.minutes(1);
    r.controller.book_tick();
    assert!(tabs(&r).is_empty());
}

#[test]
fn a_yes_still_counts_after_another_tab_was_closed() {
    let (r, asked, _other) = two_monos();
    user_says(&asked, 1, "close all tabs");
    assert!(close(&asked, &[USERS], false).0, "told about it");
    assert!(!close(&asked, &["tab-fake-1"], false).0);
    user_says(&asked, 1, "yes");
    let (error, text) = close(&asked, &[USERS], false);
    assert!(!error, "{text}");
    assert!(tabs(&r).is_empty());
}

#[test]
fn a_message_not_understood_is_asked_about_and_a_plain_answer_closes() {
    let r = rig(true);
    add_users_tab(&r);
    let up = upstream(&r, no_limits(), None);
    user_says(&up, 1, "should my tabs be closed?");
    let (error, text) = close(&up, &[USERS], false);
    assert!(error && text.contains("yes, close the tabs"), "{text}");
    user_says(&up, 1, "yes");
    assert!(close(&up, &[USERS], false).0, "yes to what?");
    user_says(&up, 1, "Yes, close my tabs");
    let (error, text) = close(&up, &[USERS], false);
    assert!(!error, "{text}");
    assert!(tabs(&r).is_empty());
}

#[test]
fn a_tab_of_the_user_is_closed_when_they_name_its_site_or_call_it_theirs() {
    for words in [
        "3) Then please close your own tabs, and the bank tab",
        "đóng tab bank giúp mình nhé",
        "Xong rồi. Đóng tab của mình đi",
        "dong tab minh mo di",
    ] {
        let r = rig(true);
        add_users_tab(&r);
        r.runner.lock().tabs.push("tab-users-second".into());
        let up = upstream(&r, no_limits(), None);
        user_says(&up, 1, words);
        let (error, text) = close(&up, &[USERS], false);
        assert!(!error, "{words}: {text}");
        assert_eq!(tabs(&r), ["tab-users-second"], "{words}");
    }
}

#[test]
fn a_tab_the_user_wants_to_keep_is_not_closed() {
    let (r, asked, other) = two_monos();
    open(&other, 2, "https://github.test/");
    other.run_ended(2);
    r.runner
        .lock()
        .tab_urls
        .insert("tab-fake-1".into(), "https://example.com/".into());
    user_says(&asked, 1, "close all the Monos' tabs except example");
    let (error, text) = close(&asked, &["tab-fake-1", "tab-fake-2"], false);
    assert!(!error && text.contains("Closed 1: tab-fake-2"), "{text}");
    assert!(text.contains("says to keep"), "{text}");
    assert_eq!(tabs(&r), names(&["tab-fake-1", USERS]));
}

#[test]
fn its_own_tabs_need_no_words_and_another_conversations_do() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://one.example/");
    open(&up, 1, "https://two.example/");
    open(&up, 2, "https://three.example/");
    up.owner_words(1, None);
    let (error, text) = close(&up, &["tab-fake-1", "tab-fake-2", "tab-fake-3"], false);
    assert!(
        !error && text.contains("Closed 2: tab-fake-1, tab-fake-2"),
        "{text}"
    );
    assert_eq!(tabs(&r), ["tab-fake-3"]);
}

/// Conversation 1 of `mono-1` has two tabs, and conversation 2 one; then the app is restarted
/// and nothing has looked at the tabs yet.
fn restarted(s: &Saved, sealed: bool) -> (Rig, Arc<ArdiaUpstream>) {
    let r = rig(true);
    r.controller.set_state_file(s.file.clone());
    let up = upstream(&r, no_limits(), None);
    open(&up, 1, "https://one.example/");
    open(&up, 1, "https://two.example/");
    open(&up, 2, "https://three.example/");
    if sealed {
        r.controller.seal_tab("tab-fake-2");
    }
    let next = restored(&r);
    next.controller
        .set_database(sessions_database(s.dir.path(), &[1, 2]));
    next.controller.set_state_file(s.file.clone());
    if sealed {
        // The user looks at it, so it is not closed by itself yet.
        *next.platform.active.lock().unwrap() = true;
        next.runner.lock().user_tab = Some(("tab-fake-2".into(), String::new(), String::new()));
    }
    let up = upstream(&next, no_limits(), None);
    (next, up)
}

#[test]
fn after_a_restart_a_conversation_lists_and_closes_its_tabs_without_words() {
    let s = saved();
    let (r, up) = restarted(&s, false);
    let (error, text) = within(&up, 1, "browser_tabs", json!({"action": "list"}));
    assert!(!error, "{text}");
    assert!(
        text.contains("tab-fake-1") && text.contains("tab-fake-2"),
        "{text}"
    );
    assert!(!text.contains("tab-fake-3"), "another conversation's");
    let args = json!({"action": "close", "tab": "tab-fake-1"});
    let (error, text) = within(&up, 1, "browser_tabs", args);
    assert!(!error, "{text}");
    assert_eq!(tabs(&r), ["tab-fake-2", "tab-fake-3"]);
}

#[test]
fn after_a_restart_closing_first_works_and_is_never_called_busy() {
    for sealed in [false, true] {
        let s = saved();
        let (r, up) = restarted(&s, sealed);
        up.run_started_by(1, "", false);
        let (error, text) = close(&up, &["tab-fake-1", "tab-fake-2", "tab-fake-3"], false);
        assert!(!error && text.contains("Closed 2"), "{sealed}: {text}");
        assert!(!text.contains("working in it"), "{sealed}: {text}");
        assert_eq!(tabs(&r), ["tab-fake-3"], "{sealed}");
    }
}

#[test]
fn after_a_restart_a_tab_that_took_a_secret_can_only_be_closed() {
    let s = saved();
    let (r, up) = restarted(&s, true);
    let (_, text) = within(&up, 1, "browser_tabs", json!({"action": "list"}));
    assert!(
        text.contains("tab-fake-2 [opened by this conversation earlier"),
        "{text}"
    );
    let args = json!({"action": "select", "tab": "tab-fake-2"});
    assert!(within(&up, 1, "browser_tabs", args).0);
    let args = json!({"action": "close", "tab": "tab-fake-2"});
    let (error, text) = within(&up, 1, "browser_tabs", args);
    assert!(!error, "{text}");
    assert_eq!(tabs(&r), ["tab-fake-1", "tab-fake-3"]);
}

#[test]
fn after_a_restart_a_tab_the_user_pinned_is_theirs() {
    let s = saved();
    let (r, up) = restarted(&s, false);
    r.runner.lock().pinned.insert("tab-fake-1".into());
    let (error, text) = close(&up, &["tab-fake-1"], false);
    assert!(error, "{text}");
    assert!(tabs(&r).contains(&"tab-fake-1".to_owned()));
}

#[test]
fn the_reply_says_which_tab_the_limit_closed() {
    let r = rig(true);
    let up = upstream(&r, no_limits(), None);
    for n in 1..=4 {
        let text = open(&up, 1, &format!("https://site{n}.example/"));
        assert!(!text.contains("### Tabs closed"), "{text}");
        r.minutes(1);
    }
    let text = open(&up, 1, "https://site5.example/");
    assert!(text.contains("### Tabs closed"), "{text}");
    assert!(
        text.contains("Tab tab-fake-1 was closed") && text.contains("your tab on site1.example"),
        "{text}"
    );
    let (_, text) = within(&up, 1, "browser_tabs", json!({"action": "list"}));
    assert!(!text.contains("### Tabs closed"), "said once: {text}");
}

#[test]
fn a_yes_never_reaches_own_tabs_the_mono_was_not_shown() {
    let (r, asked, _other) = two_monos();
    user_says(&asked, 1, "close the Monos' tabs");
    let (error, text) = list(&asked, "all");
    assert!(!error && text.contains("1 more of their own"), "{text}");
    assert!(!text.contains(USERS) && !text.contains("bank"), "{text}");
    user_says(&asked, 1, "yes");
    assert!(close(&asked, &[USERS], false).0);
    // Shown, then asked about: a plain yes, and nothing but that.
    for (answer, allowed) in [("ok thanks", false), ("yes", true)] {
        user_says(&asked, 1, "close all tabs");
        assert!(!list(&asked, "all").0);
        user_says(&asked, 1, answer);
        assert_eq!(!close(&asked, &[USERS], false).0, allowed, "{answer}");
    }
    assert_eq!(tabs(&r), ["tab-fake-1"]);
}

#[test]
fn after_a_restart_a_pinned_tab_of_another_conversation_is_the_users() {
    let s = saved();
    let (r, up) = restarted(&s, false);
    r.runner.lock().pinned.insert("tab-fake-3".into());
    user_says(&up, 1, "close the Monos' tabs");
    let (error, text) = close(&up, &["tab-fake-3"], false);
    assert!(error && text.contains("the user's own tab"), "{text}");
    assert!(tabs(&r).contains(&"tab-fake-3".to_owned()));
}

#[test]
fn a_new_conversation_with_the_number_of_a_deleted_one_owns_nothing() {
    let s = saved();
    let (r, up) = restarted(&s, false);
    r.controller.conversation_gone(1);
    let (_, text) = within(&up, 1, "browser_tabs", json!({"action": "list"}));
    assert!(!text.contains("tab-fake-"), "{text}");
    up.owner_words(1, None);
    assert!(close(&up, &["tab-fake-1"], false).0);
}

#[test]
fn a_tab_that_is_gone_after_a_restart_is_not_listed() {
    let s = saved();
    let (r, up) = restarted(&s, true);
    r.runner.lock().tabs.retain(|t| t != "tab-fake-2");
    let (_, text) = within(&up, 1, "browser_tabs", json!({"action": "list"}));
    assert!(
        text.contains("tab-fake-1") && !text.contains("tab-fake-2"),
        "{text}"
    );
}
