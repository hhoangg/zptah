//! The chat type of a Mono (spec 10.8): the "Chat type for new Monos" setting, the read-only row
//! on the Mono's page, the clone dialog's line, and Compact thread on the thread page.
use super::thread_tests::make;
use super::thread_ui_tests::{bounds_of, click, cx_motion, settled, started};
use super::workflows_ui::tests::click as click_id;
use crate::monos::tests::{Setup, setup};
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::ChatType;

fn prefer(s: &Setup, chat_type: ChatType, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, cx| {
        let prefs = crate::prefs::Preferences {
            mono_new_chat_type: chat_type,
            ..m.prefs.clone()
        };
        m.set_preferences(prefs, cx);
    });
}

fn create(s: &Setup, cx: &mut TestAppContext) -> String {
    let handle: gpui::AnyWindowHandle = s.window.into();
    handle
        .update(cx, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.create(vec![], w, cx))
        })
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| s.manager.read(cx).roster.monos.last().unwrap().id.clone())
}

fn chat_type_of(s: &Setup, id: &str, cx: &mut TestAppContext) -> ChatType {
    cx.update(|cx| s.manager.read(cx).roster.get(id).unwrap().chat_type)
}

#[gpui::test]
fn a_mono_made_after_the_setting_changes_takes_that_type_and_older_ones_keep_theirs(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    assert_eq!(
        chat_type_of(&s, &s.id, cx),
        ChatType::Single,
        "the default is Single"
    );
    let before = create(&s, cx);
    assert_eq!(chat_type_of(&s, &before, cx), ChatType::Single);
    prefer(&s, ChatType::Threads, cx);
    let threads = create(&s, cx);
    assert_eq!(chat_type_of(&s, &threads, cx), ChatType::Threads);
    // The setting never changes a Mono that exists: its type is fixed when it is made.
    assert_eq!(chat_type_of(&s, &s.id, cx), ChatType::Single);
    assert_eq!(chat_type_of(&s, &before, cx), ChatType::Single);
    prefer(&s, ChatType::Single, cx);
    assert_eq!(chat_type_of(&s, &threads, cx), ChatType::Threads);
    assert_eq!(chat_type_of(&s, &create(&s, cx), cx), ChatType::Single);
}

#[gpui::test]
fn the_mono_page_shows_the_chat_type_read_only_and_its_clone_link_opens_the_dialog(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("mono-chat-type").is_some());
    s.manager.read_with(visual, |m, _| {
        assert_eq!(m.roster.get(&s.id).unwrap().chat_type, ChatType::Single);
        assert!(m.clone_dialog.is_none());
    });
    click_id(visual, "mono-chat-type-clone");
    visual.run_until_parked();
    s.manager.read_with(visual, |m, _| {
        assert_eq!(
            m.clone_dialog.as_ref().map(|d| d.mono.as_str()),
            Some(s.id.as_str())
        );
        // Reading the row never changes the type.
        assert_eq!(m.roster.get(&s.id).unwrap().chat_type, ChatType::Single);
    });
}

#[gpui::test]
fn the_chat_type_row_of_a_threads_mono_says_threads_and_the_page_has_no_reset(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    prefer(&s, ChatType::Threads, cx);
    let threads = create(&s, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    visual.refresh().unwrap();
    s.manager.read_with(visual, |m, _| {
        assert_eq!(m.current().map(|c| c.id.clone()), Some(threads.clone()));
        assert_eq!(m.roster.get(&threads).unwrap().chat_type, ChatType::Threads);
    });
    assert!(visual.debug_bounds("mono-chat-type").is_some());
    assert!(
        visual.debug_bounds("mono-reset").is_none(),
        "a Threads Mono is compacted per thread, it has no reset"
    );
}

#[gpui::test]
fn the_clone_dialog_follows_the_setting_and_links_to_it(cx: &mut TestAppContext) {
    let s = setup(cx);
    prefer(&s, ChatType::Threads, cx);
    let opened = std::rc::Rc::new(std::cell::Cell::new(false));
    let seen = opened.clone();
    let _watch = cx.update(|cx| {
        cx.subscribe(
            &s.manager,
            move |_, _: &crate::monos::ShowMonosSettings, _| seen.set(true),
        )
    });
    let handle: gpui::AnyWindowHandle = s.window.into();
    handle
        .update(cx, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.request_clone(&s.id, w, cx))
        })
        .unwrap();
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("mono-clone-chat-type").is_some());
    s.manager.read_with(visual, |m, _| {
        assert_eq!(
            crate::monos::clone_dialog::chat_type_line(m.prefs.mono_new_chat_type),
            "Chat type: Threads"
        );
    });
    click_id(visual, "mono-clone-confirm");
    visual.run_until_parked();
    let copy = s
        .manager
        .read_with(visual, |m, _| m.roster.monos.last().unwrap().clone());
    assert_ne!(copy.id, s.id);
    assert_eq!(copy.chat_type, ChatType::Threads);
    assert_eq!(chat_type_of(&s, &s.id, visual), ChatType::Single);
    let handle: gpui::AnyWindowHandle = s.window.into();
    handle
        .update(visual, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.request_clone(&s.id, w, cx))
        })
        .unwrap();
    visual.run_until_parked();
    visual.refresh().unwrap();
    click_id(visual, "mono-clone-chat-type-link");
    visual.run_until_parked();
    assert!(opened.get(), "the link asks for Settings > Monos");
    s.manager
        .read_with(visual, |m, _| assert!(m.clone_dialog.is_none()));
}

#[gpui::test]
fn the_compact_icon_summarizes_an_idle_thread_and_the_next_turn_starts_from_the_summary(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = started(&s, &mono, "ship it", cx);
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&thread))
        .expect("the thread has a session");
    let view = cx.update(|cx| s.manager.read(cx).chats.get(&session).unwrap().clone());
    view.update(cx, |view, _| {
        view.summary.has_messages = true;
        view.summary.provider_id = Some("22222222-2222-4222-8222-222222222222".into());
        view.test_summarizer(std::sync::Arc::new(|_| ("Ship it on Friday.".into(), true)));
    });
    s.manager
        .update(cx, |m, cx| m.show_thread(&thread, None, cx));
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    visual.run_until_parked();
    // The held launch of the first message is still in the outbox; a real turn would have
    // delivered it, and it would be sent again when the view goes idle.
    s.manager.update(visual, |m, _| {
        m.roster.get_mut(&mono).unwrap().outbox.clear();
    });
    view.update(visual, |view, _| view.finish_for_test("Ready"));
    visual.refresh().unwrap();
    let blocked = s
        .manager
        .read_with(visual, |m, cx| m.compact_thread_blocked(&thread, cx));
    assert_eq!(
        blocked, None,
        "an idle thread with a session can be compacted"
    );
    let icon = bounds_of(visual, "thread-compact");
    click(visual, icon);
    visual.run_until_parked();
    let rows = view.read_with(visual, |view, cx| view.mono_rows(cx).to_vec());
    let notice = view.read_with(visual, |v, _| {
        (v.compact_notice().map(str::to_owned), v.compacting())
    });
    let marker = monocode_core::mono::compaction::last_marker(&rows)
        .unwrap_or_else(|| panic!("the point is marked: {notice:?} {rows:?}"));
    assert_eq!(marker.summary, "Ship it on Friday.");
    assert_eq!(
        view.read_with(visual, |v, _| v.summary.provider_id.clone()),
        None
    );
}

#[gpui::test]
fn the_compact_icon_does_nothing_while_the_thread_has_no_session(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    crate::monos::thread_tests::seed_rows(&s, &mono, 1, |_, _| {});
    super::thread_ui_tests::reload(&s, &mono, cx);
    s.manager
        .update(cx, |m, cx| m.show_thread("t0000", None, cx));
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    let blocked = s
        .manager
        .read_with(visual, |m, cx| m.compact_thread_blocked("t0000", cx));
    assert_eq!(blocked, Some("Nothing to compact yet"));
}
