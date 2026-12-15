//! The main channel of a Threads Mono: one long-lived session that answers the user's messages as
//! plain chat messages and opens threads for real work. A fake provider keeps every send in the
//! view, and nothing here waits on a clock: async work is driven with `run_until_parked`, and the
//! clock of a turn is skewed instead of slept on.
use super::tests::{Setup, call_from};
use super::thread_tests::{add_mono, finish, got, launched, make, row_of, rows_of, views};
use super::thread_ui_tests::{bounds_of, click, cx_motion, panel, reload, settled};
use super::*;
use crate::monos::main_channel::chat_id_of;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::{
    ChatType, SessionRole,
    channel_main::{MAIN_NUDGE_TOOL_CALLS, NUDGE_TEXT},
    threads::{self as core_threads, MonoThread, RootBody, ThreadSource, ThreadStatus},
};
use serde_json::{Value, json};

/// A message from the main composer, as the app routes it. Returns the id of its chat row.
fn say(s: &Setup, mono: &str, text: &str, cx: &mut TestAppContext) -> String {
    let message = s
        .manager
        .update(cx, |m, cx| m.submit_chat(mono, text.into(), Vec::new(), cx))
        .expect("the message was queued");
    cx.run_until_parked();
    chat_id_of(&message)
}

fn main_session(s: &Setup, mono: &str, cx: &mut TestAppContext) -> i64 {
    cx.update(|cx| s.manager.read(cx).main_session(mono))
        .expect("the main session is loaded")
}

fn main_view(s: &Setup, mono: &str, cx: &mut TestAppContext) -> Entity<Conversation> {
    let session = main_session(s, mono, cx);
    cx.update(|cx| s.manager.read(cx).chats.get(&session).cloned().unwrap())
}

fn stored(s: &Setup, id: &str) -> Option<MonoThread> {
    let db = locked(&s.store).unwrap();
    let conn = core_threads::open(&db)?;
    core_threads::get(&conn, id).unwrap()
}

fn stored_main(s: &Setup, mono: &str) -> Option<MonoThread> {
    let db = locked(&s.store).unwrap();
    let conn = core_threads::open(&db)?;
    core_threads::main_of(&conn, mono).unwrap()
}

fn body_of(row: &MonoThread) -> RootBody {
    RootBody::parse(row.root_body.as_deref().expect("a chat row keeps its body"))
}

/// The rows of the channel as the store pages them: chat rows and threads, never the main row.
fn channel(s: &Setup, mono: &str) -> Vec<MonoThread> {
    rows_of(s, mono)
}

fn threads_only(s: &Setup, mono: &str) -> Vec<MonoThread> {
    channel(s, mono)
        .into_iter()
        .filter(|row| row.source != ThreadSource::Chat)
        .collect()
}

/// What the agent says while its turn runs: rows appended to the conversation as they stream,
/// which a posted report cannot do (it waits for the turn). `(role, text)` per row.
fn during_turn(view: &Entity<Conversation>, rows: &[(&str, &str)], cx: &mut TestAppContext) {
    for (role, text) in rows {
        view.update(cx, |v, cx| {
            let at = v.transcript.read(cx).source_rows().len();
            let row = monocode_core::transcript::Row {
                role: (*role).into(),
                text: (*text).into(),
                first: true,
                sent_at: None,
            };
            v.transcript.update(cx, |t, cx| t.patch(at, vec![row], cx));
        });
    }
    cx.run_until_parked();
}

/// The text of every row of a conversation, joined: what a provider would read as context.
fn posted_text(view: &Entity<Conversation>, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        view.read(cx)
            .mono_rows(cx)
            .iter()
            .map(|row| row.text.clone())
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Posts a failure in place of an answer: the turn ends with an error.
fn fail(s: &Setup, session: i64, view: &Entity<Conversation>, text: &str, cx: &mut TestAppContext) {
    view.update(cx, |v, _| {
        v.set_busy_for_test(false);
        v.set_status_for_test(text);
    });
    s.manager.update(cx, |m, cx| m.thread_changed(session, cx));
    cx.run_until_parked();
}

/// A turn that was taken by the provider and then failed: its message is delivered (so it is no
/// longer in the outbox) and the failure puts it back under a new id.
fn fail_delivered(
    s: &Setup,
    session: i64,
    view: &Entity<Conversation>,
    text: &str,
    cx: &mut TestAppContext,
) {
    let sent: Vec<String> = cx.update(|cx| {
        s.manager
            .read(cx)
            .inflight
            .get(&session)
            .map(|m| m.id.clone())
            .into_iter()
            .collect()
    });
    view.update(cx, |v, _| {
        for id in &sent {
            v.mark_mono_delivered(id);
        }
    });
    // The delivery is seen by the manager before the turn ends, which drops the message from
    // the outbox (`dispatch_thread`).
    let mono = cx
        .update(|cx| {
            s.manager
                .read(cx)
                .threads
                .live
                .get(&session)
                .map(|l| l.mono.clone())
        })
        .expect("the session is loaded");
    s.manager
        .update(cx, |m, cx| m.dispatch_thread(&mono, session, cx));
    fail(s, session, view, text, cx);
}

fn outbox_of(s: &Setup, mono: &str, cx: &mut TestAppContext) -> Vec<mono::Message> {
    cx.update(|cx| s.manager.read(cx).roster.get(mono).unwrap().outbox.clone())
}

fn call(
    s: &Setup,
    session: i64,
    request: &str,
    action: &str,
    input: Value,
    cx: &mut TestAppContext,
) -> Result<Value, String> {
    call_from(s, session, request, action, input, cx)
        .try_recv()
        .expect("the call was answered")
}

fn counts(s: &Setup, mono: &str, cx: &mut TestAppContext) -> core_threads::ThreadCounts {
    cx.update(|cx| s.manager.read(cx).thread_counts(mono))
}

#[gpui::test]
fn the_main_row_is_made_once_and_survives_a_reload(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    assert!(stored_main(&s, &mono).is_none(), "no row before a message");
    say(&s, &mono, "hello", cx);
    let session = main_session(&s, &mono, cx);
    let main = stored_main(&s, &mono).expect("the first message made the main row");
    assert_eq!(main.source, ThreadSource::Main);
    assert_eq!(main.session_id, Some(session));
    assert_eq!(
        cx.update(|cx| s.manager.read(cx).main_thread_id(&mono).map(str::to_owned)),
        Some(main.id.clone())
    );

    // A second message uses the same row and the same session.
    finish(&s, &mono, session, &main_view(&s, &mono, cx), cx);
    say(&s, &mono, "again", cx);
    assert_eq!(main_session(&s, &mono, cx), session);
    assert_eq!(
        views(&s, &mono, cx).len(),
        1,
        "one session, not one per message"
    );
    assert_eq!(stored_main(&s, &mono).unwrap().id, main.id);

    // It is no thread of the channel: not paged, not counted.
    assert!(channel(&s, &mono).iter().all(|row| row.id != main.id));
    assert!(threads_only(&s, &mono).is_empty());

    // A restart forgets the memory and reads the row again; the session is loaded from it.
    finish(&s, &mono, session, &main_view(&s, &mono, cx), cx);
    s.manager.update(cx, |m, _| {
        m.drop_thread_view_for_test(session);
        m.threads.mains.clear();
        m.load_thread_counts();
    });
    assert_eq!(
        cx.update(|cx| s.manager.read(cx).main_thread_id(&mono).map(str::to_owned)),
        Some(main.id.clone())
    );
    say(&s, &mono, "after the restart", cx);
    assert_eq!(main_session(&s, &mono, cx), session, "the same session");
    assert_eq!(
        stored_main(&s, &mono).unwrap().id,
        main.id,
        "still one main row"
    );
    assert_eq!(
        launched(&main_view(&s, &mono, cx), cx),
        vec!["after the restart".to_owned()]
    );
}

#[gpui::test]
fn a_top_level_message_is_a_chat_row_for_the_main_session_and_no_thread(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "How is it going?", cx);
    let all = views(&s, &mono, cx);
    assert_eq!(all.len(), 1, "only the main session exists");
    assert_eq!(
        launched(&all[0].1, cx),
        vec!["How is it going?".to_owned()],
        "the text went to the main session"
    );
    let row = stored(&s, &chat).expect("a chat row");
    assert_eq!(row.source, ThreadSource::Chat);
    assert_eq!(row.root_excerpt, "How is it going?");
    assert_eq!(row.status, ThreadStatus::Running);
    let body = body_of(&row);
    assert!(!body.queued);
    assert!(body.reply.is_none());
    assert!(threads_only(&s, &mono).is_empty(), "no thread was opened");
    assert_eq!(counts(&s, &mono, cx).running, 1);
    // The row is observable before it is answered.
    let seen = cx.update(|cx| s.manager.read(cx).thread_row(&mono, &chat));
    assert_eq!(seen.map(|row| row.status), Some(ThreadStatus::Running));
}

#[gpui::test]
fn the_chat_row_is_finished_with_the_reply_of_its_own_turn(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let first = say(&s, &mono, "hi", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    // A tool row between two messages is not part of the answer.
    during_turn(
        &view,
        &[
            ("assistant", "Hello!"),
            ("tool", "ran ls"),
            ("assistant", "Anything else?"),
        ],
        cx,
    );
    finish(&s, &mono, session, &view, cx);
    let row = stored(&s, &first).unwrap();
    assert_eq!(row.status, ThreadStatus::Done);
    assert_eq!(
        body_of(&row).reply.as_deref(),
        Some("Hello!\n\nAnything else?")
    );
    assert_eq!(row.reply_count, 1);
    assert!(!body_of(&row).queued);
    let c = counts(&s, &mono, cx);
    assert_eq!((c.running, c.failed, c.unread), (0, 0, 0));
    assert!(
        cx.update(|cx| s.manager.read(cx).threads.chat_rows.is_empty()),
        "nothing is left unanswered"
    );

    // The next message gets only its own turn's answer.
    let second = say(&s, &mono, "and now?", cx);
    during_turn(&view, &[("assistant", "Now this.")], cx);
    finish(&s, &mono, session, &view, cx);
    assert_eq!(
        body_of(&stored(&s, &second).unwrap()).reply.as_deref(),
        Some("Now this.")
    );
    assert_eq!(
        body_of(&stored(&s, &first).unwrap()).reply.as_deref(),
        Some("Hello!\n\nAnything else?"),
        "the first answer is not rewritten"
    );
    // The main row itself never takes a status or a count.
    assert_eq!(row_of(&s, session).unwrap().source, ThreadSource::Main);
    assert_eq!(counts(&s, &mono, cx).running, 0);
}

#[gpui::test]
fn a_message_that_arrives_while_the_main_session_answers_waits_for_its_turn(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let first = say(&s, &mono, "first", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    let second = say(&s, &mono, "second", cx);
    // It is queued: its row is quiet, and the running turn was not steered.
    let queued = stored(&s, &second).unwrap();
    assert_eq!(queued.status, ThreadStatus::Quiet);
    assert!(body_of(&queued).queued);
    assert_eq!(launched(&view, cx), vec!["first".to_owned()]);
    assert_eq!(
        counts(&s, &mono, cx).running,
        1,
        "a queued row is not running"
    );

    during_turn(&view, &[("assistant", "one")], cx);
    finish(&s, &mono, session, &view, cx);
    // The turn ended: the second message is delivered and its row starts.
    assert_eq!(
        launched(&view, cx),
        vec!["first".to_owned(), "second".to_owned()]
    );
    let started = stored(&s, &second).unwrap();
    assert_eq!(started.status, ThreadStatus::Running);
    assert!(!body_of(&started).queued);
    assert_eq!(
        body_of(&stored(&s, &first).unwrap()).reply.as_deref(),
        Some("one")
    );
    assert_eq!(counts(&s, &mono, cx).running, 1);

    during_turn(&view, &[("assistant", "two")], cx);
    finish(&s, &mono, session, &view, cx);
    assert_eq!(
        body_of(&stored(&s, &second).unwrap()).reply.as_deref(),
        Some("two")
    );
    assert_eq!(counts(&s, &mono, cx).running, 0);
}

#[gpui::test]
fn a_failed_main_turn_marks_its_chat_row_failed(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "do it", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    fail(&s, session, &view, "Something broke", cx);
    let row = stored(&s, &chat).unwrap();
    assert_eq!(row.status, ThreadStatus::Failed);
    let c = counts(&s, &mono, cx);
    assert_eq!((c.running, c.failed), (0, 1));
    assert!(!body_of(&row).queued);
}

#[gpui::test]
fn threads_open_makes_a_thread_with_its_own_session_seeded_with_the_brief(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "please deploy", cx);
    let main = main_session(&s, &mono, cx);
    let opened = call(
        &s,
        main,
        "open",
        "threads.open",
        json!({"title": "Deploy", "brief": "Deploy the app to staging"}),
        cx,
    )
    .unwrap();
    let thread = opened["threadId"].as_str().unwrap().to_owned();
    cx.run_until_parked();
    let row = stored(&s, &thread).unwrap();
    assert_eq!(row.source, ThreadSource::You);
    assert_eq!(row.root_excerpt, "Deploy");
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&thread))
        .expect("the thread has its own session");
    assert_ne!(session, main);
    let view = cx.update(|cx| s.manager.read(cx).chats.get(&session).cloned().unwrap());
    assert_eq!(
        launched(&view, cx),
        vec!["Deploy the app to staging".to_owned()]
    );
    assert_eq!(
        launched(&main_view(&s, &mono, cx), cx),
        vec!["please deploy".to_owned()],
        "the brief never went to the main session"
    );
    assert_eq!(threads_only(&s, &mono).len(), 1);
    let (watched, remembered) = cx.update(|cx| {
        let turn = s.manager.read(cx).threads.main_turns.get(&main).unwrap();
        (turn.watch.thread_opened, turn.opened.clone())
    });
    assert!(watched);
    assert_eq!(remembered, Some(thread));
}

#[gpui::test]
fn threads_open_is_refused_for_a_single_mono(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Single);
    let session = cx.update(|cx| s.manager.read(cx).roster.get(&mono).unwrap().session_id);
    let session = session.unwrap_or(s.session);
    let error = call(
        &s,
        session,
        "open",
        "threads.open",
        json!({"title": "T", "brief": "B"}),
        cx,
    )
    .unwrap_err();
    assert!(error.contains("Threads Mono"), "{error}");
    assert!(
        channel(&s, &mono)
            .iter()
            .all(|row| row.source != ThreadSource::You),
        "no thread was made"
    );
}

#[gpui::test]
fn a_single_mono_keeps_answering_in_its_one_chat(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Single);
    s.manager.update(cx, |m, cx| {
        m.submit_chat(&mono, "hello".into(), Vec::new(), cx);
    });
    cx.run_until_parked();
    let chat = cx.update(|cx| s.manager.read(cx).single_chat(&mono).cloned().unwrap());
    assert!(launched(&chat, cx).contains(&"hello".to_owned()));
    assert!(cx.update(|cx| s.manager.read(cx).main_thread_id(&mono).is_none()));
    assert!(stored_main(&s, &mono).is_none());
    assert!(
        channel(&s, &mono)
            .iter()
            .all(|row| row.source != ThreadSource::Chat)
    );
}

#[gpui::test]
fn threads_send_goes_into_the_named_thread_only(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "start two things", cx);
    let main = main_session(&s, &mono, cx);
    let open = |title: &str, request: &str, cx: &mut TestAppContext| {
        let value = call(
            &s,
            main,
            request,
            "threads.open",
            json!({"title": title, "brief": format!("brief of {title}")}),
            cx,
        )
        .unwrap();
        cx.run_until_parked();
        value["threadId"].as_str().unwrap().to_owned()
    };
    let (alpha, beta) = (open("Alpha", "a", cx), open("Beta", "b", cx));
    let view_of = |thread: &str, cx: &mut TestAppContext| {
        let session = cx
            .update(|cx| s.manager.read(cx).session_of_thread(thread))
            .unwrap();
        (
            session,
            cx.update(|cx| s.manager.read(cx).chats.get(&session).cloned().unwrap()),
        )
    };
    let (alpha_session, alpha_view) = view_of(&alpha, cx);
    let (_, beta_view) = view_of(&beta, cx);
    // The thread is idle once its first turn ends; then the prompt goes in.
    finish(&s, &mono, alpha_session, &alpha_view, cx);
    let sent = call(
        &s,
        main,
        "send",
        "threads.send",
        json!({"threadId": alpha, "prompt": "Use the blue config"}),
        cx,
    )
    .unwrap();
    assert_eq!(sent["sent"], true);
    assert!(got(&alpha_view, "Use the blue config", cx));
    assert!(!got(&beta_view, "Use the blue config", cx));
    assert!(!got(&main_view(&s, &mono, cx), "Use the blue config", cx));
    // Sending is no opening: the thread of this turn is still the one that was opened.
    let remembered = cx.update(|cx| {
        s.manager
            .read(cx)
            .threads
            .main_turns
            .get(&main)
            .and_then(|t| t.opened.clone())
    });
    assert_eq!(remembered, Some(beta));
}

#[gpui::test]
fn threads_send_read_and_list_stay_inside_the_mono(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let other = add_mono(&s, "Other", ChatType::Threads, cx);
    s.manager.update(cx, |m, cx| {
        m.submit_main(&other, "other work".into(), Vec::new(), cx);
    });
    cx.run_until_parked();
    let foreign = threads_only(&s, &other)[0].id.clone();
    say(&s, &mono, "hi", cx);
    let main = main_session(&s, &mono, cx);
    let main_id = stored_main(&s, &mono).unwrap().id;
    for (request, action, input) in [
        (
            "s1",
            "threads.send",
            json!({"threadId": foreign, "prompt": "x"}),
        ),
        ("r1", "threads.read", json!({"threadId": foreign})),
        (
            "s2",
            "threads.send",
            json!({"threadId": main_id, "prompt": "x"}),
        ),
        ("r2", "threads.read", json!({"threadId": main_id})),
        (
            "s3",
            "threads.send",
            json!({"threadId": "nope", "prompt": "x"}),
        ),
    ] {
        let error = call(&s, main, request, action, input, cx).unwrap_err();
        assert!(error.contains("No thread of yours"), "{action}: {error}");
    }
    assert!(
        launched(&main_view(&s, &mono, cx), cx) == vec!["hi".to_owned()],
        "nothing leaked into the main session"
    );
}

#[gpui::test]
fn threads_list_is_bounded_and_lists_threads_not_chat_messages(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "a chat message", cx);
    let main = main_session(&s, &mono, cx);
    super::thread_tests::seed_rows(&s, &mono, 40, |n, row| {
        if n % 2 == 0 {
            row.status = ThreadStatus::Failed;
        }
    });
    let listed = call(&s, main, "l1", "threads.list", json!({}), cx).unwrap();
    let threads = listed["threads"].as_array().unwrap();
    assert!(threads.len() <= 30, "bounded: {}", threads.len());
    assert_eq!(listed["count"], threads.len());
    assert!(
        threads
            .iter()
            .all(|t| t["source"] != "chat" && t["source"] != "main"),
        "chat messages and the main row are not threads"
    );
    let five = call(&s, main, "l2", "threads.list", json!({"limit": 5}), cx).unwrap();
    assert_eq!(five["count"], 5);
    let failed = call(
        &s,
        main,
        "l3",
        "threads.list",
        json!({"status": "failed"}),
        cx,
    )
    .unwrap();
    let failed = failed["threads"].as_array().unwrap();
    assert!(!failed.is_empty());
    assert!(failed.iter().all(|t| t["status"] == "failed"));
    // Another Mono's threads are never listed.
    let other = add_mono(&s, "Other", ChatType::Threads, cx);
    super::thread_tests::seed_rows(&s, &other, 3, |n, row| row.id = format!("o{n}"));
    let all = call(&s, main, "l4", "threads.list", json!({"limit": 30}), cx).unwrap();
    assert!(
        all["threads"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| !t["id"].as_str().unwrap().starts_with('o')),
    );
}

#[gpui::test]
fn threads_read_returns_the_end_of_a_conversation_within_the_limit(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "what is the plan", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    during_turn(
        &view,
        &[("assistant", "Ship on Friday, after the review is done.")],
        cx,
    );
    finish(&s, &mono, session, &view, cx);
    let read = call(
        &s,
        session,
        "r1",
        "threads.read",
        json!({"threadId": chat}),
        cx,
    )
    .unwrap();
    let text = read["text"].as_str().unwrap();
    assert!(text.contains("User: what is the plan"), "{text}");
    assert!(text.contains("Assistant: Ship on Friday"), "{text}");
    assert_eq!(read["truncated"], false);

    let cut = call(
        &s,
        session,
        "r2",
        "threads.read",
        json!({"threadId": chat, "maxChars": 20}),
        cx,
    )
    .unwrap();
    let text = cut["text"].as_str().unwrap();
    assert_eq!(cut["truncated"], true);
    assert_eq!(text.chars().count(), 21, "the ellipsis and the last 20");
    assert!(text.starts_with('\u{2026}') && text.ends_with("review is done."));
    let too_big = call(
        &s,
        session,
        "r3",
        "threads.read",
        json!({"threadId": chat, "maxChars": 1_000_000}),
        cx,
    );
    assert!(too_big.is_err(), "the limit is bounded");
}

/// The thread the work the main session starts now reports to (what `sessions.start` and
/// `sessions.send` with a notification ask for): never the main session, made once per turn.
fn launch_home(s: &Setup, mono: &str, title: &str, cx: &mut TestAppContext) -> Option<String> {
    launch_home_for(s, mono, title, "", cx)
}

fn launch_home_for(
    s: &Setup,
    mono: &str,
    title: &str,
    request: &str,
    cx: &mut TestAppContext,
) -> Option<String> {
    let main = main_session(s, mono, cx);
    s.manager.update(cx, |m, cx| {
        m.launch_thread_titled(mono, main, title, request, true, cx)
    })
}

fn launch_of(session: i64, caller: i64, thread: Option<String>) -> mono::Launch {
    mono::Launch {
        session_id: session,
        cwd: "/tmp".into(),
        title: "Fix build".into(),
        harness: "codex".into(),
        model: None,
        origin_turn: (caller as u64) << 32 | 1,
        notify_on_complete: true,
        completed: false,
        dismissed: false,
        each: false,
        visible: false,
        origin: None,
        thread,
    }
}

#[gpui::test]
fn work_the_main_session_starts_reports_to_a_thread_never_to_the_main_session(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "fix the build", cx);
    let main = main_session(&s, &mono, cx);
    let main_id = stored_main(&s, &mono).unwrap().id;
    let thread = launch_home(&s, &mono, "Fix build", cx).expect("a thread for the work");
    cx.run_until_parked();
    assert_ne!(thread, main_id, "never the main session");
    let row = stored(&s, &thread).expect("a thread was made for it");
    assert_eq!(
        (row.source, row.root_excerpt.as_str()),
        (ThreadSource::You, "Fix build")
    );

    // Work started later in the same turn goes to the same thread.
    assert_eq!(
        launch_home(&s, &mono, "Fix tests", cx),
        Some(thread.clone())
    );
    assert_eq!(threads_only(&s, &mono).len(), 1);

    // The agent is told which thread it was, in the result of the call that started the work.
    let told = s.manager.update(cx, |m, _| {
        let (reply, _rx) = std::sync::mpsc::channel();
        let call = mono::bridge::Call {
            session: main,
            request_id: "start".into(),
            action: "sessions.start".into(),
            input: json!({"notifyOnComplete": true}),
            reply,
        };
        m.decorate_main_result(&call, Ok(json!({"sessionId": 9})))
    });
    assert_eq!(told.unwrap()["thread"]["id"], thread);

    // The completion is a message of that thread, not of the main session. It is reported when
    // the turn that started the work has ended.
    finish(&s, &mono, main, &main_view(&s, &mono, cx), cx);
    // The thread's own first turn (its seed) ends before a report is posted into it.
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&thread))
        .unwrap();
    let thread_view = cx.update(|cx| s.manager.read(cx).chats.get(&session).cloned().unwrap());
    finish(&s, &mono, session, &thread_view, cx);
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&mono).unwrap().launches.push(launch_of(
            9_100,
            main,
            Some(thread.clone()),
        ));
    });
    s.manager.update(cx, |m, cx| m.check_completions(cx));
    cx.run_until_parked();
    assert!(got(&thread_view, "[Delegated work completed]", cx));
    assert_eq!(
        launched(&main_view(&s, &mono, cx), cx),
        vec!["fix the build".to_owned()],
        "the report never reached the main session"
    );
}

#[gpui::test]
fn a_report_that_names_the_main_session_goes_to_a_new_thread_instead(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "go", cx);
    let main = main_session(&s, &mono, cx);
    let main_id = stored_main(&s, &mono).unwrap().id;
    finish(&s, &mono, main, &main_view(&s, &mono, cx), cx);
    s.manager.update(cx, |m, _| {
        m.roster
            .get_mut(&mono)
            .unwrap()
            .launches
            .push(launch_of(9_200, main, Some(main_id)));
    });
    s.manager.update(cx, |m, cx| m.check_completions(cx));
    cx.run_until_parked();
    assert_eq!(
        launched(&main_view(&s, &mono, cx), cx),
        vec!["go".to_owned()],
        "the main session heard nothing"
    );
    assert_eq!(
        threads_only(&s, &mono).len(),
        1,
        "a new root thread has the report"
    );
}

#[gpui::test]
fn work_started_after_threads_open_reports_to_the_thread_that_was_opened(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "review prs", cx);
    let main = main_session(&s, &mono, cx);
    let opened = call(
        &s,
        main,
        "open",
        "threads.open",
        json!({"title": "PR review", "brief": "Review the open PRs"}),
        cx,
    )
    .unwrap();
    let thread = opened["threadId"].as_str().unwrap().to_owned();
    assert_eq!(launch_home(&s, &mono, "Review PR 1", cx), Some(thread));
    assert_eq!(threads_only(&s, &mono).len(), 1, "no second thread");
}

#[gpui::test]
fn work_that_reports_nothing_back_needs_no_thread(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "draft something", cx);
    let main = main_session(&s, &mono, cx);
    let started = call(
        &s,
        main,
        "start",
        "sessions.start",
        json!({"project": s.project, "prompt": "Plain", "draft": true}),
        cx,
    )
    .unwrap();
    assert!(started.get("thread").is_none());
    assert!(threads_only(&s, &mono).is_empty());
}

#[gpui::test]
fn a_main_turn_that_runs_long_is_nudged_once(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "look into it", cx);
    let main = main_session(&s, &mono, cx);
    let ask = |n: u32, cx: &mut TestAppContext| {
        call(&s, main, &format!("m{n}"), "monos.list", json!({}), cx).unwrap()
    };
    for n in 1..MAIN_NUDGE_TOOL_CALLS {
        assert!(ask(n, cx).get("nudge").is_none(), "call {n} is too early");
    }
    let nudged = ask(MAIN_NUDGE_TOOL_CALLS, cx);
    assert_eq!(nudged["nudge"], NUDGE_TEXT);
    assert!(
        ask(MAIN_NUDGE_TOOL_CALLS + 1, cx).get("nudge").is_none(),
        "only once"
    );

    // A new turn starts over; time alone nudges too.
    let view = main_view(&s, &mono, cx);
    finish(&s, &mono, main, &view, cx);
    say(&s, &mono, "another one", cx);
    s.manager.update(cx, |m, _| m.skew_clock_for_test(46_000));
    assert_eq!(ask(100, cx)["nudge"], NUDGE_TEXT);
    assert!(ask(101, cx).get("nudge").is_none());

    // A thread that was opened ends the need for it.
    finish(&s, &mono, main, &view, cx);
    say(&s, &mono, "a third", cx);
    call(
        &s,
        main,
        "open",
        "threads.open",
        json!({"title": "T", "brief": "B"}),
        cx,
    )
    .unwrap();
    s.manager.update(cx, |m, _| m.skew_clock_for_test(60_000));
    for n in 200..210 {
        assert!(ask(n, cx).get("nudge").is_none(), "call {n}");
    }
}

#[gpui::test]
fn only_the_main_session_gets_the_channel_rules(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "hi", cx);
    s.manager.update(cx, |m, cx| {
        m.submit_main(&mono, "a thread".into(), Vec::new(), cx);
    });
    cx.run_until_parked();
    let rules_of = |view: &Entity<Conversation>, cx: &mut TestAppContext| {
        cx.update(|cx| {
            let ctx = view.read(cx).settings.mono.clone().unwrap();
            (
                ctx.mono.session_role,
                monocode_core::mono::instructions_for_role(
                    &ctx.mono,
                    &ctx.executable,
                    ctx.mono.session_role,
                ),
            )
        })
    };
    let main = main_view(&s, &mono, cx);
    let (role, rules) = rules_of(&main, cx);
    assert_eq!(role, SessionRole::Main);
    assert!(rules.contains(monocode_core::mono::channel_main::CHANNEL_RULE));
    let main_session = main_session(&s, &mono, cx);
    let thread = views(&s, &mono, cx)
        .into_iter()
        .find(|(session, _)| *session != main_session)
        .expect("the thread view");
    let (role, rules) = rules_of(&thread.1, cx);
    assert_eq!(role, SessionRole::Thread);
    assert!(!rules.contains("## Channel and threads"));
    assert!(!rules.contains(monocode_core::mono::channel_main::MAIN_QUICK_RULES));
}

#[gpui::test]
fn a_thread_report_and_habits_still_make_report_threads_not_chat_rows(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "hi", cx);
    let main = main_session(&s, &mono, cx);
    s.manager.update(cx, |m, cx| {
        m.create_report_thread_for_test(
            &mono,
            ThreadSource::Habit,
            "Daily",
            RootBody {
                text: "All clear".into(),
                ..RootBody::default()
            },
            cx,
        );
    });
    cx.run_until_parked();
    let rows = threads_only(&s, &mono);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].source, ThreadSource::Habit);
    assert_eq!(
        launched(&main_view(&s, &mono, cx), cx),
        vec!["hi".to_owned()]
    );
    assert_eq!(main_session(&s, &mono, cx), main);
}

#[gpui::test]
fn a_failed_message_does_not_hold_back_the_next_one(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let first = say(&s, &mono, "one", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    fail_delivered(&s, session, &view, "Something broke", cx);
    assert_eq!(stored(&s, &first).unwrap().status, ThreadStatus::Failed);
    assert!(
        outbox_of(&s, &mono, cx)
            .iter()
            .any(|m| m.text == "one" && m.error.is_some()),
        "the failed message waits for Retry or Dismiss"
    );

    // A new message is delivered at once and is not shown as queued behind the failed one.
    let second = say(&s, &mono, "two", cx);
    assert_eq!(
        launched(&view, cx),
        vec!["one".to_owned(), "two".to_owned()]
    );
    let row = stored(&s, &second).unwrap();
    assert_eq!(row.status, ThreadStatus::Running);
    assert!(!body_of(&row).queued);
    during_turn(&view, &[("assistant", "second answer")], cx);
    finish(&s, &mono, session, &view, cx);
    assert_eq!(
        body_of(&stored(&s, &second).unwrap()).reply.as_deref(),
        Some("second answer")
    );
    // The failed one is still there to retry, and still counts.
    assert_eq!(stored(&s, &first).unwrap().status, ThreadStatus::Failed);
    assert_eq!(counts(&s, &mono, cx).failed, 1);
}

#[gpui::test]
fn retry_sends_the_message_again_and_its_answer_lands_in_the_same_row(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "one", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    fail_delivered(&s, session, &view, "Something broke", cx);
    assert_eq!(stored(&s, &chat).unwrap().status, ThreadStatus::Failed);
    // The message is back in the outbox under a new id, and the row follows it.
    let back = outbox_of(&s, &mono, cx)
        .into_iter()
        .find(|m| m.text == "one")
        .expect("the failed message is queued again");
    assert_ne!(chat_id_of(&back.id), chat);
    assert_eq!(
        stored(&s, &chat).unwrap().source_ref.as_deref(),
        Some(back.id.as_str())
    );

    s.manager.update(cx, |m, cx| m.chat_retry(&mono, &chat, cx));
    cx.run_until_parked();
    assert_eq!(
        launched(&view, cx),
        vec!["one".to_owned(), "one".to_owned()]
    );
    let row = stored(&s, &chat).unwrap();
    assert_eq!(row.status, ThreadStatus::Running);
    assert!(!body_of(&row).queued);
    assert_eq!(counts(&s, &mono, cx).failed, 0);

    during_turn(&view, &[("assistant", "worked this time")], cx);
    finish(&s, &mono, session, &view, cx);
    let row = stored(&s, &chat).unwrap();
    assert_eq!(row.status, ThreadStatus::Done);
    assert_eq!(
        body_of(&row).reply.as_deref(),
        Some("worked this time"),
        "the retried turn answers into the row of the first try"
    );
    let chats: Vec<_> = channel(&s, &mono)
        .into_iter()
        .filter(|row| row.source == ThreadSource::Chat)
        .collect();
    assert_eq!(chats.len(), 1, "no second row was made for the retry");
}

#[gpui::test]
fn a_retried_turn_that_fails_again_can_be_retried_again(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "one", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    for _ in 0..2 {
        fail_delivered(&s, session, &view, "Something broke", cx);
        assert_eq!(stored(&s, &chat).unwrap().status, ThreadStatus::Failed);
        s.manager.update(cx, |m, cx| m.chat_retry(&mono, &chat, cx));
        cx.run_until_parked();
        assert_eq!(stored(&s, &chat).unwrap().status, ThreadStatus::Running);
    }
    during_turn(&view, &[("assistant", "third time")], cx);
    finish(&s, &mono, session, &view, cx);
    assert_eq!(
        body_of(&stored(&s, &chat).unwrap()).reply.as_deref(),
        Some("third time")
    );
}

#[gpui::test]
fn dismiss_gives_up_on_a_failed_message_and_clears_its_failed_count(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    // The turn never started: the message is still in the outbox with its error.
    let chat = say(&s, &mono, "one", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    fail(&s, session, &view, "Something broke", cx);
    assert_eq!(counts(&s, &mono, cx).failed, 1);
    assert!(outbox_of(&s, &mono, cx).iter().any(|m| m.text == "one"));

    s.manager
        .update(cx, |m, cx| m.chat_dismiss(&mono, &chat, cx));
    cx.run_until_parked();
    let row = stored(&s, &chat).unwrap();
    assert_eq!(row.status, ThreadStatus::Done);
    assert_eq!(body_of(&row).reply.as_deref(), Some(""));
    assert_eq!(counts(&s, &mono, cx).failed, 0);
    assert!(
        outbox_of(&s, &mono, cx).iter().all(|m| m.text != "one"),
        "the message left the outbox"
    );
    // It was not sent again, and a new message still goes through.
    say(&s, &mono, "two", cx);
    assert_eq!(
        launched(&view, cx),
        vec!["one".to_owned(), "two".to_owned()]
    );
    // A row that is not failed is not touched.
    s.manager
        .update(cx, |m, cx| m.chat_dismiss(&mono, &chat, cx));
    assert_eq!(stored(&s, &chat).unwrap().status, ThreadStatus::Done);
}

#[gpui::test]
fn a_message_under_a_usage_limit_shows_limit_and_can_be_dismissed(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "first", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    finish(&s, &mono, session, &view, cx);
    view.update(cx, |v, _| v.settings.usage_limit = Some(Default::default()));
    let chat = say(&s, &mono, "blocked", cx);
    // Not delivered, and not shown as "Working" forever.
    assert_eq!(launched(&view, cx), vec!["first".to_owned()]);
    assert_eq!(
        stored_status_in_memory(&s, &mono, &chat, cx),
        ThreadStatus::Limit
    );
    assert_eq!(counts(&s, &mono, cx).limited, 1);

    s.manager
        .update(cx, |m, cx| m.chat_dismiss(&mono, &chat, cx));
    cx.run_until_parked();
    assert_eq!(stored(&s, &chat).unwrap().status, ThreadStatus::Done);
    assert_eq!(counts(&s, &mono, cx).limited, 0);
    assert!(outbox_of(&s, &mono, cx).iter().all(|m| m.text != "blocked"));
}

fn stored_status_in_memory(
    s: &Setup,
    mono: &str,
    chat: &str,
    cx: &mut TestAppContext,
) -> ThreadStatus {
    cx.update(|cx| s.manager.read(cx).thread_row(mono, chat))
        .expect("the row is known")
        .status
}

#[gpui::test]
fn the_question_of_a_chat_row_is_answered_in_the_main_session_view(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "deploy it", cx);
    let main_id = stored_main(&s, &mono).unwrap().id;
    s.manager.update(cx, |m, cx| {
        m.active = Some(mono.clone());
        m.chat_open_session(&mono, cx)
    });
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| s.manager.read(cx).open_thread_id()),
        Some(main_id),
        "the page shows the main session, where its approval and question cards are"
    );
    assert!(threads_only(&s, &mono).is_empty());
}

#[gpui::test]
fn a_card_that_names_the_main_session_lands_in_a_thread_not_its_transcript(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "show me options", cx);
    let main = main_session(&s, &mono, cx);
    let view = main_view(&s, &mono, cx);
    let rows_before = cx.update(|cx| view.read(cx).mono_rows(cx).len());
    // The agent makes a card without opening a thread: it becomes a thread of its own.
    call(
        &s,
        main,
        "card",
        "chat.card",
        json!({"type": "habit", "name": "Report", "instructions": "Report builds", "schedule": {"kind": "daily", "time": "09:00"}}),
        cx,
    )
    .unwrap();
    cx.run_until_parked();
    assert_eq!(threads_only(&s, &mono).len(), 1, "a new root thread has it");
    assert_eq!(
        cx.update(|cx| view.read(cx).mono_rows(cx).len()),
        rows_before
    );

    // A choice answered from a card of the main session starts a thread too, and never reaches
    // the main session.
    s.manager.update(cx, |m, cx| {
        m.card_action_in(
            &mono,
            Some(main),
            &json!({"type": "choice", "text": "Take B"}),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(launched(&view, cx), vec!["show me options".to_owned()]);
    assert_eq!(threads_only(&s, &mono).len(), 2);
}

#[gpui::test]
fn a_choices_card_from_the_main_session_is_refused_with_a_way_out(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "show me options", cx);
    let main = main_session(&s, &mono, cx);
    let error = call(
        &s,
        main,
        "card",
        "chat.card",
        json!({"type": "choices", "options": ["A", "B"]}),
        cx,
    )
    .unwrap_err();
    assert!(error.contains("plain text"), "{error}");
    assert!(error.contains("threads.open"), "{error}");
    cx.run_until_parked();
    assert!(
        threads_only(&s, &mono).is_empty(),
        "no thread is made for a refused card"
    );
    let held = cx.update(|cx| {
        s.manager
            .read(cx)
            .roster
            .get(&mono)
            .unwrap()
            .held_posts
            .len()
    });
    assert_eq!(held, 0);

    // Still refused after threads.open: its answer would go to the opened thread's agent, which
    // never asked.
    call(
        &s,
        main,
        "open",
        "threads.open",
        json!({"title": "Ask", "brief": "Ask the user"}),
        cx,
    )
    .unwrap();
    let error = call(
        &s,
        main,
        "card2",
        "chat.card",
        json!({"type": "choices", "options": ["A"]}),
        cx,
    )
    .unwrap_err();
    assert!(error.contains("threads.open"), "{error}");
}

#[gpui::test]
fn a_card_made_after_threads_open_goes_to_the_opened_thread(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "plan", cx);
    let main = main_session(&s, &mono, cx);
    let opened = call(
        &s,
        main,
        "open",
        "threads.open",
        json!({"title": "Plan", "brief": "Make a plan"}),
        cx,
    )
    .unwrap();
    let thread = opened["threadId"].as_str().unwrap().to_owned();
    call(
        &s,
        main,
        "card",
        "chat.card",
        json!({"type": "habit", "name": "Report", "instructions": "Report builds", "schedule": {"kind": "daily", "time": "09:00"}}),
        cx,
    )
    .unwrap();
    cx.run_until_parked();
    assert_eq!(threads_only(&s, &mono).len(), 1, "no second thread");
    let held = cx.update(|cx| {
        s.manager
            .read(cx)
            .roster
            .get(&mono)
            .unwrap()
            .held_posts
            .iter()
            .any(|post| post.thread == thread)
    });
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&thread))
        .unwrap();
    let thread_view = cx.update(|cx| s.manager.read(cx).chats.get(&session).cloned().unwrap());
    let posted = cx.update(|cx| {
        thread_view
            .read(cx)
            .mono_rows(cx)
            .iter()
            .any(|row| row.role == "mono-card")
    });
    assert!(
        held || posted,
        "the card is held for, or posted in, the opened thread"
    );
}

#[gpui::test]
fn only_the_main_session_opens_threads_or_sends_into_them(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "start", cx);
    let main = main_session(&s, &mono, cx);
    let opened = call(
        &s,
        main,
        "open",
        "threads.open",
        json!({"title": "Work", "brief": "Do the work"}),
        cx,
    )
    .unwrap();
    let thread = opened["threadId"].as_str().unwrap().to_owned();
    cx.run_until_parked();
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&thread))
        .unwrap();
    let before = threads_only(&s, &mono).len();
    for (request, action, input) in [
        (
            "o",
            "threads.open",
            json!({"title": "More", "brief": "More work"}),
        ),
        (
            "s",
            "threads.send",
            json!({"threadId": thread, "prompt": "to myself"}),
        ),
    ] {
        let error = call(&s, session, request, action, input, cx).unwrap_err();
        assert!(error.contains("main channel"), "{action}: {error}");
    }
    assert_eq!(threads_only(&s, &mono).len(), before, "no thread was made");
    // A thread's agent may still look at the threads.
    let listed = call(&s, session, "l", "threads.list", json!({}), cx).unwrap();
    assert_eq!(listed["count"], 1);
    let read = call(
        &s,
        session,
        "r",
        "threads.read",
        json!({"threadId": thread}),
        cx,
    )
    .unwrap();
    assert_eq!(read["threadId"], thread);
}

#[gpui::test]
fn monos_send_makes_a_thread_only_when_a_reply_is_expected_and_seeds_it(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let other = add_mono(&s, "Other", ChatType::Threads, cx);
    say(&s, &mono, "ask the other one about the release", cx);
    let main = main_session(&s, &mono, cx);
    call(
        &s,
        main,
        "quiet",
        "monos.send",
        json!({"mono": other, "message": "Fire and forget", "notifyOnReply": false}),
        cx,
    )
    .unwrap();
    cx.run_until_parked();
    assert!(
        threads_only(&s, &mono).is_empty(),
        "no reply is expected, so no thread is made"
    );

    call(
        &s,
        main,
        "loud",
        "monos.send",
        json!({"mono": other, "message": "When is the release?", "notifyOnReply": true}),
        cx,
    )
    .unwrap();
    cx.run_until_parked();
    let made = threads_only(&s, &mono);
    assert_eq!(made.len(), 1, "the reply has a thread to come back to");
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&made[0].id))
        .unwrap();
    let thread_view = cx.update(|cx| s.manager.read(cx).chats.get(&session).cloned().unwrap());
    assert!(
        launched(&thread_view, cx).is_empty(),
        "the seed starts no turn"
    );
    let seed = posted_text(&thread_view, cx);
    assert!(
        seed.contains("ask the other one about the release"),
        "{seed}"
    );
    assert!(seed.contains("When is the release?"), "{seed}");
}

#[gpui::test]
fn a_thread_made_for_a_launch_is_seeded_with_the_request_and_the_users_message(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "fix the build", cx);
    let thread = launch_home_for(&s, &mono, "Fix build", "Fix the failing CI job", cx).unwrap();
    cx.run_until_parked();
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&thread))
        .expect("the thread has a session");
    let view = cx.update(|cx| s.manager.read(cx).chats.get(&session).cloned().unwrap());
    assert!(launched(&view, cx).is_empty(), "the seed starts no turn");
    let seed = posted_text(&view, cx);
    assert!(seed.contains("fix the build"), "{seed}");
    assert!(seed.contains("Fix the failing CI job"), "{seed}");
    // Without a request, the title says what the work is.
    let (s2, mono2) = make(cx, ChatType::Threads);
    say(&s2, &mono2, "hello", cx);
    let thread = launch_home(&s2, &mono2, "Delegated task", cx).unwrap();
    cx.run_until_parked();
    let session = cx
        .update(|cx| s2.manager.read(cx).session_of_thread(&thread))
        .unwrap();
    let view = cx.update(|cx| s2.manager.read(cx).chats.get(&session).cloned().unwrap());
    assert!(posted_text(&view, cx).contains("Delegated task"));
}

#[gpui::test]
fn the_main_session_is_asked_for_a_checkpoint_near_its_limit_and_threads_are_not(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "hello", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    view.update(cx, |v, _| v.set_context_for_test(95, 100));
    during_turn(&view, &[("assistant", "hi")], cx);
    finish(&s, &mono, session, &view, cx);
    let asked = launched(&view, cx);
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[1].starts_with("[Checkpoint]"), "{asked:?}");
    // It is the app's own turn: no chat row, and the user's row keeps its answer.
    assert_eq!(
        channel(&s, &mono)
            .iter()
            .filter(|row| row.source == ThreadSource::Chat)
            .count(),
        1
    );
    // It is asked once per climb.
    finish(&s, &mono, session, &view, cx);
    assert_eq!(launched(&view, cx).len(), 2);
}

#[gpui::test]
fn forgetting_a_mono_clears_its_main_turns(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "hello", cx);
    let main = main_session(&s, &mono, cx);
    call(&s, main, "m1", "monos.list", json!({}), cx).unwrap();
    s.manager.update(cx, |m, _| {
        m.threads.nudges.insert((main, "left".into()), NUDGE_TEXT);
        assert!(m.threads.main_turns.contains_key(&main));
    });
    s.manager.update(cx, |m, cx| m.remove_mono(&mono, cx));
    cx.run_until_parked();
    cx.update(|cx| {
        let m = s.manager.read(cx);
        assert!(!m.threads.main_turns.contains_key(&main));
        assert!(m.threads.nudges.keys().all(|(session, _)| *session != main));
        assert!(m.threads.chat_rows.is_empty());
    });
}

#[gpui::test]
fn the_seed_of_a_thread_made_for_a_launch_starts_no_turn_and_reaches_the_report_turn(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "fix the build", cx);
    let main = main_session(&s, &mono, cx);
    let thread = launch_home_for(&s, &mono, "Fix build", "Fix the failing CI job", cx).unwrap();
    cx.run_until_parked();
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&thread))
        .expect("the thread has a session");
    let view = cx.update(|cx| s.manager.read(cx).chats.get(&session).cloned().unwrap());

    // Nothing runs in the thread and nothing is waiting to: no turn, no in-flight message, no
    // queued message, and the row does not claim to be working.
    assert!(launched(&view, cx).is_empty());
    cx.update(|cx| {
        let m = s.manager.read(cx);
        assert!(!m.inflight.contains_key(&session));
        assert!(!view.read(cx).busy);
        assert!(
            m.roster
                .get(&mono)
                .unwrap()
                .outbox
                .iter()
                .all(|q| q.thread.as_deref() != Some(thread.as_str()))
        );
        assert_ne!(
            m.thread_row(&mono, &thread).unwrap().status,
            ThreadStatus::Running
        );
    });
    // The context is already in the thread's conversation as a quiet post.
    let rows = cx.update(|cx| view.read(cx).mono_rows(cx).to_vec());
    assert!(
        rows.iter().any(|row| row.role == "mono-system"
            && row.text.contains("Fix the failing CI job")
            && row.text.contains("fix the build")
            && row.text.contains("Do not start this work yourself")),
        "{rows:?}"
    );

    // The completion report is the thread's first turn, and the seed is read before it.
    finish(&s, &mono, main, &main_view(&s, &mono, cx), cx);
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&mono).unwrap().launches.push(launch_of(
            9_300,
            main,
            Some(thread.clone()),
        ));
    });
    s.manager.update(cx, |m, cx| m.check_completions(cx));
    cx.run_until_parked();
    let asked = launched(&view, cx);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].starts_with("[Delegated work completed]"),
        "{asked:?}"
    );
    // The seed is still ahead of the report in what the provider reads.
    assert!(
        posted_text(&view, cx).contains("Fix the failing CI job"),
        "the seed stays in the thread's conversation"
    );
}

/// The channel of `mono` drawn, with the rows the store has now.
fn drawn(s: &Setup, mono: &str, cx: &mut TestAppContext) -> VisualTestContext {
    // A new Mono opens its settings over the channel, which would take the clicks.
    settled(s, cx);
    reload(s, mono, cx);
    panel(s, mono, cx);
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(&mut visual);
    visual.run_until_parked();
    visual.run_until_parked();
    visual
}

#[gpui::test]
fn the_retry_button_of_a_failed_row_sends_it_again_into_the_same_row(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "one", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    fail_delivered(&s, session, &view, "Something broke", cx);
    assert_eq!(counts(&s, &mono, cx).failed, 1);
    let mut visual = drawn(&s, &mono, cx);
    assert!(visual.debug_bounds("chat-dismiss").is_some());
    let button = bounds_of(&mut visual, "chat-retry");
    click(&mut visual, button);
    visual.run_until_parked();
    assert_eq!(
        launched(&view, cx),
        vec!["one".to_owned(), "one".to_owned()]
    );
    assert_eq!(stored(&s, &chat).unwrap().status, ThreadStatus::Running);
    assert_eq!(counts(&s, &mono, cx).failed, 0);
    during_turn(&view, &[("assistant", "worked")], cx);
    finish(&s, &mono, session, &view, cx);
    assert_eq!(
        body_of(&stored(&s, &chat).unwrap()).reply.as_deref(),
        Some("worked"),
        "the answer lands in the row that was clicked"
    );
}

#[gpui::test]
fn the_dismiss_button_of_a_failed_row_settles_it_and_clears_the_failed_count(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "one", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    fail(&s, session, &view, "Something broke", cx);
    assert_eq!(counts(&s, &mono, cx).failed, 1);
    let mut visual = drawn(&s, &mono, cx);
    let button = bounds_of(&mut visual, "chat-dismiss");
    click(&mut visual, button);
    visual.run_until_parked();
    let row = stored(&s, &chat).unwrap();
    assert_eq!(row.status, ThreadStatus::Done);
    assert_eq!(counts(&s, &mono, cx).failed, 0);
    assert!(outbox_of(&s, &mono, cx).iter().all(|m| m.text != "one"));
}

#[gpui::test]
fn the_open_button_of_a_row_that_needs_input_opens_the_main_session(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "deploy it", cx);
    let main_id = stored_main(&s, &mono).unwrap().id;
    {
        let db = locked(&s.store).unwrap();
        let conn = core_threads::open(&db).unwrap();
        assert!(
            core_threads::finish_chat(&conn, &chat, "Shall I go on?", ThreadStatus::NeedsInput, 9)
                .unwrap()
        );
    }
    s.manager.update(cx, |m, _| m.active = Some(mono.clone()));
    let mut visual = drawn(&s, &mono, cx);
    let button = bounds_of(&mut visual, "chat-open-session");
    click(&mut visual, button);
    visual.run_until_parked();
    assert_eq!(
        cx.update(|cx| s.manager.read(cx).open_thread_id()),
        Some(main_id)
    );
}

#[gpui::test]
fn retry_of_a_failed_message_still_in_the_outbox_resends_it_under_its_own_id(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "one", cx);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    // The turn failed before the provider took the message: it is still in the outbox, with
    // its error, under the id the row was made from.
    fail(&s, session, &view, "Something broke", cx);
    let waiting = outbox_of(&s, &mono, cx)
        .into_iter()
        .find(|m| m.text == "one")
        .expect("the message is still in the outbox");
    assert!(waiting.error.is_some());
    assert_eq!(chat_id_of(&waiting.id), chat);
    assert!(
        !cx.update(|cx| view.read(cx).mono_delivered().contains(&waiting.id)),
        "a message the provider never took is not in the delivered set"
    );

    s.manager.update(cx, |m, cx| m.chat_retry(&mono, &chat, cx));
    cx.run_until_parked();
    assert_eq!(
        launched(&view, cx),
        vec!["one".to_owned(), "one".to_owned()],
        "the delivered set does not refuse it"
    );
    let again: Vec<_> = outbox_of(&s, &mono, cx)
        .into_iter()
        .filter(|m| m.text == "one")
        .collect();
    assert_eq!(again.len(), 1, "no copy was made");
    assert_eq!(again[0].id, waiting.id);
    assert!(again[0].error.is_none());
    assert_eq!(stored(&s, &chat).unwrap().status, ThreadStatus::Running);
    during_turn(&view, &[("assistant", "now it works")], cx);
    finish(&s, &mono, session, &view, cx);
    assert_eq!(
        body_of(&stored(&s, &chat).unwrap()).reply.as_deref(),
        Some("now it works")
    );
}

#[gpui::test]
fn a_late_answer_of_a_carrier_with_no_stored_alias_still_makes_its_row(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let files = vec!["/tmp/zptah-test/late.png".to_owned()];
    let first_message = s
        .manager
        .update(cx, |m, cx| {
            m.submit_chat(&mono, "one".into(), files.clone(), cx)
        })
        .expect("the message was queued");
    cx.run_until_parked();
    let first = chat_id_of(&first_message);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    fail_delivered(&s, session, &view, "Something broke", cx);
    let carrier = outbox_of(&s, &mono, cx)
        .into_iter()
        .find(|m| m.text == "one")
        .expect("the failed message is queued again")
        .id;
    // The crash window: the outbox (saved through the roster) has the carrier, but the alias
    // (a separate write) never reached the store, so nothing names `chat-<carrier>`.
    s.manager.update(cx, |m, _| {
        m.threads.chat_aliases.remove(&carrier);
    });
    assert!(stored(&s, &chat_id_of(&carrier)).is_none());

    s.manager
        .update(cx, |m, cx| m.queue_changed(&mono, &carrier, false, cx));
    cx.run_until_parked();
    during_turn(&view, &[("assistant", "a late answer")], cx);
    finish(&s, &mono, session, &view, cx);

    let made = stored(&s, &chat_id_of(&carrier)).expect("the answer was not dropped");
    assert_eq!(made.status, ThreadStatus::Done);
    assert_eq!(made.root_excerpt, "one");
    let body = body_of(&made);
    assert_eq!(body.text, "one");
    assert_eq!(
        body.attachments, files,
        "a later Retry of the recovered row sends the files again"
    );
    assert_eq!(body.reply.as_deref(), Some("a late answer"));
    assert!(
        channel(&s, &mono).iter().any(|row| row.id == made.id),
        "the answer is shown in the channel"
    );
    // The first try's row stays settled for Retry or Dismiss, as after a restart.
    assert_eq!(stored(&s, &first).unwrap().status, ThreadStatus::Failed);
}

#[gpui::test]
fn retry_of_a_row_whose_message_left_the_outbox_sends_its_attachments_again(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let files = vec!["/tmp/zptah-test/a.png".to_owned(), "/tmp/b.txt".to_owned()];
    let message = s
        .manager
        .update(cx, |m, cx| {
            m.submit_chat(&mono, "look".into(), files.clone(), cx)
        })
        .expect("queued");
    cx.run_until_parked();
    let chat = chat_id_of(&message);
    assert_eq!(body_of(&stored(&s, &chat).unwrap()).attachments, files);
    let (session, view) = (main_session(&s, &mono, cx), main_view(&s, &mono, cx));
    fail_delivered(&s, session, &view, "Something broke", cx);
    // The restart case: the message is no longer in the outbox, only the row is left.
    let carrier = outbox_of(&s, &mono, cx)
        .into_iter()
        .find(|m| m.text == "look")
        .unwrap()
        .id;
    s.manager
        .update(cx, |m, cx| m.queue_changed(&mono, &carrier, true, cx));

    s.manager.update(cx, |m, cx| m.chat_retry(&mono, &chat, cx));
    cx.run_until_parked();
    let sent = cx.update(|cx| {
        let m = s.manager.read(cx);
        // The message is in the outbox until the provider takes it, and in flight meanwhile.
        let mut all: Vec<_> = m.roster.get(&mono).unwrap().outbox.clone();
        all.extend(m.inflight.get(&session).cloned());
        let mut again: Vec<_> = all
            .into_iter()
            .filter(|m| m.text == "look" && m.id != carrier)
            .map(|m| (m.id, m.attachments))
            .collect();
        again.dedup();
        again
    });
    assert_eq!(sent.len(), 1, "one new message was sent");
    assert_eq!(sent[0].1, files);
}

#[gpui::test]
fn a_chat_row_without_attachments_keeps_its_stored_json_unchanged(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let chat = say(&s, &mono, "plain", cx);
    let json = stored(&s, &chat).unwrap().root_body.unwrap();
    assert!(!json.contains("attachments"), "{json}");
}

#[gpui::test]
fn tool_rows_of_any_kind_count_toward_the_main_nudge(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "dig in", cx);
    let main = main_session(&s, &mono, cx);
    let view = main_view(&s, &mono, cx);
    // A chain of Bash and Read calls, none of them an app call.
    let chain: Vec<(&str, &str)> = (0..MAIN_NUDGE_TOOL_CALLS)
        .map(|_| ("tool", "Bash ls"))
        .collect();
    during_turn(&view, &chain, cx);
    s.manager.update(cx, |m, cx| m.thread_changed(main, cx));
    cx.run_until_parked();
    let nudged = call(&s, main, "first", "monos.list", json!({}), cx).unwrap();
    assert_eq!(
        nudged["nudge"], NUDGE_TEXT,
        "the first app call after a long chain carries the nudge"
    );
}

#[gpui::test]
fn a_context_compaction_row_is_not_counted_toward_the_main_nudge(cx: &mut TestAppContext) {
    use monocode_core::tool::{ToolCall, ToolState};
    let (s, mono) = make(cx, ChatType::Threads);
    say(&s, &mono, "dig in", cx);
    let main = main_session(&s, &mono, cx);
    let view = main_view(&s, &mono, cx);
    let mut compaction = ToolCall::new("c", "contextCompaction");
    compaction.state = ToolState::Completed;
    let compaction = serde_json::to_string(&compaction).unwrap();
    // One short of the limit in real calls, then a compaction row: it must not tip the count.
    let mut chain: Vec<(&str, &str)> = (0..MAIN_NUDGE_TOOL_CALLS - 1)
        .map(|_| ("tool", "Bash ls"))
        .collect();
    chain.push(("tool", compaction.as_str()));
    during_turn(&view, &chain, cx);
    s.manager.update(cx, |m, cx| m.thread_changed(main, cx));
    cx.run_until_parked();
    let answer = call(&s, main, "first", "monos.list", json!({}), cx).unwrap();
    assert!(
        answer.get("nudge").is_none(),
        "a compaction row is no tool call of the agent: {answer}"
    );
}

/// Whether `text` was queued for, or sent into, thread `thread` of Mono `mono`.
fn thread_was_told(
    s: &Setup,
    mono: &str,
    thread: &str,
    session: i64,
    view: &Entity<Conversation>,
    text: &str,
    cx: &mut TestAppContext,
) -> bool {
    let queued =
        cx.update(|cx| {
            let m = s.manager.read(cx);
            m.roster.get(mono).unwrap().outbox.iter().any(|message| {
                message.thread.as_deref() == Some(thread) && message.text.contains(text)
            }) || m
                .inflight
                .get(&session)
                .is_some_and(|message| message.text.contains(text))
        });
    queued || launched(view, cx).iter().any(|sent| sent.contains(text))
}

#[gpui::test]
fn a_threads_monos_approval_card_shows_in_the_asking_thread_and_its_answer_goes_back_there(
    cx: &mut TestAppContext,
) {
    use monocode_core::mono::autonomy::{self, Level};
    use monocode_core::mono::browser::trust::approval::{self, UserAnswer};
    let (s, mono) = make(cx, ChatType::Threads);
    cx.executor().allow_parking();
    say(&s, &mono, "set up a digest", cx);
    let main = main_session(&s, &mono, cx);
    let opened = call(
        &s,
        main,
        "open",
        "threads.open",
        json!({"title": "Digest", "brief": "Add the digest habit"}),
        cx,
    )
    .expect("threads.open needs no approval at the default level");
    let thread = opened["threadId"].as_str().unwrap().to_owned();
    cx.run_until_parked();
    let session = cx
        .update(|cx| s.manager.read(cx).session_of_thread(&thread))
        .unwrap();
    let thread_view = cx.update(|cx| s.manager.read(cx).chats.get(&session).cloned().unwrap());
    s.manager.update(cx, |m, cx| {
        m.set_autonomy(&mono, |a| a.level = Level::Propose, cx)
    });
    let habit = json!({"name":"Digest","instructions":"Summarize changes","schedule":{"kind":"daily","time":"09:00"}});
    let reply = call(&s, session, "propose", "habits.add", habit, cx).unwrap();
    assert_eq!(reply["status"], "waitingForApproval");
    let card = reply["approvalId"].as_str().unwrap().to_owned();
    let queue = approval::queue_for(&mono);
    super::autonomy_tests::wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    assert_eq!(
        queue
            .pending()
            .iter()
            .find(|c| c.id == card)
            .unwrap()
            .session_id,
        autonomy::CARD_SESSION
    );
    // The card shows in the thread whose call asked, and only there.
    super::autonomy_tests::wait_for(cx, |cx| {
        thread_view.read_with(cx, |v, _| {
            v.browser_surface().cards.iter().any(|c| c.id == card)
        })
    });
    let main_view = main_view(&s, &mono, cx);
    assert!(
        main_view.read_with(cx, |v, _| v.browser_surface().cards.is_empty()),
        "the main channel does not show a thread's card"
    );
    // Declined: nothing is added and the thread that asked is told.
    assert!(queue.answer(&card, UserAnswer::Deny));
    super::autonomy_tests::wait_for(cx, |cx| {
        thread_was_told(
            &s,
            &mono,
            &thread,
            session,
            &thread_view,
            "Not approved: habits.add",
            cx,
        )
    });
    let reports = cx.update(|cx| {
        s.manager
            .read(cx)
            .roster
            .get(&mono)
            .unwrap()
            .pending_reports
            .clone()
    });
    assert!(
        reports.is_empty(),
        "a Threads Mono never reads pending_reports: {reports:?}"
    );
    assert!(
        cx.update(|cx| s.manager.read(cx).autonomy_card_sessions.is_empty()),
        "the answered card forgets its session"
    );
}
