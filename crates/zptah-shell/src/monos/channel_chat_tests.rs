//! Plain chat messages in a Threads Mono's channel (`ThreadSource::Chat`): drawn as a message
//! pair among the thread roots, never as a thread. Rows are written straight to the store and
//! the channel reads them back, so nothing here waits on a clock.
use super::tests::Setup;
use super::thread_tests::{make, seed_rows};
use super::thread_ui_tests::{bounds_of, panel, reload, route, settled};
use super::*;
use crate::monos::channel::{ChannelChip, ChannelFrom};
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::{
    ChatType,
    threads::{self as core_threads, MonoThread, ThreadStatus},
};

/// A chat row last active at `at`, in `status`, with `reply` when it was answered.
fn seed_chat(
    s: &Setup,
    mono: &str,
    id: &str,
    text: &str,
    at: u64,
    state: (ThreadStatus, Option<&str>, bool),
) {
    let (status, reply, queued) = state;
    let db = locked(&s.store).unwrap();
    let conn = core_threads::open(&db).unwrap();
    core_threads::ensure_schema(&conn).unwrap();
    let mut row = MonoThread::new_chat(mono, text, queued, at);
    row.id = id.to_owned();
    core_threads::insert(&conn, &row).unwrap();
    if let Some(reply) = reply {
        assert!(core_threads::finish_chat(&conn, id, reply, status, at).unwrap());
    }
}

fn shown(s: &Setup, mono: &str, cx: &mut TestAppContext) -> VisualTestContext {
    panel(s, mono, cx);
    let visual = VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    visual
}

/// The ids of the channel in display order, oldest first.
fn order(s: &Setup, mono: &str, cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        s.manager
            .read(cx)
            .channel_rows(mono)
            .into_iter()
            .map(|r| r.id)
            .collect()
    })
}

fn threads_with_chat(cx: &mut TestAppContext) -> (Setup, String) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    // Two thread roots (active at 10 and 30) with an answered chat message between them (20).
    seed_rows(&s, &mono, 2, |n, t| {
        t.last_activity_at = if n == 1 { 10 } else { 30 };
        t.status = ThreadStatus::Done;
    });
    seed_chat(
        &s,
        &mono,
        "chat-a",
        "what is up",
        20,
        (ThreadStatus::Done, Some("All **quiet** here."), false),
    );
    reload(&s, &mono, cx);
    (s, mono)
}

#[gpui::test]
fn a_chat_row_draws_the_user_and_reply_bubbles_and_no_thread_row(cx: &mut TestAppContext) {
    let (s, mono) = threads_with_chat(cx);
    let mut visual = shown(&s, &mono, cx);
    let visual = &mut visual;
    assert!(visual.debug_bounds("chat-user-chat-a").is_some());
    assert!(visual.debug_bounds("chat-reply-chat-a").is_some());
    let user = bounds_of(visual, "chat-user-chat-a");
    let reply = bounds_of(visual, "chat-reply-chat-a");
    assert!(
        user.bottom() <= reply.top(),
        "the reply sits under the bubble"
    );
    // Not a thread: no reply line, no chevron, no last-reply text, and no state line.
    assert!(visual.debug_bounds("thread-row-chat-a").is_none());
    assert!(visual.debug_bounds("thread-row-last-reply").is_none());
    assert!(visual.debug_bounds("thread-row-chevron").is_none());
    assert!(visual.debug_bounds("chat-working").is_none());
    assert!(visual.debug_bounds("chat-queued").is_none());
    assert!(visual.debug_bounds("chat-failed").is_none());
    // The thread roots around it are still thread posts.
    assert!(visual.debug_bounds("channel-post-t0001").is_some());
    assert!(visual.debug_bounds("channel-post-t0002").is_some());
}

#[gpui::test]
fn a_running_chat_row_shows_a_working_indicator_until_it_is_answered(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_chat(
        &s,
        &mono,
        "chat-r",
        "hello",
        5,
        (ThreadStatus::Running, None, false),
    );
    reload(&s, &mono, cx);
    let mut visual = shown(&s, &mono, cx);
    let visual = &mut visual;
    assert!(visual.debug_bounds("chat-user-chat-r").is_some());
    assert!(visual.debug_bounds("chat-working").is_some());
    assert!(visual.debug_bounds("chat-reply-chat-r").is_none());
    assert!(visual.debug_bounds("chat-queued").is_none());
}

#[gpui::test]
fn a_queued_chat_row_says_it_waits_for_the_previous_message(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_chat(
        &s,
        &mono,
        "chat-q",
        "second",
        5,
        (ThreadStatus::Quiet, None, true),
    );
    reload(&s, &mono, cx);
    let mut visual = shown(&s, &mono, cx);
    let visual = &mut visual;
    assert!(visual.debug_bounds("chat-user-chat-q").is_some());
    assert!(visual.debug_bounds("chat-queued").is_some());
    assert!(visual.debug_bounds("chat-working").is_none());
    assert!(visual.debug_bounds("chat-reply-chat-q").is_none());
}

#[gpui::test]
fn a_failed_chat_row_shows_an_error_line_and_the_failed_pill(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_chat(
        &s,
        &mono,
        "chat-f",
        "boom",
        5,
        (ThreadStatus::Failed, Some(""), false),
    );
    reload(&s, &mono, cx);
    let mut visual = shown(&s, &mono, cx);
    let visual = &mut visual;
    assert!(visual.debug_bounds("chat-failed").is_some());
    assert!(visual.debug_bounds("thread-status-Failed").is_some());
    assert!(visual.debug_bounds("chat-working").is_none());
}

#[gpui::test]
fn a_chat_row_that_needs_input_shows_the_status_pill(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    seed_chat(
        &s,
        &mono,
        "chat-n",
        "deploy?",
        5,
        (ThreadStatus::NeedsInput, Some("Shall I go on?"), false),
    );
    reload(&s, &mono, cx);
    let mut visual = shown(&s, &mono, cx);
    let visual = &mut visual;
    assert!(visual.debug_bounds("chat-reply-chat-n").is_some());
    assert!(visual.debug_bounds("thread-status-Needs input").is_some());
    assert!(visual.debug_bounds("chat-failed").is_none());
}

#[gpui::test]
fn chat_rows_and_thread_roots_interleave_by_activity_and_a_new_answer_moves_the_row(
    cx: &mut TestAppContext,
) {
    let (s, mono) = threads_with_chat(cx);
    assert_eq!(order(&s, &mono, cx), ["t0001", "chat-a", "t0002"]);
    // A running message made after both threads is the newest.
    seed_chat(
        &s,
        &mono,
        "chat-b",
        "later",
        40,
        (ThreadStatus::Running, None, false),
    );
    reload(&s, &mono, cx);
    assert_eq!(order(&s, &mono, cx), ["t0001", "chat-a", "t0002", "chat-b"]);
    // Its answer is its latest event: it stays the newest end.
    {
        let db = locked(&s.store).unwrap();
        let conn = core_threads::open(&db).unwrap();
        core_threads::finish_chat(&conn, "chat-a", "again", ThreadStatus::Done, 50).unwrap();
    }
    reload(&s, &mono, cx);
    assert_eq!(order(&s, &mono, cx), ["t0001", "t0002", "chat-b", "chat-a"]);
}

#[gpui::test]
fn chat_rows_follow_the_chip_the_source_and_the_search(cx: &mut TestAppContext) {
    let (s, mono) = threads_with_chat(cx);
    seed_chat(
        &s,
        &mono,
        "chat-run",
        "working on it",
        40,
        (ThreadStatus::Running, None, false),
    );
    seed_chat(
        &s,
        &mono,
        "chat-ask",
        "needs you",
        41,
        (ThreadStatus::NeedsInput, Some("which one?"), false),
    );
    reload(&s, &mono, cx);
    s.manager.update(cx, |m, _| m.load_thread_counts());
    cx.run_until_parked();
    let ids = |s: &Setup, cx: &mut TestAppContext| order(s, &mono, cx);
    // All: every row.
    assert_eq!(ids(&s, cx).len(), 5);
    // Running and Needs input: only chat rows of that status, and the chip counts agree.
    s.manager.update(cx, |m, cx| {
        m.set_channel_chip(&mono, ChannelChip::Running, cx)
    });
    cx.run_until_parked();
    assert_eq!(ids(&s, cx), ["chat-run"]);
    s.manager.update(cx, |m, cx| {
        m.set_channel_chip(&mono, ChannelChip::NeedsInput, cx)
    });
    cx.run_until_parked();
    assert_eq!(ids(&s, cx), ["chat-ask"]);
    let counts = cx.update(|cx| s.manager.read(cx).channel_counts(&mono));
    assert_eq!(
        (counts.running, counts.needs_input, counts.unread),
        (1, 1, 0)
    );
    // Unread never lists a chat row.
    s.manager.update(cx, |m, cx| {
        m.set_channel_chip(&mono, ChannelChip::Unread, cx)
    });
    cx.run_until_parked();
    assert!(ids(&s, cx).is_empty());
    // From "You" keeps the chat rows with the user's threads, From Habit has none.
    s.manager.update(cx, |m, cx| {
        m.set_channel_chip(&mono, ChannelChip::All, cx);
        m.set_channel_from(&mono, ChannelFrom::You, cx);
    });
    cx.run_until_parked();
    assert_eq!(ids(&s, cx).len(), 5);
    s.manager.update(cx, |m, cx| {
        m.set_channel_from(&mono, ChannelFrom::Habit, cx)
    });
    cx.run_until_parked();
    assert!(ids(&s, cx).is_empty());
    // Search finds a chat row by the user's text.
    s.manager.update(cx, |m, cx| {
        m.set_channel_from(&mono, ChannelFrom::All, cx);
        m.set_channel_search(&mono, "needs you", cx);
    });
    cx.run_until_parked();
    let hits: Vec<String> = cx.update(|cx| {
        s.manager
            .read(cx)
            .channel_hits(&mono)
            .into_iter()
            .map(|h| h.thread.id)
            .collect()
    });
    assert_eq!(hits, ["chat-ask"]);
}

#[gpui::test]
fn walking_skips_chat_rows_and_a_chat_row_opens_no_thread_page(cx: &mut TestAppContext) {
    let (s, mono) = threads_with_chat(cx);
    let walk = |from: &str, delta: i64, cx: &mut TestAppContext| {
        s.manager.update(cx, |m, cx| {
            m.walk_thread(&mono, from, delta, channel_ui::Surface::Main, cx)
        })
    };
    // The chat row sits between the two threads: the walk steps over it, both ways.
    assert_eq!(walk("t0001", 1, cx).as_deref(), Some("t0002"));
    assert_eq!(walk("t0002", -1, cx).as_deref(), Some("t0001"));
    assert_eq!(walk("t0002", 1, cx), None);
    // Asking for the page of a chat row does nothing.
    s.manager
        .update(cx, |m, cx| m.show_thread("chat-a", None, cx));
    cx.run_until_parked();
    assert_eq!(route(&s, cx), None);
    // Clicking the drawn message does not open anything either.
    let mut visual = shown(&s, &mono, cx);
    let visual = &mut visual;
    let bounds = bounds_of(visual, "chat-user-chat-a");
    visual.simulate_click(bounds.center(), Default::default());
    visual.run_until_parked();
    assert_eq!(route(&s, visual), None);
    assert!(visual.debug_bounds("mono-thread-page").is_none());
}
