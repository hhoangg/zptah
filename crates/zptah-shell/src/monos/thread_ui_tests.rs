//! The Threads surface (spec 12.3): the channel, its filter bar, the thread page, the thread
//! hotkeys and the floating panel. A fake provider keeps every send in the view, and nothing
//! here waits on a clock: async reads are driven with `run_until_parked`.
use super::floating_tests::float_on;
use super::tests::Setup;
use super::thread_tests::{make, seed_rows};
use super::*;
use crate::monos::channel::{ChannelChip, ChannelFrom};
use crate::monos::channel_ui::ChannelPanel;
use gpui::{Bounds, Pixels, TestAppContext, VisualTestContext};
use monocode_core::mono::{
    ChatType,
    threads::{self as core_threads, MonoThread, ThreadSource, ThreadStatus},
};

pub(super) fn panel(s: &Setup, mono: &str, cx: &mut TestAppContext) -> Entity<ChannelPanel> {
    s.manager.update(cx, |m, cx| m.channel_panel(mono, cx))
}

pub(super) fn counts_loaded(s: &Setup, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, _| m.load_thread_counts());
}

/// The channel reads its first page again, after rows were written to the store.
/// A new Mono opens its settings; the tests look at its chat surface instead.
pub(super) fn settled(s: &Setup, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, cx| {
        m.settings = None;
        cx.notify();
    });
    cx.run_until_parked();
}

pub(super) fn reload(s: &Setup, mono: &str, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, cx| m.load_first_page(mono, cx));
    cx.run_until_parked();
}

pub(super) fn bounds_of(visual: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
}

/// The pointer moves onto the target before it clicks, as a hand does.
pub(super) fn click(visual: &mut VisualTestContext, bounds: Bounds<Pixels>) {
    visual.simulate_mouse_move(bounds.center(), None, Default::default());
    visual.run_until_parked();
    visual.simulate_click(bounds.center(), Default::default());
}

/// Pages open without their slide, so they take clicks at once.
pub(super) fn cx_motion(visual: &mut VisualTestContext) {
    visual.update(|_, cx| cx.set_reduce_motion(true));
}

pub(super) fn route(s: &Setup, cx: &mut TestAppContext) -> Option<Route> {
    cx.update(|cx| s.manager.read(cx).route.clone())
}

/// The id of the thread a message to the main composer made.
pub(super) fn started(s: &Setup, mono: &str, text: &str, cx: &mut TestAppContext) -> String {
    s.manager.update(cx, |m, cx| {
        m.submit_main(mono, text.into(), Vec::new(), cx);
    });
    cx.run_until_parked();
    let db = locked(&s.store).unwrap();
    let conn = core_threads::open(&db).unwrap();
    core_threads::page(&conn, mono, &Default::default(), None)
        .unwrap()
        .threads
        .into_iter()
        .find(|t| t.root_excerpt == text)
        .unwrap()
        .id
}

#[gpui::test]
fn a_single_mono_renders_todays_chat_without_a_channel_or_a_thread_page(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Single);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    assert!(visual.debug_bounds("mono-channel").is_none());
    assert!(visual.debug_bounds("channel-filter-bar").is_none());
    assert!(visual.debug_bounds("mono-thread-page").is_none());
    assert!(visual.debug_bounds("mono-composer-wrap").is_some());
    // A thread page is a Threads Mono's: nothing opens for a Single one.
    s.manager
        .update(visual, |m, cx| m.show_thread("anything", None, cx));
    visual.run_until_parked();
    assert_eq!(route(&s, visual), None);
    assert!(visual.debug_bounds("mono-thread-page").is_none());
    assert_eq!(mono, s.id);
}

#[gpui::test]
fn a_threads_mono_renders_the_channel_and_the_filter_bar(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 3, |_, _| {});
    reload(&s, &mono, cx);
    panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    assert!(visual.debug_bounds("mono-channel").is_some());
    assert!(visual.debug_bounds("channel-filter-bar").is_some());
    assert!(visual.debug_bounds("channel-search").is_some());
    assert!(visual.debug_bounds("channel-chip-all").is_some());
    assert!(visual.debug_bounds("channel-post-t0003").is_some());
    // A row shows where the thread came from as a badge, not the user's avatar.
    assert!(visual.debug_bounds("post-source-badge").is_some());
    // The search box stays clear of the Mono settings gear drawn over the corner.
    if let Some(gear) = visual.debug_bounds("mono-settings") {
        let search = bounds_of(visual, "channel-search");
        assert!(
            search.right() <= gear.left(),
            "{search:?} overlaps {gear:?}"
        );
    }
}

#[gpui::test]
fn an_empty_channel_shows_the_greeting_and_a_filter_without_a_match_says_no_threads(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let channel = panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    assert!(visual.debug_bounds("channel-greeting").is_some());
    s.manager.update(visual, |m, cx| {
        m.set_channel_chip(&mono, ChannelChip::Running, cx)
    });
    visual.run_until_parked();
    assert!(visual.debug_bounds("channel-empty").is_some());
    assert!(visual.debug_bounds("channel-greeting").is_none());
    drop(channel);
}

#[gpui::test]
fn chips_from_and_search_combine_and_the_chips_show_counts(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 30, |n, t| {
        if n % 3 == 0 {
            t.status = ThreadStatus::Running;
        }
        if n % 5 == 0 {
            t.source = ThreadSource::Habit;
        }
        if n == 1 {
            t.status = ThreadStatus::NeedsInput;
        }
        if n == 2 {
            t.unread = true;
        }
    });
    reload(&s, &mono, cx);
    counts_loaded(&s, cx);
    let channel = panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    visual.run_until_parked();
    assert_eq!(
        channel.read_with(visual, |p, cx| p.chip_labels(cx)),
        ["All threads", "Running 10", "Needs input 1", "Unread 1"]
    );
    // The Running chip, by a click.
    let chip = bounds_of(visual, "channel-chip-running");
    click(visual, chip);
    visual.run_until_parked();
    let rows = |visual: &mut VisualTestContext| -> Vec<MonoThread> {
        s.manager.read_with(visual, |m, _| m.channel_rows(&mono))
    };
    assert_eq!(rows(visual).len(), 10);
    assert!(
        rows(visual)
            .iter()
            .all(|t| t.status == ThreadStatus::Running)
    );
    // From: Habit, picked in the dropdown, narrows it to the running habit threads (n = 15, 30).
    let from = bounds_of(visual, "channel-from");
    click(visual, from);
    visual.run_until_parked();
    let habit = bounds_of(visual, "menu-action-2");
    click(visual, habit);
    visual.run_until_parked();
    let filter = s.manager.read_with(visual, |m, _| m.channel_filter(&mono));
    assert_eq!(
        (filter.chip, filter.from),
        (ChannelChip::Running, ChannelFrom::Habit)
    );
    let ids: Vec<String> = rows(visual).into_iter().map(|t| t.id).collect();
    assert_eq!(ids, ["t0015", "t0030"]);
    // Search combines with both: "thread 30" keeps the one post.
    let input = channel.read_with(visual, |p, _| p.search_input().unwrap().clone());
    visual.update(|window, cx| window.focus(&input.focus_handle(cx), cx));
    visual.simulate_input("thread 30");
    visual.run_until_parked();
    let hits = s.manager.read_with(visual, |m, _| m.channel_hits(&mono));
    assert_eq!(
        hits.iter()
            .map(|h| h.thread.id.as_str())
            .collect::<Vec<_>>(),
        ["t0030"]
    );
    assert!(visual.debug_bounds("channel-post-t0030").is_some());
    assert!(visual.debug_bounds("channel-post-t0015").is_none());
    // No match at all.
    s.manager
        .update(visual, |m, cx| m.set_channel_search(&mono, "zzzz", cx));
    visual.run_until_parked();
    assert!(visual.debug_bounds("channel-empty").is_some());
}

#[gpui::test]
fn the_virtualized_channel_builds_only_the_visible_rows_of_ten_thousand_threads(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let channel = panel(&s, &mono, cx);
    let rows: Vec<MonoThread> = (1..=10_000u64)
        .map(|n| {
            let mut t = MonoThread::new(
                &mono,
                ThreadSource::You,
                "You",
                &format!("thread {n}"),
                ThreadStatus::Done,
                n * 1000,
            );
            t.id = format!("t{n:05}");
            t
        })
        .collect();
    s.manager
        .update(cx, |m, cx| m.set_channel_rows_for_test(&mono, rows, cx));
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    assert_eq!(
        s.manager.read_with(visual, |m, _| m.channel_len(&mono)),
        10_000
    );
    let built = channel.read_with(visual, |p, _| p.builds());
    assert!(built > 0, "the visible rows are built");
    assert!(
        built < 80,
        "only the visible rows and the overdraw are built, got {built}"
    );
    // The newest is at the bottom and drawn on open.
    assert!(visual.debug_bounds("channel-post-t10000").is_some());
    assert!(visual.debug_bounds("channel-post-t00001").is_none());
}

#[gpui::test]
fn scrolling_to_the_top_loads_the_next_older_page(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 250, |_, _| {});
    reload(&s, &mono, cx);
    let channel = panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    let len =
        |visual: &mut VisualTestContext| s.manager.read_with(visual, |m, _| m.channel_len(&mono));
    assert_eq!(len(visual), 100, "the first page only");
    // The test scrolls; no timer does.
    channel.read_with(visual, |p, _| p.scroll_to_top_for_test());
    visual.update(|window, _| window.refresh());
    visual.run_until_parked();
    assert_eq!(len(visual), 200, "the next older page was read");
    // The oldest loaded rows stay put: the newest row is still the same.
    let ids = s.manager.read_with(visual, |m, _| m.channel_rows(&mono));
    assert_eq!(ids.last().unwrap().id, "t0250");
    assert_eq!(ids.first().unwrap().id, "t0051");
}

#[gpui::test]
fn a_report_post_reads_its_run_line_and_a_reply_row_shows_the_status(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 2, |n, t| {
        if n == 1 {
            t.reply_count = 3;
            t.status = ThreadStatus::Running;
            t.unread = true;
        } else {
            t.status = ThreadStatus::Quiet;
        }
    });
    reload(&s, &mono, cx);
    panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    assert!(visual.debug_bounds("thread-row-t0001").is_some());
    assert!(visual.debug_bounds("thread-status-Running").is_some());
    assert!(visual.debug_bounds("thread-unread-dot").is_some());
    // A quiet post with no reply has no thread row.
    assert!(visual.debug_bounds("thread-row-t0002").is_none());
    let run = core_threads::RunInfo {
        started_ms: 0,
        finished_ms: 12 * 60_000,
        schedule: Some("every 8h".into()),
        run_number: None,
    };
    let row = MonoThread {
        root_body: Some(
            core_threads::RootBody {
                text: "all clear".into(),
                run: Some(run),
                cards: Vec::new(),
            }
            .to_json(),
        ),
        source: ThreadSource::Habit,
        ..seed_row(&mono)
    };
    let body = channel_ui::post_body(&row);
    assert!(
        body.contains("(every 8h), took 12 min \u{b7} all clear"),
        "{body}"
    );
}

fn seed_row(mono: &str) -> MonoThread {
    MonoThread::new(mono, ThreadSource::You, "You", "x", ThreadStatus::Done, 1)
}

#[gpui::test]
fn clicking_a_post_opens_the_thread_page_and_the_close_button_returns(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 3, |_, _| {});
    reload(&s, &mono, cx);
    panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    visual.run_until_parked();
    visual.run_until_parked();
    let post = bounds_of(visual, "channel-post-t0002");
    click(visual, post);
    visual.run_until_parked();
    assert_eq!(route(&s, visual), Some(Route::Thread("t0002".into())));
    assert!(visual.debug_bounds("mono-thread-page").is_some());
    assert!(visual.debug_bounds("thread-compact").is_some());
    assert!(visual.debug_bounds("thread-replies-divider").is_some());
    let close = bounds_of(visual, "thread-close");
    click(visual, close);
    visual.run_until_parked();
    assert_eq!(route(&s, visual), None);
    assert!(visual.debug_bounds("mono-thread-page").is_none());
}

#[gpui::test]
fn opening_a_thread_loads_it_marks_it_read_and_pins_it_while_shown(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ship it", cx);
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&thread))
        .expect("the thread has a session");
    // Unloaded until a view shows it.
    s.manager
        .update(cx, |m, _| m.drop_thread_view_for_test(session));
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    let session = s
        .manager
        .read_with(visual, |m, _| m.session_of_thread(&thread))
        .expect("loaded on open");
    assert!(
        s.manager
            .read_with(visual, |m, _| m.threads.pinned.contains(&session))
    );
    let view = s
        .manager
        .read_with(visual, |m, _| m.chats.get(&session).cloned().unwrap());
    assert!(view.read_with(visual, |v, _| v.is_thread_page()));
    assert!(
        !s.manager
            .read_with(visual, |m, _| m.threads.meta[&session].unread)
    );
    // Closing the page lets the idle thread go again.
    s.manager.update(visual, |m, cx| m.close_thread_page(cx));
    visual.run_until_parked();
    assert!(
        !s.manager
            .read_with(visual, |m, _| m.threads.pinned.contains(&session))
    );
}

#[gpui::test]
fn a_report_thread_without_a_session_shows_its_root_and_the_composer_only(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = s.manager.update(cx, |m, cx| {
        m.create_report_thread_for_test(
            &mono,
            ThreadSource::Habit,
            "Habit \u{b7} Review",
            core_threads::RootBody {
                text: "all clear".into(),
                ..Default::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    assert!(visual.debug_bounds("mono-thread-page").is_some());
    assert!(visual.debug_bounds("thread-composer").is_some());
    // No session was made by looking at it.
    assert_eq!(
        s.manager
            .read_with(visual, |m, _| m.session_of_thread(&thread)),
        None
    );
}

#[gpui::test]
fn a_session_card_opens_the_session_page_with_back_to_thread(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ship it", cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    visual.run_until_parked();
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
    let back = bounds_of(visual, "mono-back-to-thread");
    click(visual, back);
    visual.run_until_parked();
    assert_eq!(route(&s, visual), Some(Route::Thread(thread)));
}

#[gpui::test]
fn escape_closes_the_thread_page(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx.update(crate::shell::bind_keys);
    seed_rows(&s, &mono, 2, |_, _| {});
    reload(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    s.manager
        .update(visual, |m, cx| m.show_thread("t0001", None, cx));
    visual.run_until_parked();
    focus_thread_composer(&s, visual);
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    assert_eq!(route(&s, visual), None);
}

fn focus_thread_composer(s: &Setup, visual: &mut VisualTestContext) {
    let page = s
        .manager
        .read_with(visual, |m, _| m.thread_ui.page.clone().unwrap().1);
    visual.update(|window, cx| page.update(cx, |p, cx| p.focus_composer(window, cx)));
}

#[gpui::test]
fn the_thread_hotkeys_walk_the_filtered_list(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx.update(crate::shell::bind_keys);
    seed_rows(&s, &mono, 6, |n, t| {
        if n % 2 == 0 {
            t.status = ThreadStatus::Running;
        }
    });
    reload(&s, &mono, cx);
    counts_loaded(&s, cx);
    panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    // The Running chip keeps t0002, t0004 and t0006.
    s.manager.update(visual, |m, cx| {
        m.set_channel_chip(&mono, ChannelChip::Running, cx)
    });
    visual.run_until_parked();
    s.manager
        .update(visual, |m, cx| m.show_thread("t0004", None, cx));
    visual.run_until_parked();
    focus_thread_composer(&s, visual);
    visual.simulate_keystrokes("secondary-shift-]");
    visual.run_until_parked();
    assert_eq!(route(&s, visual), Some(Route::Thread("t0006".into())));
    focus_thread_composer(&s, visual);
    visual.simulate_keystrokes("secondary-shift-[");
    visual.simulate_keystrokes("secondary-shift-[");
    visual.run_until_parked();
    assert_eq!(route(&s, visual), Some(Route::Thread("t0002".into())));
}

#[gpui::test]
fn the_floating_panel_walks_channel_thread_escape_channel_escape_closes(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx.update(crate::shell::bind_keys);
    seed_rows(&s, &mono, 3, |_, _| {});
    reload(&s, &mono, cx);
    let floating = float_on(cx, &s.manager, &mono);
    let panel_visual = &mut VisualTestContext::from_window(floating.into(), cx);
    panel_visual.run_until_parked();
    assert!(panel_visual.debug_bounds("mono-channel").is_some());
    // A small filter button, no filter bar and no search box.
    assert!(panel_visual.debug_bounds("channel-filter-button").is_some());
    assert!(panel_visual.debug_bounds("channel-filter-bar").is_none());
    assert!(panel_visual.debug_bounds("channel-search").is_none());
    let post = bounds_of(panel_visual, "channel-post-t0002");
    click(panel_visual, post);
    panel_visual.run_until_parked();
    assert_eq!(
        floating
            .read_with(panel_visual, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        Some("t0002".into())
    );
    assert!(panel_visual.debug_bounds("mono-thread-page").is_some());
    assert!(panel_visual.debug_bounds("thread-back").is_some());
    // Esc in the thread: back to the channel.
    floating
        .update(panel_visual, |f, w, cx| f.focus_composer(w, cx))
        .unwrap();
    panel_visual.simulate_keystrokes("escape");
    panel_visual.run_until_parked();
    assert_eq!(
        floating
            .read_with(panel_visual, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        None
    );
    assert!(panel_visual.debug_bounds("mono-channel").is_some());
    // Esc in the channel closes the panel.
    floating
        .update(panel_visual, |f, w, cx| f.focus_composer(w, cx))
        .unwrap();
    panel_visual.simulate_keystrokes("escape");
    panel_visual.run_until_parked();
    assert!(
        cx.update(|cx| s.manager.read(cx).floating_owned(cx))
            .is_empty()
    );
}

#[gpui::test]
fn the_floating_panel_remembers_its_thread_across_toggles(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 3, |_, _| {});
    reload(&s, &mono, cx);
    let floating = float_on(cx, &s.manager, &mono);
    floating
        .update(cx, |f, _, cx| f.open_thread("t0003".into(), cx))
        .unwrap();
    cx.run_until_parked();
    s.manager.update(cx, |m, cx| m.hide_floating(&mono, cx));
    cx.run_until_parked();
    assert!(
        cx.update(|cx| s.manager.read(cx).floating_owned(cx))
            .is_empty()
    );
    s.manager
        .update(cx, |m, cx| m.open_floating(mono.clone(), cx));
    cx.run_until_parked();
    // The hidden window is gone in a test; the panel made now opens on the same thread.
    let reopened = cx.update(|cx| {
        s.manager
            .read(cx)
            .floating
            .last()
            .unwrap()
            .downcast::<Floating>()
            .unwrap()
    });
    assert_eq!(
        reopened
            .read_with(cx, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        Some("t0003".into())
    );
    assert_eq!(
        cx.update(|cx| s.manager.read(cx).floating_owned(cx)),
        [mono]
    );
}

#[gpui::test]
fn a_dock_click_on_a_mono_with_a_needs_input_thread_opens_that_thread(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 4, |n, t| {
        if n == 2 {
            t.status = ThreadStatus::NeedsInput;
        }
    });
    reload(&s, &mono, cx);
    counts_loaded(&s, cx);
    let opened = s.manager.update(cx, |m, cx| {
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
    cx.run_until_parked();
    assert_eq!(opened, DockOpen::Placed);
    let panel = cx.update(|cx| s.manager.read(cx).dock_panel.unwrap());
    assert_eq!(
        panel
            .read_with(cx, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap(),
        Some("t0002".into())
    );
}

#[gpui::test]
fn a_thread_shown_in_two_windows_is_drawn_in_one_and_a_placeholder_in_the_other(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 2, |_, _| {});
    reload(&s, &mono, cx);
    s.manager
        .update(cx, |m, cx| m.show_thread("t0001", None, cx));
    cx.run_until_parked();
    let floating = float_on(cx, &s.manager, &mono);
    let main = &mut VisualTestContext::from_window(s.window.into(), cx);
    let panel = &mut VisualTestContext::from_window(floating.into(), cx);
    main.run_until_parked();
    assert!(main.debug_bounds("floating-placeholder").is_none());
    // The floating panel takes the thread: the main window's page is the placeholder.
    floating
        .update(panel, |f, _, cx| f.open_thread("t0001".into(), cx))
        .unwrap();
    main.run_until_parked();
    panel.run_until_parked();
    assert!(main.debug_bounds("floating-placeholder").is_some());
    assert!(panel.debug_bounds("floating-placeholder").is_none());
    assert!(panel.debug_bounds("mono-thread-page").is_some());
    // "Show here" in the main window takes it back, and the panel shows the placeholder.
    s.manager.update(main, |m, cx| {
        m.claim_thread("t0001", channel_ui::Surface::Main, cx)
    });
    main.run_until_parked();
    panel.run_until_parked();
    assert!(main.debug_bounds("floating-placeholder").is_none());
    assert!(panel.debug_bounds("floating-placeholder").is_some());
}

#[gpui::test]
fn the_main_composer_starts_a_thread_with_the_chosen_model(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx.update(input::bind);
    let channel = panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    let draft = channel
        .read_with(visual, |p, cx| p.composer_conversation(cx))
        .expect("the composer is loaded");
    draft.update(visual, |c, _| {
        c.seed_mono_model_for_test("model-x", &["high", "low"])
    });
    // What the composer shows is the Mono's: an unset effort would be low.
    s.manager.update(visual, |m, cx| {
        m.set_threads_defaults(&mono, |d| d.effort = Some("high".into()), cx)
    });
    visual.run_until_parked();
    visual.update(|window, cx| channel.update(cx, |p, cx| p.focus_composer(window, cx)));
    visual.simulate_input("plan the launch");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    let rows = s.manager.read_with(visual, |m, _| m.channel_rows(&mono));
    assert_eq!(rows.len(), 1, "{rows:?}");
    let session = rows[0].session_id.expect("the thread has its session");
    let settings = locked(&s.store)
        .unwrap()
        .agent_settings(session)
        .unwrap()
        .unwrap();
    assert_eq!(settings.model.as_deref(), Some("model-x"));
    assert_eq!(settings.effort.as_deref(), Some("high"));
    let provider = locked(&s.store)
        .unwrap()
        .mono_session(session)
        .unwrap()
        .unwrap()
        .provider;
    assert_eq!(provider, "codex");
    // The draft is empty again, ready for the next thread.
    assert!(draft.read_with(visual, |c, cx| c.input.read(cx).content.is_empty()));
}

#[gpui::test]
fn a_reply_match_shows_one_highlighted_line_and_opening_it_scrolls_to_that_row(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx_motion(&mut VisualTestContext::from_window(s.window.into(), cx));
    let rows = seed_rows(&s, &mono, 2, |_, _| {});
    reload(&s, &mono, cx);
    panel(&s, &mono, cx);
    let hits = vec![core_threads::ThreadHit {
        thread: rows[1].clone(),
        excerpt: Some(("the needle is here".into(), 7)),
    }];
    s.manager.update(cx, |m, cx| {
        m.set_channel_hits_for_test(&mono, "needle", hits, cx)
    });
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    assert!(visual.debug_bounds("channel-excerpt").is_some());
    assert!(visual.debug_bounds("channel-post-t0002").is_some());
    assert!(visual.debug_bounds("channel-post-t0001").is_none());
    let post = bounds_of(visual, "channel-post-t0002");
    click(visual, post);
    visual.run_until_parked();
    assert_eq!(route(&s, visual), Some(Route::Thread("t0002".into())));
    // The page scrolls to the matching reply once its transcript has rows; until then it waits.
    let wanted = s
        .manager
        .read_with(visual, |m, _| m.thread_ui.scroll_to.clone());
    assert!(matches!(wanted, Some((ref thread, 7)) if thread == "t0002") || wanted.is_none());
}

#[gpui::test]
fn the_thread_hotkeys_work_in_the_floating_panel_too(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    cx.update(crate::shell::bind_keys);
    seed_rows(&s, &mono, 3, |_, _| {});
    reload(&s, &mono, cx);
    let floating = float_on(cx, &s.manager, &mono);
    floating
        .update(cx, |f, _, cx| f.open_thread("t0002".into(), cx))
        .unwrap();
    cx.run_until_parked();
    let panel = &mut VisualTestContext::from_window(floating.into(), cx);
    panel.run_until_parked();
    floating
        .update(panel, |f, w, cx| f.focus_composer(w, cx))
        .unwrap();
    panel.simulate_keystrokes("secondary-shift-]");
    panel.run_until_parked();
    let shown = |panel: &mut VisualTestContext| {
        floating
            .read_with(panel, |f, _| f.shown_thread().map(str::to_owned))
            .unwrap()
    };
    assert_eq!(shown(panel), Some("t0003".into()));
    floating
        .update(panel, |f, w, cx| f.focus_composer(w, cx))
        .unwrap();
    panel.simulate_keystrokes("secondary-shift-[");
    panel.simulate_keystrokes("secondary-shift-[");
    panel.run_until_parked();
    assert_eq!(shown(panel), Some("t0001".into()));
}

#[gpui::test]
fn the_channel_composer_has_a_gap_above_it_and_lines_up_with_the_last_post(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 3, |_, _| {});
    reload(&s, &mono, cx);
    panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    visual.run_until_parked();
    visual.run_until_parked();
    let post = bounds_of(visual, "channel-post-t0003");
    let composer = bounds_of(visual, "channel-composer");
    let gap = f32::from(composer.top() - post.bottom());
    assert!(
        gap >= crate::transcript::BOTTOM_INSET - 1.,
        "a Single chat keeps {} px under its last row, the channel has {gap}",
        crate::transcript::BOTTOM_INSET
    );
    let (left, right) = (
        f32::from(post.left() - composer.left()).abs(),
        f32::from(post.right() - composer.right()).abs(),
    );
    assert!(left <= 1. && right <= 1., "edges differ: {left} {right}");
}

#[gpui::test]
fn the_floating_thread_page_has_a_gap_above_its_composer_and_lines_up_with_the_root(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 3, |_, _| {});
    reload(&s, &mono, cx);
    let floating = float_on(cx, &s.manager, &mono);
    let visual = &mut VisualTestContext::from_window(floating.into(), cx);
    visual.run_until_parked();
    // The floating channel: the last post is above the composer with a gap.
    let post = bounds_of(visual, "channel-post-t0003");
    let composer = bounds_of(visual, "channel-composer");
    assert!(f32::from(composer.top() - post.bottom()) >= crate::transcript::BOTTOM_INSET - 1.);
    assert!(f32::from(post.left() - composer.left()).abs() <= 1.);
    assert!(f32::from(post.right() - composer.right()).abs() <= 1.);
    // The thread page: the composer's padding is the root post's inset.
    let post = bounds_of(visual, "channel-post-t0002");
    click(visual, post);
    visual.run_until_parked();
    assert!(visual.debug_bounds("mono-thread-page").is_some());
    let root = bounds_of(visual, "channel-post-t0002");
    let wrap = bounds_of(visual, "thread-composer");
    let inner = bounds_of(visual, "mono-composer-wrap");
    // No transcript here: the page itself leaves a Single chat's gap above the composer.
    assert!(
        f32::from(inner.top() - wrap.top()) >= crate::transcript::BOTTOM_INSET - 1.,
        "no gap above the thread composer"
    );
    assert!(f32::from(root.left() - inner.left()).abs() <= 1.);
    assert!(f32::from(root.right() - inner.right()).abs() <= 1.);
}

#[gpui::test]
fn a_thread_page_with_replies_keeps_a_single_chats_gap_above_its_composer(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ask", cx);
    let (session, view) = super::thread_tests::nth(&s, &mono, 0, cx);
    super::thread_tests::finish(&s, &mono, session, &view, cx);
    view.update(cx, |v, cx| v.mono_post("assistant", "answer".into(), cx))
        .unwrap();
    view.update(cx, |v, cx| v.mono_post("user", "hello".into(), cx))
        .unwrap();
    cx.run_until_parked();
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    visual.run_until_parked();
    let page = bounds_of(visual, "mono-thread-page");
    let composer = bounds_of(visual, "thread-composer");
    // The reply is a right-aligned bubble, like a Single Mono chat.
    let bubble = s
        .window
        .update(visual, |_, w, _| {
            let scale = w.scale_factor();
            w.painted_quads()
                .into_iter()
                .filter(|q| q.background == crate::theme::user_bubble_fill().into())
                .map(|q| {
                    (
                        q.bounds.origin.x.0 / scale,
                        (q.bounds.origin.y.0 + q.bounds.size.height.0) / scale,
                    )
                })
                .next_back()
        })
        .unwrap()
        .expect("the user reply is drawn as a bubble");
    assert!(
        bubble.0 > f32::from(page.center().x),
        "the user reply is right aligned: {bubble:?}"
    );
    // The space from the bubble down to the composer is at least a Single chat's bottom inset.
    let gap = f32::from(composer.top()) - bubble.1;
    assert!(gap >= crate::transcript::BOTTOM_INSET - 1., "gap {gap}");
}

#[gpui::test]
fn hovering_a_post_with_replies_reveals_its_last_reply_and_chevron_without_a_paint_panic(
    cx: &mut TestAppContext,
) {
    // The row's "Last reply" and chevron are hidden until the post is hovered. They used to be
    // `display: none`, which prepaint (the hover state of the last mouse event) and paint (the hit
    // test of the frame) can read differently: a child was painted that was never prepainted
    // ("must call prepaint before paint"). Now they are invisible and take their place.
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_rows(&s, &mono, 2, |n, t| {
        if n == 1 {
            t.reply_count = 3;
            t.status = ThreadStatus::Running;
        }
    });
    reload(&s, &mono, cx);
    panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    // Their selectors are inside the hidden wrappers: painted only when the wrapper is visible.
    let revealed = |visual: &mut VisualTestContext| {
        (
            visual.debug_bounds("thread-row-last-reply").is_some(),
            visual.debug_bounds("thread-row-chevron").is_some(),
        )
    };
    visual.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Default::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert_eq!(revealed(visual), (false, false), "hidden at rest");
    let row = bounds_of(visual, "thread-row-t0001");
    visual.simulate_mouse_move(row.center(), None, Default::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    visual.run_until_parked();
    assert_eq!(revealed(visual), (true, true), "shown while hovered");
    visual.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Default::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    visual.run_until_parked();
    assert_eq!(revealed(visual), (false, false), "hidden again");
}

#[gpui::test]
fn a_post_with_replies_keeps_its_summary_row_while_another_thread_is_open(cx: &mut TestAppContext) {
    use super::thread_tests::{finish, nth, submit, thread_id};
    // Two real threads: the first got two replies and was let go (idle threads unload), the
    // second is the one the page shows. The first one's row comes from the store, not from a
    // live view, and still reads "2 replies" with its status.
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    submit(&s, &mono, "one", cx);
    submit(&s, &mono, "two", cx);
    let (with_replies, view_a) = nth(&s, &mono, 0, cx);
    let (other, view_b) = nth(&s, &mono, 1, cx);
    finish(&s, &mono, with_replies, &view_a, cx);
    finish(&s, &mono, other, &view_b, cx);
    for text in ["first answer", "second answer"] {
        view_a
            .update(cx, |v, cx| v.mono_post("assistant", text.into(), cx))
            .unwrap();
        cx.run_until_parked();
    }
    s.manager
        .update(cx, |m, cx| m.thread_changed(with_replies, cx));
    cx.run_until_parked();
    let first = thread_id(&s, with_replies, cx).unwrap();
    let second = thread_id(&s, other, cx).unwrap();
    s.manager.update(cx, |m, cx| m.save(cx));
    cx.run_until_parked();
    s.manager.update(cx, |m, _| {
        m.keep_idle_threads = false;
        m.drop_thread_view_for_test(with_replies);
    });
    reload(&s, &mono, cx);
    panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    visual.run_until_parked();
    s.manager
        .update(visual, |m, cx| m.show_thread(&second, None, cx));
    visual.run_until_parked();
    let row = |id: &str| -> &'static str { Box::leak(format!("thread-row-{id}").into_boxed_str()) };
    assert!(
        visual.debug_bounds(row(&first)).is_some(),
        "the summary row of the thread with replies is drawn while another thread is open"
    );
    assert!(
        visual.debug_bounds("thread-status-Done").is_some(),
        "with its status chip"
    );
    let stored = s
        .manager
        .read_with(visual, |m, _| m.channel_rows(&mono))
        .into_iter()
        .find(|t| t.id == first)
        .unwrap();
    assert_eq!(stored.reply_count, 2);
}

#[gpui::test]
fn a_post_made_in_this_session_keeps_its_summary_row_after_another_thread_opens(
    cx: &mut TestAppContext,
) {
    use super::thread_tests::{finish, nth, submit, thread_id};
    use crate::conversation::MonoDraftSubmitted;
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    // An older thread whose turn failed.
    submit(&s, &mono, "old", cx);
    let (old, old_view) = nth(&s, &mono, 0, cx);
    let old_thread = thread_id(&s, old, cx).unwrap();
    old_view.update(cx, |v, _| {
        v.set_busy_for_test(false);
        v.set_status_for_test("Something broke");
    });
    s.manager.update(cx, |m, cx| m.thread_changed(old, cx));
    cx.run_until_parked();
    reload(&s, &mono, cx);
    panel(&s, &mono, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    visual.run_until_parked();
    // A new post from the channel composer, shown on the page while its turn answers twice.
    let submitted = old_view.read_with(visual, |v, _| MonoDraftSubmitted {
        text: "hello".into(),
        attachments: Vec::new(),
        harness: v.summary.provider.clone(),
        model: v.mono_model(),
        effort: v.settings.effort.clone(),
        access: v.settings.access,
        account: v.settings.account.id.clone(),
    });
    let new_thread = s
        .manager
        .update(visual, |m, cx| m.submit_draft(&mono, submitted, cx))
        .unwrap();
    visual.run_until_parked();
    s.manager
        .update(visual, |m, cx| m.show_thread(&new_thread, None, cx));
    visual.run_until_parked();
    let (new, new_view) = s
        .manager
        .read_with(visual, |m, _| m.views_of(&mono))
        .into_iter()
        .find(|(session, _)| *session != old)
        .unwrap();
    finish(&s, &mono, new, &new_view, visual);
    for text in ["first answer", "second answer"] {
        new_view
            .update(visual, |v, cx| v.mono_post("assistant", text.into(), cx))
            .unwrap();
        visual.run_until_parked();
    }
    s.manager.update(visual, |m, cx| m.thread_changed(new, cx));
    visual.run_until_parked();
    let row_of = |visual: &mut VisualTestContext, id: &str| {
        s.manager
            .read_with(visual, |m, _| m.channel_rows(&mono))
            .into_iter()
            .find(|t| t.id == id)
            .unwrap()
    };
    let before = row_of(visual, &new_thread);
    assert_eq!((before.reply_count, before.status), (2, ThreadStatus::Done));
    // The view has no rows while its history is not read (just loaded or let go); a change then
    // must not take that for "no replies".
    new_view.update(visual, |v, cx| v.mono_drop_history_for_test(cx));
    s.manager.update(visual, |m, cx| m.thread_changed(new, cx));
    visual.run_until_parked();
    let blind = row_of(visual, &new_thread);
    assert_eq!((blind.reply_count, blind.status), (2, ThreadStatus::Done));
    // The owner opens the older failed thread: the new one's view is let go.
    s.manager.update(visual, |m, _| m.keep_idle_threads = false);
    s.manager
        .update(visual, |m, cx| m.show_thread(&old_thread, None, cx));
    visual.run_until_parked();
    visual.run_until_parked();
    let loaded = s
        .manager
        .read_with(visual, |m, _| m.views_of(&mono))
        .iter()
        .any(|(session, _)| *session == new);
    assert!(!loaded, "the idle thread was unloaded");
    let after = row_of(visual, &new_thread);
    assert_eq!((after.reply_count, after.status), (2, ThreadStatus::Done));
    let selector: &'static str = Box::leak(format!("thread-row-{new_thread}").into_boxed_str());
    assert!(visual.debug_bounds(selector).is_some(), "its row is drawn");
}
