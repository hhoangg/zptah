//! Review fixes of the Threads surface: the composers of the floating panel, the Mono a thread
//! page belongs to, the reply search, a rebuilt view, a channel that follows live changes, an
//! unread report and the hidden draft sessions. Nothing here waits on a clock.
use super::floating_tests::float_on;
use super::tests::Setup;
use super::thread_tests::{finish, make, nth, seed_rows, views};
use super::thread_ui_tests::{counts_loaded, cx_motion, panel, reload, route, settled, started};
use super::*;
use crate::monos::channel::{ChannelChip, SEARCH_RUNS};
use crate::monos::channel_ui::Slot;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::{
    ChatType,
    threads::{self as core_threads, MonoThread, ThreadSource, ThreadStatus},
};
use std::sync::atomic::Ordering;

fn report(s: &Setup, mono: &str, text: &str, cx: &mut TestAppContext) -> String {
    s.manager.update(cx, |m, cx| {
        m.create_report_thread_for_test(
            mono,
            ThreadSource::Habit,
            "Habit \u{b7} Review",
            core_threads::RootBody {
                text: text.into(),
                ..Default::default()
            },
            cx,
        )
    })
}

fn second_threads_mono(s: &Setup, first: &str, cx: &mut TestAppContext) -> String {
    let project = s.project.clone();
    let handle: gpui::AnyWindowHandle = s.window.into();
    handle
        .update(cx, |_, w, cx| {
            s.manager.update(cx, |m, cx| {
                m.create_typed(vec![project], ChatType::Threads, w, cx)
            })
        })
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        s.manager
            .read(cx)
            .roster
            .monos
            .iter()
            .find(|m| m.chat_type == ChatType::Threads && m.id != first)
            .unwrap()
            .id
            .clone()
    })
}

#[gpui::test]
fn a_reply_in_the_floating_thread_page_never_starts_a_thread_through_the_channel_composer(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx.update(input::bind);
    let thread = report(&s, &mono, "all clear", cx);
    cx.run_until_parked();
    reload(&s, &mono, cx);
    let floating = float_on(cx, &s.manager, &mono);
    let visual = &mut VisualTestContext::from_window(floating.into(), cx);
    visual.run_until_parked();
    floating
        .update(visual, |f, _, cx| f.open_thread(thread.clone(), cx))
        .unwrap();
    visual.run_until_parked();
    // The channel and the thread page have a draft conversation each.
    let (channel, page) = s.manager.update(visual, |m, cx| {
        (
            m.ensure_draft(&mono, Slot::Floating, cx),
            m.ensure_draft(&mono, Slot::FloatingThread, cx),
        )
    });
    let (channel, page) = (channel.unwrap(), page.unwrap());
    assert_ne!(channel.entity_id(), page.entity_id());
    floating
        .update(visual, |f, w, cx| f.focus_composer(w, cx))
        .unwrap();
    visual.simulate_input("thanks");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    let rows = s.manager.read_with(visual, |m, _| m.channel_rows(&mono));
    assert_eq!(rows.len(), 1, "the reply made another thread: {rows:?}");
    assert_eq!(rows[0].id, thread);
    assert!(
        s.manager
            .read_with(visual, |m, _| m.session_of_thread(&thread))
            .is_some(),
        "the reply went into the thread"
    );
}

#[gpui::test]
fn a_thread_page_follows_the_mono_of_its_thread_in_both_windows(cx: &mut TestAppContext) {
    let (s, first) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx.update(input::bind);
    let second = second_threads_mono(&s, &first, cx);
    settled(&s, cx);
    let one = report(&s, &first, "first", cx);
    let two = report(&s, &second, "second", cx);
    cx.run_until_parked();
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    // Main window: the page opened in one Mono is gone when the other opens.
    let handle: gpui::AnyWindowHandle = s.window.into();
    handle
        .update(visual, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.open(&first, w, cx));
        })
        .unwrap();
    visual.run_until_parked();
    s.manager
        .update(visual, |m, cx| m.show_thread(&one, None, cx));
    visual.run_until_parked();
    let page = s
        .manager
        .read_with(visual, |m, _| m.thread_ui.page.clone())
        .map(|(_, page)| page)
        .expect("the page of the first Mono");
    assert_eq!(page.read_with(visual, |p, _| p.mono().to_owned()), first);
    handle
        .update(visual, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.open(&second, w, cx));
        })
        .unwrap();
    visual.run_until_parked();
    assert!(
        s.manager
            .read_with(visual, |m, _| m.thread_ui.page.is_none()),
        "the page of another Mono was dropped"
    );
    s.manager
        .update(visual, |m, cx| m.show_thread(&two, None, cx));
    visual.run_until_parked();
    let page = s
        .manager
        .read_with(visual, |m, _| m.thread_ui.page.clone())
        .map(|(_, page)| page)
        .expect("the page of the second Mono");
    assert_eq!(page.read_with(visual, |p, _| p.mono().to_owned()), second);
    // A reply goes into the thread's own Mono.
    focus_page_composer(&page, visual);
    visual.simulate_input("ok");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    assert_eq!(views(&s, &second, visual).len(), 1);
    assert!(views(&s, &first, visual).is_empty());

    // Floating panel: selecting another Mono drops the page and the thread.
    let floating = float_on(visual, &s.manager, &first);
    floating
        .update(visual, |f, _, cx| f.open_thread(one.clone(), cx))
        .unwrap();
    let panel_visual = &mut VisualTestContext::from_window(floating.into(), visual);
    panel_visual.run_until_parked();
    assert_eq!(
        floating
            .read_with(panel_visual, |f, cx| f.page_mono(cx))
            .unwrap(),
        Some(first.clone())
    );
    floating
        .update(panel_visual, |f, w, cx| f.select(second.clone(), w, cx))
        .unwrap();
    panel_visual.run_until_parked();
    assert_eq!(
        floating
            .read_with(panel_visual, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        None
    );
    floating
        .update(panel_visual, |f, _, cx| f.open_thread(two.clone(), cx))
        .unwrap();
    panel_visual.run_until_parked();
    assert_eq!(
        floating
            .read_with(panel_visual, |f, cx| f.page_mono(cx))
            .unwrap(),
        Some(second)
    );
}

fn focus_page_composer(
    page: &Entity<crate::monos::thread_page::ThreadPage>,
    visual: &mut VisualTestContext,
) {
    visual.update(|window, cx| page.update(cx, |p, cx| p.focus_composer(window, cx)));
}

#[gpui::test]
fn a_newer_keystroke_skips_the_search_it_replaced_before_it_reads_the_store(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    seed_rows(&s, &mono, 5, |_, _| {});
    reload(&s, &mono, cx);
    let before = SEARCH_RUNS.load(Ordering::SeqCst);
    for text in ["t", "th", "thr", "thre"] {
        s.manager
            .update(cx, |m, cx| m.set_channel_search(&mono, text, cx));
    }
    cx.run_until_parked();
    assert_eq!(
        SEARCH_RUNS.load(Ordering::SeqCst) - before,
        1,
        "only the last keystroke reached the store"
    );
    let hits = s.manager.read_with(cx, |m, _| m.channel_hits(&mono));
    assert_eq!(hits.len(), 5);
}

#[gpui::test]
fn a_live_change_outside_the_hits_neither_reruns_the_search_nor_empties_the_list(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    seed_rows(&s, &mono, 3, |n, t| {
        if n == 3 {
            t.root_excerpt = "unrelated".into();
        }
    });
    reload(&s, &mono, cx);
    s.manager
        .update(cx, |m, cx| m.set_channel_search(&mono, "thread", cx));
    cx.run_until_parked();
    let hits =
        |cx: &mut TestAppContext| s.manager.read_with(cx, |m, _| m.channel_hits(&mono)).len();
    assert_eq!(hits(cx), 2);
    let before = SEARCH_RUNS.load(Ordering::SeqCst);
    s.manager.update(cx, |m, cx| {
        m.channel_live_for_test(&mono, "t0003", ThreadStatus::Done, Some(500), cx)
    });
    assert_eq!(hits(cx), 2, "the list does not flash empty");
    cx.run_until_parked();
    assert_eq!(hits(cx), 2);
    assert_eq!(
        SEARCH_RUNS.load(Ordering::SeqCst) - before,
        0,
        "a change outside the hits does not search again"
    );
}

#[gpui::test]
fn a_search_refresh_keeps_the_old_hits_until_the_new_ones_arrive(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    seed_rows(&s, &mono, 2, |_, _| {});
    reload(&s, &mono, cx);
    s.manager
        .update(cx, |m, cx| m.set_channel_search(&mono, "thread", cx));
    cx.run_until_parked();
    let mut row = MonoThread::new(
        &mono,
        ThreadSource::You,
        "You",
        "another thread",
        ThreadStatus::Done,
        99,
    );
    row.id = "t9999".into();
    write(&s, |conn| core_threads::insert(conn, &row).unwrap());
    s.manager
        .update(cx, |m, cx| m.channel_insert_for_test(&row, cx));
    assert_eq!(
        s.manager.read_with(cx, |m, _| m.channel_hits(&mono)).len(),
        2,
        "the old hits stay while the refresh runs"
    );
    cx.run_until_parked();
    assert_eq!(
        s.manager.read_with(cx, |m, _| m.channel_hits(&mono)).len(),
        3
    );
}

#[gpui::test]
fn a_search_refresh_that_is_the_last_page_drops_the_hits_that_no_longer_match(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    seed_rows(&s, &mono, 150, |_, _| {});
    reload(&s, &mono, cx);
    s.manager
        .update(cx, |m, cx| m.set_channel_search(&mono, "thread", cx));
    cx.run_until_parked();
    s.manager
        .update(cx, |m, cx| m.search_threads(&mono, "thread", Some(100), cx));
    cx.run_until_parked();
    assert_eq!(
        s.manager.read_with(cx, |m, _| m.channel_hits(&mono)).len(),
        150,
        "two pages are loaded"
    );
    // Most of them stop matching; the refresh after a new thread is then the whole answer.
    write(&s, |conn| {
        conn.execute("DELETE FROM mono_threads WHERE id <= 't0146'", [])
            .unwrap();
    });
    let mut row = MonoThread::new(
        &mono,
        ThreadSource::You,
        "You",
        "another thread",
        ThreadStatus::Done,
        999,
    );
    row.id = "t9999".into();
    write(&s, |conn| core_threads::insert(conn, &row).unwrap());
    s.manager
        .update(cx, |m, cx| m.channel_insert_for_test(&row, cx));
    cx.run_until_parked();
    let hits: Vec<String> = s
        .manager
        .read_with(cx, |m, _| m.channel_hits(&mono))
        .into_iter()
        .map(|h| h.thread.id)
        .collect();
    assert_eq!(hits.len(), 5, "only the threads that still match: {hits:?}");
    assert!(
        !s.manager.read_with(cx, |m, _| m.channel_has_more(&mono)),
        "the refreshed page was the last one"
    );
}

/// A thread with a session whose one reply says `reply`, written to the store only.
fn thread_with_reply(s: &Setup, mono: &str, id: &str, reply: &str, at: u64) {
    let mut db = locked(&s.store).unwrap();
    let session = db.create("codex", &s.project).unwrap().id;
    let row = |role: &str, text: &str| monocode_core::transcript::Row {
        role: role.into(),
        text: text.into(),
        first: true,
        sent_at: None,
    };
    db.write_rows(session, 0, &[row("user", "hello"), row("assistant", reply)])
        .unwrap();
    let conn = core_threads::open(&db).unwrap();
    let mut thread = MonoThread::new(
        mono,
        ThreadSource::You,
        "You",
        "plain",
        ThreadStatus::Done,
        at,
    );
    thread.id = id.into();
    thread.session_id = Some(session);
    core_threads::insert(&conn, &thread).unwrap();
}

#[gpui::test]
fn a_reply_pass_that_stops_at_an_index_error_still_refreshes_the_running_search(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    thread_with_reply(&s, &mono, "t0001", "nothing to see", 1);
    // The first search runs the pass once and makes the index.
    s.manager
        .update(cx, |m, cx| m.set_channel_search(&mono, "zebra", cx));
    cx.run_until_parked();
    assert!(
        s.manager
            .read_with(cx, |m, _| m.channel_hits(&mono))
            .is_empty(),
        "nothing matches yet"
    );
    // From now on the index rejects the replies of a thread that says `boom`.
    let database = core_threads::open_at(&locked(&s.store).unwrap()).unwrap().1;
    let index = monocode_core::search::index::path_for(&database).unwrap();
    core_threads::Connection::open(index)
        .unwrap()
        .execute_batch(
            "CREATE TRIGGER reject_boom BEFORE INSERT ON rows WHEN new.text LIKE '%boom%'
             BEGIN SELECT RAISE(ABORT, 'index is read only'); END;",
        )
        .unwrap();
    thread_with_reply(&s, &mono, "t0002", "a zebra here", 2);
    thread_with_reply(&s, &mono, "t0003", "boom here", 3);
    // The pass indexes the zebra thread and stops at the next one: the search still reads again.
    s.manager
        .update(cx, |m, cx| m.index_thread_replies(&mono, cx));
    cx.run_until_parked();
    let hits: Vec<String> = s
        .manager
        .read_with(cx, |m, _| m.channel_hits(&mono))
        .into_iter()
        .map(|h| h.thread.id)
        .collect();
    assert_eq!(hits, vec!["t0002".to_owned()]);
}

#[gpui::test]
fn the_row_of_an_unloaded_thread_is_read_in_the_background(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    seed_rows(&s, &mono, 3, |_, _| {});
    assert!(
        s.manager
            .read_with(cx, |m, _| m.thread_row(&mono, "t0002"))
            .is_none(),
        "a draw never reads the database"
    );
    s.manager
        .update(cx, |m, cx| m.ensure_thread_row(&mono, "t0002", cx));
    assert!(
        s.manager
            .read_with(cx, |m, _| m.thread_row(&mono, "t0002"))
            .is_none()
    );
    cx.run_until_parked();
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.thread_row(&mono, "t0002"))
            .map(|r| r.id),
        Some("t0002".to_owned())
    );
}

#[gpui::test]
fn a_reopened_thread_gets_a_composer_for_its_new_view(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx_motion(&mut VisualTestContext::from_window(s.window.into(), cx));
    let thread = started(&s, &mono, "work", cx);
    // Idle threads let go of their view, as in the app (the fixture keeps them by default).
    s.manager.update(cx, |m, _| m.keep_idle_threads = false);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    let (session, view) = nth(&s, &mono, 0, visual);
    finish(&s, &mono, session, &view, visual);
    let page = s
        .manager
        .read_with(visual, |m, _| m.thread_ui.page.clone())
        .map(|(_, page)| page)
        .unwrap();
    let first = page
        .read_with(visual, |p, cx| p.composer_conversation(cx))
        .expect("a composer for the loaded view");
    assert_eq!(first.entity_id(), view.entity_id());
    s.manager.update(visual, |m, cx| m.close_thread_page(cx));
    visual.run_until_parked();
    assert!(views(&s, &mono, visual).is_empty(), "the view was dropped");
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    let (_, again) = nth(&s, &mono, 0, visual);
    assert_ne!(again.entity_id(), view.entity_id(), "a new view was loaded");
    let page = s
        .manager
        .read_with(visual, |m, _| m.thread_ui.page.clone())
        .map(|(_, page)| page)
        .unwrap();
    let bound = page
        .read_with(visual, |p, cx| p.composer_conversation(cx))
        .expect("a composer for the new view");
    assert_eq!(
        bound.entity_id(),
        again.entity_id(),
        "the composer sends to the view that is shown"
    );
}

#[gpui::test]
fn opening_a_thread_page_loads_the_first_page_of_a_channel_never_shown(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 3, |_, _| {});
    // The channel was never read (its state is made only now): a hotkey or a search hit stored
    // the route first.
    s.manager.update(cx, |m, cx| {
        m.threads.channels.remove(&mono);
        m.thread_ui.panels.remove(&mono);
        m.open_thread_page(&mono, "t0002", None, cx);
    });
    cx.run_until_parked();
    panel(&s, &mono, cx);
    cx.run_until_parked();
    assert_eq!(
        s.manager.read_with(cx, |m, _| m.channel_rows(&mono)).len(),
        3
    );
}

fn write<F: FnOnce(&core_threads::Connection)>(s: &Setup, change: F) {
    let db = locked(&s.store).unwrap();
    let conn = core_threads::open(&db).unwrap();
    change(&conn);
}

#[gpui::test]
fn a_reply_to_a_thread_outside_the_loaded_pages_brings_it_to_the_newest_end(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    seed_rows(&s, &mono, 150, |_, _| {});
    reload(&s, &mono, cx);
    let loaded = s.manager.read_with(cx, |m, _| m.channel_rows(&mono));
    assert_eq!(loaded.len(), 100);
    assert!(loaded.iter().all(|r| r.id != "t0010"));
    write(&s, |conn| {
        core_threads::record_reply(conn, "t0010", 1_000, true).unwrap();
    });
    s.manager.update(cx, |m, cx| {
        m.channel_live_for_test(&mono, "t0010", ThreadStatus::Done, Some(1_000), cx)
    });
    cx.run_until_parked();
    let rows = s.manager.read_with(cx, |m, _| m.channel_rows(&mono));
    assert_eq!(rows.len(), 101);
    assert_eq!(
        rows.last().unwrap().id,
        "t0010",
        "the newest, at the bottom"
    );
    assert!(
        s.manager.read_with(cx, |m, _| m.channel_has_more(&mono)),
        "the older pages are still to come"
    );
}

#[gpui::test]
fn a_thread_that_becomes_running_shows_under_the_running_chip(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    seed_rows(&s, &mono, 3, |_, _| {});
    s.manager.update(cx, |m, cx| {
        m.set_channel_chip(&mono, ChannelChip::Running, cx)
    });
    cx.run_until_parked();
    assert!(
        s.manager
            .read_with(cx, |m, _| m.channel_rows(&mono))
            .is_empty()
    );
    write(&s, |conn| {
        core_threads::set_status(conn, "t0002", ThreadStatus::Running, 50).unwrap();
    });
    s.manager.update(cx, |m, cx| {
        m.channel_live_for_test(&mono, "t0002", ThreadStatus::Running, Some(50), cx)
    });
    cx.run_until_parked();
    let rows = s.manager.read_with(cx, |m, _| m.channel_rows(&mono));
    assert_eq!(
        rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
        ["t0002"]
    );
}

#[gpui::test]
fn a_new_thread_during_a_search_shows_when_it_matches(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    seed_rows(&s, &mono, 2, |_, _| {});
    reload(&s, &mono, cx);
    s.manager
        .update(cx, |m, cx| m.set_channel_search(&mono, "thread", cx));
    cx.run_until_parked();
    assert_eq!(
        s.manager.read_with(cx, |m, _| m.channel_hits(&mono)).len(),
        2
    );
    let mut row = MonoThread::new(
        &mono,
        ThreadSource::You,
        "You",
        "another thread",
        ThreadStatus::Done,
        99,
    );
    row.id = "t9999".into();
    write(&s, |conn| core_threads::insert(conn, &row).unwrap());
    s.manager
        .update(cx, |m, cx| m.channel_insert_for_test(&row, cx));
    cx.run_until_parked();
    let hits = s.manager.read_with(cx, |m, _| m.channel_hits(&mono));
    assert_eq!(hits.len(), 3, "{hits:?}");
    assert!(hits.iter().any(|h| h.thread.id == "t9999"));
}

#[gpui::test]
fn opening_a_report_thread_with_no_session_reads_it(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = report(&s, &mono, "all clear", cx);
    cx.run_until_parked();
    counts_loaded(&s, cx);
    reload(&s, &mono, cx);
    let channel = panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    let unread = |visual: &mut VisualTestContext| {
        let chip = channel.read_with(visual, |p, cx| p.chip_labels(cx));
        let dock = s.manager.read_with(visual, |m, cx| {
            let mono = m.roster.get(&mono).unwrap().clone();
            m.mono_summary(&mono, cx).unread
        });
        (chip[3].clone(), dock)
    };
    assert_eq!(unread(visual), ("Unread 1".to_owned(), 1));
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    assert_eq!(unread(visual), ("Unread 0".to_owned(), 0));
    // The store keeps it read (the ordered writer ran).
    s.manager.update(visual, |m, cx| m.save(cx));
    visual.run_until_parked();
    let db = locked(&s.store).unwrap();
    let conn = core_threads::open(&db).unwrap();
    assert!(!core_threads::get(&conn, &thread).unwrap().unwrap().unread);
}

#[gpui::test]
fn the_session_back_link_is_forgotten_when_another_mono_opens(cx: &mut TestAppContext) {
    let (s, first) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let second = second_threads_mono(&s, &first, cx);
    let thread = started(&s, &first, "ship it", cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    let handle: gpui::AnyWindowHandle = s.window.into();
    handle
        .update(visual, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.open(&first, w, cx));
        })
        .unwrap();
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    s.manager.update(visual, |m, cx| {
        m.card_action(
            &first,
            &serde_json::json!({"type": "session", "sessionId": s.session}),
            cx,
        )
    });
    visual.run_until_parked();
    assert!(visual.debug_bounds("mono-back-to-thread").is_some());
    handle
        .update(visual, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.open(&second, w, cx));
        })
        .unwrap();
    visual.run_until_parked();
    assert_eq!(route(&s, visual), None);
    assert!(
        s.manager
            .read_with(visual, |m, _| m.thread_ui.back_to_thread.is_none())
    );
}

fn draft_session(s: &Setup, mono: &str, slot: &str) -> Option<i64> {
    locked(&s.store)
        .unwrap()
        .setting(&format!("mono-draft-session:{mono}:{slot}"))
        .unwrap()
        .and_then(|text| text.parse().ok())
}

#[gpui::test]
fn draft_sessions_stay_hidden_and_go_with_a_deleted_mono(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    let draft = draft_session(&s, &mono, "main").expect("the composer made its draft");
    s.manager.read_with(visual, |m, _| {
        assert!(m.roster.hidden_sessions.contains(&draft));
        assert!(m.is_mono_session(draft), "the lists never show it");
    });
    s.manager.update(visual, |m, cx| m.remove_mono(&mono, cx));
    visual.run_until_parked();
    assert_eq!(
        draft_session(&s, &mono, "main"),
        None,
        "its setting is gone"
    );
    assert!(
        locked(&s.store)
            .unwrap()
            .mono_session(draft)
            .unwrap()
            .is_none(),
        "its session is gone"
    );
    s.manager.read_with(visual, |m, _| {
        assert!(!m.roster.hidden_sessions.contains(&draft));
    });
}

#[gpui::test]
fn a_draft_made_for_a_mono_deleted_meanwhile_is_not_left_behind(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let ids = |s: &Setup| -> std::collections::HashSet<i64> {
        locked(&s.store)
            .unwrap()
            .sessions()
            .unwrap()
            .into_iter()
            .map(|row| row.id)
            .collect()
    };
    let before = ids(&s);
    s.manager.update(cx, |m, cx| {
        m.ensure_draft(&mono, Slot::Floating, cx);
        m.remove_mono(&mono, cx);
    });
    cx.run_until_parked();
    assert_eq!(draft_session(&s, &mono, "floating"), None);
    let stray: Vec<i64> = ids(&s).difference(&before).copied().collect();
    assert!(stray.is_empty(), "a draft session was left: {stray:?}");
}

#[gpui::test]
fn the_list_keeps_its_scroll_position_when_rows_leave_the_newest_end(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let rows = seed_rows(&s, &mono, 30, |_, _| {});
    let channel = panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    s.manager.update(visual, |m, cx| {
        m.set_channel_rows_for_test(&mono, rows.clone(), cx)
    });
    visual.run_until_parked();
    channel.read_with(visual, |p, _| p.scroll_to_item_for_test(5));
    visual.run_until_parked();
    assert_eq!(channel.read_with(visual, |p, _| p.top_item_for_test()), 5);
    // The five newest threads no longer pass the filter.
    let fewer: Vec<MonoThread> = rows.into_iter().take(25).collect();
    s.manager.update(visual, |m, cx| {
        m.set_channel_rows_for_test(&mono, fewer, cx)
    });
    visual.run_until_parked();
    assert_eq!(
        channel.read_with(visual, |p, _| p.top_item_for_test()),
        5,
        "the list did not jump"
    );
}
