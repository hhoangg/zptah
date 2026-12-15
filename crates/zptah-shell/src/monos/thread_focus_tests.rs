//! Switching between thread pages (and the channel) with accessibility on: the accessibility
//! tree takes one focused node per frame, so a thread page's composer must be drawn once.
use super::tests::Setup;
use super::thread_tests::{make, submit, thread_id, views};
use super::thread_ui_tests::{panel, settled};
use gpui::{Focusable, TestAppContext, VisualTestContext};
use monocode_core::mono::ChatType;

/// A Threads Mono with two real threads (each has a session, so each page has a reply
/// composer), the window drawn with accessibility active and with its slide animation on.
fn two_threads(cx: &mut TestAppContext) -> (Setup, String, String, String, VisualTestContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    submit(&s, &mono, "one", cx);
    submit(&s, &mono, "two", cx);
    let sessions: Vec<i64> = views(&s, &mono, cx).iter().map(|(id, _)| *id).collect();
    let first = thread_id(&s, sessions[0], cx).unwrap();
    let second = thread_id(&s, sessions[1], cx).unwrap();
    panel(&s, &mono, cx);
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    visual.update(|window, _| window.activate_a11y_for_test());
    visual.run_until_parked();
    (s, mono, first, second, visual)
}

fn open(s: &Setup, thread: &str, visual: &mut VisualTestContext) {
    s.manager
        .update(visual, |m, cx| m.show_thread(thread, None, cx));
    visual.run_until_parked();
    visual.refresh().unwrap();
    visual.run_until_parked();
}

/// A thread that replaces the one shown takes the focus into its reply composer.
fn assert_composer_focused(s: &Setup, thread: &str, visual: &mut VisualTestContext) {
    let focused = visual.update(|window, cx| {
        let (_, page) = s.manager.read(cx).thread_ui.page.clone().unwrap();
        let page = page.read(cx);
        assert_eq!(page.thread(), thread);
        let conversation = page.composer_conversation(cx).unwrap();
        conversation
            .read(cx)
            .input
            .focus_handle(cx)
            .is_focused(window)
    });
    assert!(focused, "the composer of thread {thread} has the focus");
}

#[gpui::test]
fn switching_straight_from_one_thread_to_another_draws_one_composer(cx: &mut TestAppContext) {
    let (s, _mono, first, second, mut visual) = two_threads(cx);
    open(&s, &first, &mut visual);
    open(&s, &second, &mut visual);
    assert_composer_focused(&s, &second, &mut visual);
    open(&s, &first, &mut visual);
    assert_composer_focused(&s, &first, &mut visual);
}

// The leaving page of a close lasts the 280ms slide on the wall clock, so this can pass on a
// slow machine without the fix; the deterministic check is the `panel_stack` unit test.
#[gpui::test]
fn opening_another_thread_right_after_closing_one_draws_one_composer(cx: &mut TestAppContext) {
    let (s, _mono, first, second, mut visual) = two_threads(cx);
    open(&s, &first, &mut visual);
    s.manager
        .update(&mut visual, |m, cx| m.close_thread_page(cx));
    visual.refresh().unwrap();
    open(&s, &second, &mut visual);
    open(&s, &first, &mut visual);
}

#[gpui::test]
fn opening_one_thread_draws_one_composer(cx: &mut TestAppContext) {
    let (s, _mono, first, _second, mut visual) = two_threads(cx);
    open(&s, &first, &mut visual);
}

#[gpui::test]
fn moving_between_the_channel_and_threads_keeps_one_focused_composer(cx: &mut TestAppContext) {
    let (s, mono, first, second, mut visual) = two_threads(cx);
    let channel = panel(&s, &mono, &mut visual);
    for thread in [&first, &second, &first] {
        visual.update(|window, cx| channel.update(cx, |p, cx| p.focus_composer(window, cx)));
        visual.refresh().unwrap();
        open(&s, thread, &mut visual);
        s.manager
            .update(&mut visual, |m, cx| m.close_thread_page(cx));
        visual.refresh().unwrap();
        visual.run_until_parked();
    }
}
