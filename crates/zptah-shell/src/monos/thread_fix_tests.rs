//! Review fixes of the Threads surface (PR 4): a page always gets its view, the walk stays on its
//! surface, no store read on an event, drafts per thread, a lost report keeps its run info and the
//! composer's choice never waits in the map. Nothing here waits on a clock.
use super::floating_tests::float_on;
use super::tests::Setup;
use super::thread_tests::{finish, make, nth, seed_rows};
use super::thread_ui_tests::{counts_loaded, cx_motion, reload, route, settled, started};
use super::*;
use crate::conversation::{MonoComposerMode, MonoDraftSubmitted};
use crate::monos::channel_ui::Surface;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::{
    ChatType,
    threads::{self as core_threads, MonoThread, RootBody, RunInfo, ThreadSource, ThreadStatus},
};

/// The turn of the only thread is over, and idle threads let go of their view from now on.
fn idle(s: &Setup, mono: &str, cx: &mut TestAppContext) {
    let (session, view) = nth(s, mono, 0, cx);
    finish(s, mono, session, &view, cx);
    s.manager.update(cx, |m, _| m.keep_idle_threads = false);
}

fn session_of(s: &Setup, thread: &str, cx: &mut TestAppContext) -> Option<i64> {
    cx.update(|cx| s.manager.read(cx).session_of_thread(thread))
}

/// The conversation the main window's thread page composes into.
fn main_composer(
    s: &Setup,
    visual: &mut VisualTestContext,
) -> Option<(Entity<Conversation>, MonoComposerMode)> {
    let page = s
        .manager
        .read_with(visual, |m, _| m.thread_ui.page.clone())?
        .1;
    page.read_with(visual, |p, cx| {
        let conversation = p.composer_conversation(cx)?;
        Some((conversation, p.composer_mode(cx)?))
    })
}

fn assert_thread_composer(
    s: &Setup,
    thread: &str,
    composer: Option<(Entity<Conversation>, MonoComposerMode)>,
    cx: &mut TestAppContext,
) {
    let session = session_of(s, thread, cx).expect("the thread view is loaded again");
    let view = s
        .manager
        .read_with(cx, |m, _| m.chats.get(&session).cloned())
        .expect("its conversation");
    let (conversation, mode) = composer.expect("a composer");
    assert_eq!(mode, MonoComposerMode::Thread, "never the shared draft");
    assert_eq!(conversation.entity_id(), view.entity_id());
}

#[gpui::test]
fn back_to_thread_loads_the_view_again_and_the_composer_is_the_threads_own(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx_motion(&mut VisualTestContext::from_window(s.window.into(), cx));
    let thread = started(&s, &mono, "ship it", cx);
    idle(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    s.manager.update(visual, |m, cx| {
        m.card_action(
            &mono,
            &serde_json::json!({"type": "session", "sessionId": s.session}),
            cx,
        )
    });
    visual.run_until_parked();
    assert_eq!(route(&s, visual), Some(Route::Session(s.session)));
    // The thread page is gone, so its idle view lets go (or is let go here when it did not yet).
    if let Some(session) = session_of(&s, &thread, visual) {
        s.manager
            .update(visual, |m, _| m.drop_thread_view_for_test(session));
    }
    assert_eq!(session_of(&s, &thread, visual), None);
    let back = super::thread_ui_tests::bounds_of(visual, "mono-back-to-thread");
    super::thread_ui_tests::click(visual, back);
    visual.run_until_parked();
    assert_eq!(route(&s, visual), Some(Route::Thread(thread.clone())));
    let composer = main_composer(&s, visual);
    assert_thread_composer(&s, &thread, composer, visual);
}

#[gpui::test]
fn a_floating_panel_made_on_an_unloaded_thread_loads_it(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ship it", cx);
    idle(&s, &mono, cx);
    let session = session_of(&s, &thread, cx).unwrap();
    s.manager.update(cx, |m, _| {
        m.drop_thread_view_for_test(session);
        m.thread_ui.remembered.insert(mono.clone(), thread.clone());
    });
    let floating = float_on(cx, &s.manager, &mono);
    let panel = &mut VisualTestContext::from_window(floating.into(), cx);
    panel.run_until_parked();
    panel.run_until_parked();
    let composer = floating
        .read_with(panel, |f, cx| {
            Some((f.page_composer_conversation(cx)?, f.page_composer_mode(cx)?))
        })
        .unwrap();
    assert_thread_composer(&s, &thread, composer, panel);
}

#[gpui::test]
fn a_thread_whose_load_fails_is_not_asked_again_by_every_draw(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    // A row that points at a session that does not exist.
    seed_rows(&s, &mono, 1, |_, t| t.session_id = Some(9_999_999));
    reload(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    s.manager
        .update(visual, |m, cx| m.show_thread("t0001", None, cx));
    for _ in 0..5 {
        visual.run_until_parked();
    }
    assert_eq!(session_of(&s, "t0001", visual), None);
    assert!(
        s.manager
            .read_with(visual, |m, _| m.thread_ui.view_asked.contains("t0001")),
        "asked once, not on every draw"
    );
}

#[gpui::test]
fn a_walk_from_the_floating_panel_past_the_loaded_page_stays_in_the_panel(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx.update(crate::shell::bind_keys);
    seed_rows(&s, &mono, 150, |_, _| {});
    reload(&s, &mono, cx);
    let floating = float_on(cx, &s.manager, &mono);
    // The oldest loaded thread: walking up leaves the loaded page.
    floating
        .update(cx, |f, _, cx| f.open_thread("t0051".into(), cx))
        .unwrap();
    cx.run_until_parked();
    let panel = &mut VisualTestContext::from_window(floating.into(), cx);
    panel.run_until_parked();
    floating
        .update(panel, |f, w, cx| f.focus_composer(w, cx))
        .unwrap();
    panel.simulate_keystrokes("secondary-shift-[");
    panel.run_until_parked();
    panel.run_until_parked();
    assert_eq!(
        floating
            .read_with(panel, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        Some("t0050".into())
    );
    assert_eq!(route(&s, panel), None, "the main window did not open it");
    assert_eq!(
        s.manager
            .read_with(panel, |m, _| m.pending_thread_route(&mono)),
        None
    );
}

#[gpui::test]
fn a_main_walk_for_a_mono_that_is_not_active_leaves_no_route_behind(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 150, |_, _| {});
    reload(&s, &mono, cx);
    let other = s.id.clone();
    s.manager.update(cx, |m, _| m.active = Some(other));
    let none = s
        .manager
        .update(cx, |m, cx| m.adjacent_thread(&mono, "t0051", -1, cx));
    assert_eq!(none, None);
    cx.run_until_parked();
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.pending_thread_route(&mono)),
        None,
        "nothing waits to fire when the Mono is opened later"
    );
    assert_eq!(route(&s, cx), None);
}

#[gpui::test]
fn the_thread_hotkeys_propagate_when_there_is_nothing_to_walk_to(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx.update(crate::shell::bind_keys);
    seed_rows(&s, &mono, 2, |_, _| {});
    reload(&s, &mono, cx);
    let channel = super::thread_ui_tests::panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    // No thread page is open: the channel has nothing to walk from, so the key goes on.
    let handled = channel.update(visual, |p, cx| p.walk_handled_for_test(1, cx));
    assert!(!handled, "the key must not be swallowed");
}

#[gpui::test]
fn opening_a_thread_does_not_read_the_store_on_the_event(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    // Rows in the store that no page, hit or channel holds in memory.
    seed_rows(&s, &mono, 3, |n, t| {
        if n == 2 {
            t.status = ThreadStatus::NeedsInput;
        }
    });
    counts_loaded(&s, cx);
    s.manager
        .update(cx, |m, cx| m.show_thread("t0002", None, cx));
    assert_eq!(
        s.manager.read_with(cx, |m, _| m.thread_row(&mono, "t0002")),
        None,
        "the row is read in the background, not inside the click"
    );
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.first_needs_input_thread(&mono)),
        None,
        "the in-memory lookup never reads the store (the dock click reads it in the background)"
    );
    cx.run_until_parked();
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.thread_row(&mono, "t0002").map(|r| r.id)),
        Some("t0002".to_owned())
    );
}

#[gpui::test]
fn a_dock_click_finds_a_loaded_thread_that_needs_input(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ask me", cx);
    let session = session_of(&s, &thread, cx).unwrap();
    s.manager.update(cx, |m, _| {
        m.threads.meta.get_mut(&session).unwrap().status = ThreadStatus::NeedsInput;
    });
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.first_needs_input_thread(&mono)),
        Some(thread)
    );
}

fn two_reports(s: &Setup, mono: &str, cx: &mut TestAppContext) -> (String, String) {
    let make = |cx: &mut TestAppContext, text: &str| {
        s.manager.update(cx, |m, cx| {
            m.create_report_thread_for_test(
                mono,
                ThreadSource::Habit,
                "Habit \u{b7} Review",
                RootBody {
                    text: text.into(),
                    ..Default::default()
                },
                cx,
            )
        })
    };
    let a = make(cx, "report a");
    let b = make(cx, "report b");
    cx.run_until_parked();
    (a, b)
}

#[gpui::test]
fn each_report_thread_keeps_its_own_reply_draft(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx_motion(&mut VisualTestContext::from_window(s.window.into(), cx));
    let (a, b) = two_reports(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    let type_text = |visual: &mut VisualTestContext, text: &str| {
        let (conversation, mode) = main_composer(&s, visual).expect("a draft composer");
        assert_eq!(mode, MonoComposerMode::ThreadDraft);
        let input = conversation.read_with(visual, |c, _| c.input.clone());
        input.update(visual, |i, cx| i.set_text(text.into(), cx));
    };
    let typed = |visual: &mut VisualTestContext| {
        let (conversation, _) = main_composer(&s, visual).expect("a draft composer");
        conversation.read_with(visual, |c, cx| c.input.read(cx).content.to_string())
    };
    s.manager
        .update(visual, |m, cx| m.show_thread(&a, None, cx));
    visual.run_until_parked();
    type_text(visual, "answer for a");
    s.manager
        .update(visual, |m, cx| m.show_thread(&b, None, cx));
    visual.run_until_parked();
    assert_eq!(typed(visual), "", "the text of a is not in b");
    type_text(visual, "answer for b");
    s.manager
        .update(visual, |m, cx| m.show_thread(&a, None, cx));
    visual.run_until_parked();
    assert_eq!(typed(visual), "answer for a");
    s.manager
        .update(visual, |m, cx| m.show_thread(&b, None, cx));
    visual.run_until_parked();
    assert_eq!(typed(visual), "answer for b");
}

#[gpui::test]
fn a_lost_report_comes_back_as_one_root_with_its_run_info_text_and_cards(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ship it", cx);
    let session = session_of(&s, &thread, cx).unwrap();
    // The thread's view is unloaded, so the report waits as held posts for it.
    s.manager
        .update(cx, |m, _| m.drop_thread_view_for_test(session));
    let run = RunInfo {
        started_ms: 1_000,
        finished_ms: 61_000,
        schedule: Some("every 8h".into()),
        run_number: None,
    };
    let (card_a, card_b) = (
        r#"{"kind":"card","id":"a"}"#.to_owned(),
        r#"{"kind":"card","id":"b"}"#.to_owned(),
    );
    s.manager.update(cx, |m, cx| {
        m.finish_run_root_for_test(
            &mono,
            &thread,
            RootBody {
                text: "Three PRs are open.".into(),
                run: Some(run.clone()),
                cards: vec![card_a.clone(), card_b.clone()],
                ..RootBody::default()
            },
            cx,
        )
    });
    let held = s
        .manager
        .read_with(cx, |m, _| m.roster.get(&mono).unwrap().held_posts.clone());
    assert_eq!(
        held.iter().filter(|p| p.run.is_some()).count(),
        1,
        "{held:?}"
    );
    // The thread is deleted before its view loads.
    {
        let db = locked(&s.store).unwrap();
        let conn = core_threads::open(&db).unwrap();
        core_threads::delete(&conn, &thread).unwrap();
    }
    cx.run_until_parked();
    let rows = {
        let db = locked(&s.store).unwrap();
        let conn = core_threads::open(&db).unwrap();
        core_threads::page(&conn, &mono, &Default::default(), None)
            .unwrap()
            .threads
    };
    let reports: Vec<&MonoThread> = rows.iter().filter(|r| r.root_body.is_some()).collect();
    assert_eq!(reports.len(), 1, "one root, not one per card: {reports:?}");
    let body = RootBody::parse(reports[0].root_body.as_deref().unwrap());
    assert_eq!(body.run, Some(run));
    assert_eq!(body.text, "Three PRs are open.");
    assert_eq!(body.cards, vec![card_a, card_b]);
}

#[gpui::test]
fn the_choice_of_a_reply_draft_does_not_wait_in_the_map_when_the_thread_is_loaded(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ship it", cx);
    assert!(session_of(&s, &thread, cx).is_some(), "already loaded");
    s.manager.update(cx, |m, cx| {
        m.submit_reply_draft(
            &mono,
            &thread,
            MonoDraftSubmitted {
                text: "more".into(),
                attachments: Vec::new(),
                harness: "codex".into(),
                model: Some("model-x".into()),
                effort: None,
                access: Default::default(),
                account: monocode_core::accounts::DEFAULT.into(),
            },
            cx,
        )
    });
    cx.run_until_parked();
    assert!(
        s.manager.read_with(cx, |m, _| m.threads.choices.is_empty()),
        "an early return of open_thread left the choice behind"
    );
    // The view is loading: its session is already decided, so a choice has nothing to make.
    let session = session_of(&s, &thread, cx).unwrap();
    s.manager.update(cx, |m, cx| {
        m.drop_thread_view_for_test(session);
        m.ensure_thread(&mono, &thread, cx);
        m.submit_reply_draft(
            &mono,
            &thread,
            MonoDraftSubmitted {
                text: "again".into(),
                attachments: Vec::new(),
                harness: "codex".into(),
                model: None,
                effort: None,
                access: Default::default(),
                account: monocode_core::accounts::DEFAULT.into(),
            },
            cx,
        )
    });
    assert!(s.manager.read_with(cx, |m, _| m.threads.choices.is_empty()));
    cx.run_until_parked();
    assert!(s.manager.read_with(cx, |m, _| m.threads.choices.is_empty()));
}

fn dock_click(s: &Setup, mono: &str, cx: &mut TestAppContext) {
    let opened = s.manager.update(cx, |m, cx| {
        m.open_floating_at(
            mono.to_owned(),
            Placement::Dock(DockPlacement {
                display: None,
                panel: crate::agent_dock::placement::Rect::new(560., 200., 384., 560.),
                start_hidden: true,
            }),
            cx,
        )
    });
    assert_eq!(opened, DockOpen::Placed);
}

#[gpui::test]
fn a_dock_click_opens_a_needs_input_thread_that_is_not_loaded(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    // After a restart: the rows are only in the store, nothing is loaded.
    seed_rows(&s, &mono, 4, |n, t| {
        if n == 2 {
            t.status = ThreadStatus::NeedsInput;
        }
    });
    counts_loaded(&s, cx);
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.first_needs_input_thread(&mono)),
        None
    );
    dock_click(&s, &mono, cx);
    cx.run_until_parked();
    let panel = cx.update(|cx| s.manager.read(cx).dock_panel.unwrap());
    assert_eq!(
        panel
            .read_with(cx, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        Some("t0002".into())
    );
}

#[gpui::test]
fn a_session_the_prefill_did_not_find_is_answered_without_reading_the_store(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 2, |n, t| t.session_id = Some(9000 + n as i64));
    s.manager.update(cx, |m, cx| m.prefill_thread_sessions(cx));
    cx.run_until_parked();
    let of = |cx: &mut TestAppContext, session: i64| {
        s.manager.read_with(cx, |m, _| m.thread_of_session(session))
    };
    assert_eq!(
        of(cx, 9002).map(|live| (live.mono, live.thread)),
        Some((mono.clone(), Some("t0002".to_owned()))),
        "the prefill holds it"
    );
    // A row written behind the manager's back is not read on the UI thread any more.
    {
        let db = locked(&s.store).unwrap();
        let conn = core_threads::open(&db).unwrap();
        let mut late = MonoThread::new(
            &mono,
            ThreadSource::You,
            "You",
            "late",
            ThreadStatus::Done,
            9,
        );
        late.id = "t0099".into();
        late.session_id = Some(9099);
        core_threads::insert(&conn, &late).unwrap();
    }
    assert!(of(cx, 9099).is_none(), "a lookup never locks the store");
}

#[gpui::test]
fn a_thread_view_unloaded_after_it_was_made_is_still_found_by_its_session(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "keep me", cx);
    let session = session_of(&s, &thread, cx).unwrap();
    s.manager
        .update(cx, |m, _| m.drop_thread_view_for_test(session));
    let found = s
        .manager
        .read_with(cx, |m, _| m.thread_of_session(session))
        .map(|live| live.thread);
    assert_eq!(found, Some(Some(thread)));
}

#[gpui::test]
fn a_walk_waits_only_for_the_request_that_started_it(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 150, |_, _| {});
    reload(&s, &mono, cx);
    let none = s.manager.update(cx, |m, cx| {
        m.adjacent_thread_from(&mono, "t0051", -1, Surface::Main, cx)
    });
    assert_eq!(none, None, "the older page is being read");
    let waits = |cx: &mut TestAppContext, thread: &str, delta: i64, surface: Surface| {
        s.manager.read_with(cx, |m, _| {
            m.walk_waits_for_page(&mono, thread, delta, surface)
        })
    };
    assert!(waits(cx, "t0051", -1, Surface::Main));
    assert!(
        !waits(cx, "t0051", -1, Surface::Floating),
        "another surface"
    );
    assert!(!waits(cx, "t0051", 1, Surface::Main), "another direction");
    assert!(!waits(cx, "t0060", -1, Surface::Main), "another thread");
    cx.run_until_parked();
}

#[gpui::test]
fn a_live_change_with_a_session_never_resets_the_search_list(cx: &mut TestAppContext) {
    use crate::monos::channel::search_runs;
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 150, |_, _| {});
    // A real thread with a session in the transcript cache: its text does not match.
    let thread = started(&s, &mono, "ask me", cx);
    reload(&s, &mono, cx);
    s.manager
        .update(cx, |m, cx| m.set_channel_search(&mono, "thread", cx));
    cx.run_until_parked();
    s.manager
        .update(cx, |m, cx| m.search_threads(&mono, "thread", Some(100), cx));
    cx.run_until_parked();
    let hits = |cx: &mut TestAppContext| {
        s.manager
            .read_with(cx, |m, _| m.channel_hits(&mono))
            .into_iter()
            .map(|h| h.thread.id)
            .collect::<Vec<_>>()
    };
    let before_hits = hits(cx);
    assert_eq!(before_hits.len(), 150, "two pages are loaded");
    let before = search_runs(&mono);
    for (status, activity) in [
        (ThreadStatus::Done, Some(10_000)),
        (ThreadStatus::Running, Some(10_001)),
        (ThreadStatus::Done, None),
    ] {
        s.manager.update(cx, |m, cx| {
            m.channel_live_for_test(&mono, &thread, status, activity, cx)
        });
        cx.run_until_parked();
    }
    assert_eq!(
        search_runs(&mono) - before,
        0,
        "the index pass of the thread does not search again"
    );
    assert_eq!(hits(cx), before_hits, "the loaded pages stay");
}

#[gpui::test]
fn a_hidden_panel_shown_again_loads_the_thread_view_that_was_let_go(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ship it", cx);
    idle(&s, &mono, cx);
    let floating = float_on(cx, &s.manager, &mono);
    floating
        .update(cx, |f, _, cx| f.open_thread(thread.clone(), cx))
        .unwrap();
    let panel = &mut VisualTestContext::from_window(floating.into(), cx);
    panel.run_until_parked();
    // The tray hides the panel (the window stays) and the idle thread lets go of its view.
    floating
        .update(panel, |f, _, _| f.hide_in_place_for_test())
        .unwrap();
    let session = session_of(&s, &thread, cx).unwrap();
    s.manager.update(cx, |m, _| {
        m.drop_thread_view_for_test(session);
        assert!(!m.keep_idle_threads);
    });
    assert_eq!(session_of(&s, &thread, cx), None);
    s.manager
        .update(cx, |m, cx| m.open_floating(mono.clone(), cx));
    cx.run_until_parked();
    panel.run_until_parked();
    assert!(
        floating
            .read_with(panel, |f, _| f.is_shown_for_test())
            .unwrap()
    );
    let composer = floating
        .read_with(panel, |f, cx| {
            Some((f.page_composer_conversation(cx)?, f.page_composer_mode(cx)?))
        })
        .unwrap();
    assert_thread_composer(&s, &thread, composer, panel);
}

/// Records which action ended each key press: a global `NextTab`/`PreviousTab` listener sees a key
/// that went on past every window handler, and a keystroke observer sees the action a handler
/// of the window (the workspace's tab keys in the main window) stopped it at. Call it instead of
/// binding the app keys: it binds the tab keys in the context of the thread keys first, then the
/// app keys, so the thread keys win and the tab keys run only when a thread handler lets the
/// key go on (the window of a test has no `Workspace` context).
fn record_key_actions(cx: &mut TestAppContext) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
    let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    let context = Some(zptah_monos::monos::channel_ui::KEY_CONTEXT);
    let (next, previous, observed) = (seen.clone(), seen.clone(), seen.clone());
    cx.update(|cx| {
        cx.bind_keys([
            gpui::KeyBinding::new(
                &format!("{modifier}-shift-]"),
                crate::shell::NextTab,
                context,
            ),
            gpui::KeyBinding::new(
                &format!("{modifier}-shift-["),
                crate::shell::PreviousTab,
                context,
            ),
        ]);
        crate::shell::bind_keys(cx);
        cx.on_action(move |_: &crate::shell::NextTab, _| next.borrow_mut().push("NextTab".into()));
        cx.on_action(move |_: &crate::shell::PreviousTab, _| {
            previous.borrow_mut().push("PreviousTab".into())
        });
        cx.observe_keystrokes(move |event, _, _| {
            if let Some(action) = &event.action {
                observed.borrow_mut().push(action.name().to_owned());
            }
        })
        .detach();
    });
    seen
}

/// The tab action a key press reached, and no thread action: `name` is `NextTab` or `PreviousTab`.
fn assert_went_on(seen: &std::cell::RefCell<Vec<String>>, name: &str) {
    let log = seen.borrow();
    assert!(
        log.iter().any(|action| action.ends_with(name)),
        "the key did not reach {name}: {log:?}"
    );
    assert!(
        !log.iter().any(|action| action.contains("Thread")),
        "a thread action ended the key: {log:?}"
    );
}

#[gpui::test]
fn the_thread_page_hotkeys_go_on_to_the_tab_keys_when_there_is_no_neighbour(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let seen = record_key_actions(cx);
    seed_rows(&s, &mono, 1, |_, _| {});
    reload(&s, &mono, cx);
    counts_loaded(&s, cx);
    super::thread_ui_tests::panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    s.manager
        .update(visual, |m, cx| m.show_thread("t0001", None, cx));
    visual.run_until_parked();
    let page = s
        .manager
        .read_with(visual, |m, _| m.thread_ui.page.clone().unwrap().1);
    visual.update(|window, cx| page.update(cx, |p, cx| p.focus_composer(window, cx)));
    visual.simulate_keystrokes("secondary-shift-]");
    visual.run_until_parked();
    assert_went_on(&seen, "NextTab");
    seen.borrow_mut().clear();
    visual.simulate_keystrokes("secondary-shift-[");
    visual.run_until_parked();
    assert_went_on(&seen, "PreviousTab");
}

#[gpui::test]
fn the_floating_panel_hotkeys_go_on_to_the_tab_keys_when_there_is_nothing_to_walk_to(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let seen = record_key_actions(cx);
    seed_rows(&s, &mono, 1, |_, _| {});
    reload(&s, &mono, cx);
    let floating = float_on(cx, &s.manager, &mono);
    let panel = &mut VisualTestContext::from_window(floating.into(), cx);
    panel.run_until_parked();
    // The channel is shown (no thread open): the panel has nothing to walk from.
    floating
        .update(panel, |f, w, cx| f.focus_composer(w, cx))
        .unwrap();
    panel.simulate_keystrokes("secondary-shift-]");
    assert_went_on(&seen, "NextTab");
    seen.borrow_mut().clear();
    // A thread that is alone in the list: nothing to walk to either.
    floating
        .update(panel, |f, _, cx| f.open_thread("t0001".into(), cx))
        .unwrap();
    panel.run_until_parked();
    floating
        .update(panel, |f, w, cx| f.focus_composer(w, cx))
        .unwrap();
    panel.simulate_keystrokes("secondary-shift-[");
    assert_went_on(&seen, "PreviousTab");
    assert_eq!(
        floating
            .read_with(panel, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        Some("t0001".into())
    );
}

#[gpui::test]
fn a_new_thread_during_a_search_keeps_the_pages_the_user_loaded(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 150, |_, _| {});
    reload(&s, &mono, cx);
    s.manager
        .update(cx, |m, cx| m.set_channel_search(&mono, "thread", cx));
    cx.run_until_parked();
    s.manager
        .update(cx, |m, cx| m.search_threads(&mono, "thread", Some(100), cx));
    cx.run_until_parked();
    let hits = |cx: &mut TestAppContext| {
        s.manager
            .read_with(cx, |m, _| m.channel_hits(&mono))
            .into_iter()
            .map(|h| h.thread.id)
            .collect::<Vec<_>>()
    };
    let before = hits(cx);
    assert_eq!(before.len(), 150, "two pages are loaded");
    let mut row = MonoThread::new(
        &mono,
        ThreadSource::You,
        "You",
        "thread",
        ThreadStatus::Done,
        9_999,
    );
    row.id = "t9999".into();
    {
        let db = locked(&s.store).unwrap();
        let conn = core_threads::open(&db).unwrap();
        core_threads::insert(&conn, &row).unwrap();
    }
    s.manager
        .update(cx, |m, cx| m.channel_insert_for_test(&row, cx));
    cx.run_until_parked();
    let after = hits(cx);
    assert_eq!(after.len(), 151, "the new thread joins, nothing is dropped");
    assert!(after.contains(&"t9999".to_owned()));
    for id in &before {
        assert!(after.contains(id), "{id} is still loaded");
    }
    let mut unique = after.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), after.len(), "no thread twice");
}

#[gpui::test]
fn a_dock_click_prefers_the_newest_waiting_thread_that_is_loaded(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let older = started(&s, &mono, "first question", cx);
    let newer = started(&s, &mono, "second question", cx);
    for thread in [&older, &newer] {
        let session = session_of(&s, thread, cx).unwrap();
        s.manager.update(cx, |m, _| {
            m.threads.meta.get_mut(&session).unwrap().status = ThreadStatus::NeedsInput;
        });
    }
    // The channel holds the rows (and so their activity) as the store has them.
    let activity = |s: &Setup, thread: &str, at: u64, cx: &mut TestAppContext| {
        {
            let db = locked(&s.store).unwrap();
            let conn = core_threads::open(&db).unwrap();
            conn.execute_batch(&format!(
                "UPDATE mono_threads SET last_activity_at={at}, status='done' WHERE id='{thread}'"
            ))
            .unwrap();
        }
        reload(s, &mono, cx);
    };
    // The thread of the lower session is the one with the older activity.
    activity(&s, &older, 100, cx);
    activity(&s, &newer, 500, cx);
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.first_needs_input_thread(&mono)),
        Some(newer.clone())
    );
    // The activity decides, not the session number.
    activity(&s, &older, 900, cx);
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.first_needs_input_thread(&mono)),
        Some(older)
    );
}

fn seed_waiting(s: &Setup, mono: &str, cx: &mut TestAppContext) {
    seed_rows(s, mono, 4, |n, t| {
        if n == 2 {
            t.status = ThreadStatus::NeedsInput;
        }
    });
    counts_loaded(s, cx);
}

#[gpui::test]
fn the_read_of_a_dock_click_does_not_move_a_shown_panel_the_user_moved(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_waiting(&s, &mono, cx);
    // A panel of the Mono is shown (on its channel) when the dock click starts the read.
    let floating = float_on(cx, &s.manager, &mono);
    s.manager.update(cx, |m, cx| {
        m.open_floating_at(
            mono.clone(),
            Placement::Dock(DockPlacement {
                display: None,
                panel: crate::agent_dock::placement::Rect::new(560., 200., 384., 560.),
                start_hidden: true,
            }),
            cx,
        )
    });
    floating
        .update(cx, |f, _, cx| f.open_thread("t0003".into(), cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        floating
            .read_with(cx, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        Some("t0003".into())
    );
}

#[gpui::test]
fn the_read_of_a_dock_click_leaves_what_a_hidden_panel_remembers_when_the_user_moved(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_waiting(&s, &mono, cx);
    dock_click(&s, &mono, cx);
    let panel = cx.update(|cx| s.manager.read(cx).dock_panel.unwrap());
    // The panel is hidden (the dock opens it hidden) and the user picks another thread.
    panel
        .update(cx, |f, _, cx| f.open_thread("t0003".into(), cx))
        .unwrap();
    panel
        .update(cx, |f, _, _| f.hide_in_place_for_test())
        .unwrap();
    cx.run_until_parked();
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.thread_ui.remembered.get(&mono).cloned()),
        Some("t0003".to_owned()),
        "the waiting thread is not remembered over the user's choice"
    );
    assert_eq!(
        panel
            .read_with(cx, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        Some("t0003".into())
    );
}

#[gpui::test]
fn a_dock_click_on_another_mono_opens_its_waiting_thread_that_is_only_in_the_store(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let other = super::thread_tests::add_mono(&s, "Other", ChatType::Threads, cx);
    // The dock panel shows a thread of the first Mono.
    let first = started(&s, &mono, "ship it", cx);
    dock_click(&s, &mono, cx);
    cx.run_until_parked();
    let panel = cx.update(|cx| s.manager.read(cx).dock_panel.unwrap());
    panel
        .update(cx, |f, _, cx| f.open_thread(first.clone(), cx))
        .unwrap();
    // After a restart the waiting thread of the other Mono is only in the store.
    seed_rows(&s, &other, 4, |n, t| {
        t.id = format!("o{n:04}");
        if n == 2 {
            t.status = ThreadStatus::NeedsInput;
        }
    });
    counts_loaded(&s, cx);
    dock_click(&s, &other, cx);
    cx.run_until_parked();
    // The Mono switch and the thread the dock opens are the app's own moves: the read of the
    // store does not mistake them for the user's.
    let shown = panel
        .read_with(cx, |f, _| {
            (f.selected.clone(), f.shown_thread().map(str::to_owned))
        })
        .unwrap();
    assert_eq!(shown, (other.clone(), Some("o0002".to_owned())));
    assert_eq!(
        s.manager
            .read_with(cx, |m, _| m.thread_ui.remembered.get(&other).cloned()),
        Some("o0002".to_owned())
    );
}

/// Which of the two reads that are in flight at once ends first.
#[derive(Clone, Copy)]
enum Ends {
    /// The page the walk waits for, then the store read of the thread that needs input.
    PageFirst,
    /// The store read first, then the page.
    StoreReadFirst,
}

/// A walk of the user waits for an older page while a dock click reads the thread that needs
/// input from the store. Each read is held and released by hand, so the order does not depend on
/// the scheduler. The walk is the user's move: the panel ends on the thread it walked to.
fn walk_and_store_read(ends: Ends, cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    // The loaded page holds t0051 to t0150; the waiting thread is older and only in the store.
    seed_rows(&s, &mono, 150, |n, t| {
        if n == 10 {
            t.status = ThreadStatus::NeedsInput;
        }
    });
    reload(&s, &mono, cx);
    counts_loaded(&s, cx);
    dock_click(&s, &mono, cx);
    cx.run_until_parked();
    let panel = cx.update(|cx| s.manager.read(cx).dock_panel.unwrap());
    // The user is on the oldest loaded thread and walks up: the older page is read first.
    panel
        .update(cx, |f, _, cx| f.open_thread("t0051".into(), cx))
        .unwrap();
    let page = s.manager.update(cx, |m, _| m.hold_page_read_for_test());
    let waits = s.manager.update(cx, |m, cx| {
        m.adjacent_thread_from(&mono, "t0051", -1, Surface::Floating, cx)
    });
    assert_eq!(waits, None, "the older page is being read");
    // A dock click starts the read of the waiting thread while the walk is still waiting.
    let store_read = s
        .manager
        .update(cx, |m, _| m.hold_needs_input_read_for_test());
    dock_click(&s, &mono, cx);
    cx.run_until_parked();
    assert!(
        s.manager
            .read_with(cx, |m, _| m.thread_ui.gates.needs_input.is_none()),
        "the dock click started the read of the waiting thread"
    );
    let shown = |cx: &mut TestAppContext| {
        panel
            .read_with(cx, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap()
    };
    assert_eq!(shown(cx), Some("t0051".into()), "both reads are still held");
    let (first, second) = match ends {
        Ends::PageFirst => (page, store_read),
        Ends::StoreReadFirst => (store_read, page),
    };
    first.release();
    cx.run_until_parked();
    second.release();
    cx.run_until_parked();
    assert_eq!(
        shown(cx),
        Some("t0050".into()),
        "the walk of the user is not undone by the read"
    );
}

#[gpui::test]
fn a_walk_that_waited_for_a_page_keeps_its_panel_when_the_page_ends_first(cx: &mut TestAppContext) {
    walk_and_store_read(Ends::PageFirst, cx);
}

#[gpui::test]
fn a_walk_that_waited_for_a_page_keeps_its_panel_when_the_store_read_ends_first(
    cx: &mut TestAppContext,
) {
    walk_and_store_read(Ends::StoreReadFirst, cx);
}

#[gpui::test]
fn lost_reports_come_back_as_one_root_each_with_their_own_run_info(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ship it", cx);
    let session = session_of(&s, &thread, cx).unwrap();
    s.manager
        .update(cx, |m, _| m.drop_thread_view_for_test(session));
    let run = |at: u64, schedule: &str| RunInfo {
        started_ms: at,
        finished_ms: at + 60_000,
        schedule: Some(schedule.into()),
        run_number: None,
    };
    let (run_a, run_b) = (run(1_000, "every 8h"), run(900_000, "daily"));
    for (text, run_info) in [("first report", &run_a), ("second report", &run_b)] {
        s.manager.update(cx, |m, cx| {
            m.finish_run_root_for_test(
                &mono,
                &thread,
                RootBody {
                    text: text.into(),
                    run: Some(run_info.clone()),
                    cards: Vec::new(),
                    ..RootBody::default()
                },
                cx,
            )
        });
    }
    {
        let db = locked(&s.store).unwrap();
        let conn = core_threads::open(&db).unwrap();
        core_threads::delete(&conn, &thread).unwrap();
    }
    cx.run_until_parked();
    let rows = {
        let db = locked(&s.store).unwrap();
        let conn = core_threads::open(&db).unwrap();
        core_threads::page(&conn, &mono, &Default::default(), None)
            .unwrap()
            .threads
    };
    let mut reports: Vec<RootBody> = rows
        .iter()
        .filter_map(|r| r.root_body.as_deref())
        .map(RootBody::parse)
        .collect();
    reports.sort_by_key(|body| body.run.as_ref().map(|r| r.started_ms));
    assert_eq!(reports.len(), 2, "{reports:?}");
    assert_eq!(
        (reports[0].text.as_str(), reports[0].run.clone()),
        ("first report", Some(run_a))
    );
    assert_eq!(
        (reports[1].text.as_str(), reports[1].run.clone()),
        ("second report", Some(run_b))
    );
}
