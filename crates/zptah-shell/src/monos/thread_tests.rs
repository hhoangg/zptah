//! Per-thread dispatch, unread and status, reset, deletion and the thread-aware lookups of the
//! Monos (spec 12.2). Every body is written once and runs for both chat types (V3): a Single Mono
//! is a Mono with one permanent thread, so its expected target is always that thread; a Threads
//! Mono follows section 7. A fake provider keeps every send in the view (`test_hold_launches`), so
//! nothing here starts a process, waits on a clock or reads the real homes.
use super::browser_tests::Fake;
use super::tests::{Setup, call_from, setup};
use super::*;
use crate::agent_dock::AgentDock;
use crate::agent_dock::model::SeatId;
use crate::agent_dock::settings::DockPrefs;
use crate::agent_dock::status::{Badge, DockState};
use crate::conversation::browser_cards::BrowserAction;
use gpui::TestAppContext;
use monocode_core::mono::browser::copy::{ActionDesc, CardFacts};
use monocode_core::mono::browser::risk::Category;
use monocode_core::mono::browser::trust::approval::{self, UserAnswer};
use monocode_core::mono::{
    ChatType,
    threads::{self as core_threads, MonoThread, ThreadStatus},
};
use serde_json::json;
use std::sync::{Arc, Mutex as StdMutex};

const BOTH: [ChatType; 2] = [ChatType::Single, ChatType::Threads];

/// A Mono of `chat_type` in a running app. A Threads Mono is made next to the setup's Single one.
fn make(cx: &mut TestAppContext, chat_type: ChatType) -> (Setup, String) {
    let s = setup(cx);
    s.manager.update(cx, |m, _| {
        m.hold_new_chats = true;
        m.keep_idle_threads = true;
    });
    let single = cx.update(|cx| s.manager.read(cx).open_chat(&s.id).unwrap());
    single.update(cx, |v, _| v.test_hold_launches_running());
    if chat_type == ChatType::Single {
        let id = s.id.clone();
        return (s, id);
    }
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
    let id = cx.update(|cx| {
        s.manager
            .read(cx)
            .roster
            .monos
            .iter()
            .find(|m| m.chat_type == ChatType::Threads)
            .unwrap()
            .id
            .clone()
    });
    (s, id)
}

fn views(s: &Setup, mono: &str, cx: &mut TestAppContext) -> Vec<(i64, Entity<Conversation>)> {
    cx.update(|cx| s.manager.read(cx).views_of(mono))
}

fn launched(view: &Entity<Conversation>, cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| view.read(cx).test_launched())
}

/// What the Mono's composer does: a message from the main composer.
fn submit(s: &Setup, mono: &str, text: &str, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, cx| {
        m.submit_main(mono, text.into(), Vec::new(), cx);
    });
    cx.run_until_parked();
}

fn thread_id(s: &Setup, session: i64, cx: &mut TestAppContext) -> Option<String> {
    cx.update(|cx| {
        s.manager
            .read(cx)
            .threads
            .live
            .get(&session)
            .and_then(|l| l.thread.clone())
    })
}

fn row_of(s: &Setup, session: i64) -> Option<MonoThread> {
    let db = locked(&s.store).unwrap();
    let conn = core_threads::open(&db)?;
    core_threads::by_session(&conn, session).unwrap()
}

fn rows_of(s: &Setup, mono: &str) -> Vec<MonoThread> {
    let db = locked(&s.store).unwrap();
    let Some(conn) = core_threads::open(&db) else {
        return Vec::new();
    };
    core_threads::page(&conn, mono, &Default::default(), None)
        .unwrap()
        .threads
}

fn session_exists(s: &Setup, session: i64) -> bool {
    locked(&s.store)
        .unwrap()
        .sessions()
        .unwrap()
        .iter()
        .any(|row| row.id == session)
}

/// The id a Mono's messages carry for a thread: a Single Mono's carry none.
fn message_thread(s: &Setup, mono: &str, session: i64, cx: &mut TestAppContext) -> Option<String> {
    let threads =
        cx.update(|cx| s.manager.read(cx).roster.get(mono).unwrap().chat_type == ChatType::Threads);
    thread_id(s, session, cx).filter(|_| threads)
}

/// The turn took what was queued for it and ended well, as the provider's turn does.
fn finish(
    s: &Setup,
    mono: &str,
    session: i64,
    view: &Entity<Conversation>,
    cx: &mut TestAppContext,
) {
    // Only the message this thread is running was taken: later ones still wait.
    let ids: Vec<String> = cx.update(|cx| {
        s.manager
            .read(cx)
            .inflight
            .get(&session)
            .map(|m| m.id.clone())
            .into_iter()
            .collect()
    });
    let _ = mono;
    view.update(cx, |v, _| {
        for id in &ids {
            v.mark_mono_delivered(id);
        }
        v.set_busy_for_test(false);
        v.set_status_for_test("Ready");
    });
    s.manager.update(cx, |m, cx| m.thread_changed(session, cx));
    cx.run_until_parked();
}

fn reply(view: &Entity<Conversation>, text: &str, cx: &mut TestAppContext) {
    view.update(cx, |v, cx| v.mono_post("assistant", text.into(), cx))
        .unwrap();
    cx.run_until_parked();
}

/// The permanent thread of a Single Mono, or the nth thread of a Threads Mono.
fn nth(s: &Setup, mono: &str, n: usize, cx: &mut TestAppContext) -> (i64, Entity<Conversation>) {
    views(s, mono, cx).remove(n)
}

#[gpui::test]
fn a_message_from_the_main_composer_dispatches_into_its_own_thread_only(cx: &mut TestAppContext) {
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        submit(&s, &mono, "first", cx);
        let all = views(&s, &mono, cx);
        assert_eq!(all.len(), 1, "{chat_type:?}");
        let (first_session, first) = all[0].clone();
        assert_eq!(
            launched(&first, cx),
            vec!["first".to_owned()],
            "{chat_type:?}"
        );
        // Another Mono's chat never hears of it.
        if chat_type == ChatType::Threads {
            let other = cx.update(|cx| s.manager.read(cx).open_chat(&s.id).unwrap());
            assert!(launched(&other, cx).is_empty());
        }

        submit(&s, &mono, "second", cx);
        let all = views(&s, &mono, cx);
        match chat_type {
            // Today's chat: one thread, so the second message stays queued behind the running turn.
            ChatType::Single => {
                assert_eq!(all.len(), 1);
                assert_eq!(launched(&first, cx), vec!["first".to_owned()]);
                let queued =
                    cx.update(|cx| s.manager.read(cx).roster.get(&mono).unwrap().outbox.len());
                assert!(queued >= 1);
            }
            // Each message of the main composer starts a thread of its own, in parallel.
            ChatType::Threads => {
                assert_eq!(all.len(), 2);
                let second = all.iter().find(|(id, _)| *id != first_session).unwrap();
                assert_eq!(launched(&second.1, cx), vec!["second".to_owned()]);
                assert_eq!(launched(&first, cx), vec!["first".to_owned()]);
                let inflight = cx.update(|cx| {
                    let m = s.manager.read(cx);
                    (
                        m.inflight.contains_key(&first_session),
                        m.inflight.contains_key(&second.0),
                    )
                });
                assert_eq!(inflight, (true, true), "both threads run at once");
                assert_ne!(
                    thread_id(&s, first_session, cx),
                    thread_id(&s, second.0, cx),
                    "two different threads"
                );
            }
        }
    }
}

#[gpui::test]
fn an_internal_message_waits_only_for_its_own_thread(cx: &mut TestAppContext) {
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        submit(&s, &mono, "a", cx);
        if chat_type == ChatType::Threads {
            submit(&s, &mono, "b", cx);
        }
        let all = views(&s, &mono, cx);
        let (a_session, a) = all[0].clone();
        let a_thread = message_thread(&s, &mono, a_session, cx);
        let notify = |s: &Setup, thread: Option<String>, text: &str, cx: &mut TestAppContext| {
            s.manager.update(cx, |m, cx| {
                m.enqueue_in(
                    &mono,
                    thread,
                    mono::new_id(),
                    text.into(),
                    Vec::new(),
                    true,
                    cx,
                );
            });
            cx.run_until_parked();
        };
        // A is busy: an internal message for A waits.
        notify(&s, a_thread.clone(), "report for a", cx);
        assert!(
            !launched(&a, cx).contains(&"report for a".to_owned()),
            "{chat_type:?}"
        );
        if chat_type == ChatType::Threads {
            // B is idle: its own internal message goes at once, whatever A is doing.
            let (b_session, b) = all.iter().find(|(id, _)| *id != a_session).unwrap().clone();
            let b_thread = thread_id(&s, b_session, cx);
            // B's turn ended; A's still runs.
            finish(&s, &mono, b_session, &b, cx);
            assert!(a.read_with(cx, |v, _| v.busy));
            notify(&s, b_thread, "report for b", cx);
            assert!(launched(&b, cx).contains(&"report for b".to_owned()));
            assert!(!launched(&a, cx).contains(&"report for b".to_owned()));
            assert!(!launched(&b, cx).contains(&"report for a".to_owned()));
        }
        // A's turn ends: now its message goes.
        finish(&s, &mono, a_session, &a, cx);
        assert!(
            launched(&a, cx).contains(&"report for a".to_owned()),
            "{chat_type:?}"
        );
    }
}

#[gpui::test]
fn a_thread_reply_is_unread_per_thread_and_opening_it_reads_it(cx: &mut TestAppContext) {
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        submit(&s, &mono, "ask", cx);
        let (session, view) = nth(&s, &mono, 0, cx);
        // Nobody is looking at the Mono.
        s.manager.update(cx, |m, cx| m.close(cx));
        finish(&s, &mono, session, &view, cx);
        reply(&view, "first answer", cx);
        let (summary, counts) = cx.update(|cx| {
            let m = s.manager.read(cx);
            (
                m.mono_summary(m.roster.get(&mono).unwrap(), cx),
                m.thread_counts(&mono),
            )
        });
        assert_eq!(summary.unread, 1, "{chat_type:?}");
        assert_eq!(counts.unread, 1, "{chat_type:?}");
        let row = row_of(&s, session).expect("the thread has a row");
        assert!(row.unread, "{chat_type:?}");
        assert_eq!(row.reply_count, 1);

        // A second reply: a Single Mono counts replies as it always did, a thread counts once.
        reply(&view, "second answer", cx);
        let (summary, counts) = cx.update(|cx| {
            let m = s.manager.read(cx);
            (
                m.mono_summary(m.roster.get(&mono).unwrap(), cx),
                m.thread_counts(&mono),
            )
        });
        assert_eq!(
            summary.unread,
            if chat_type == ChatType::Single { 2 } else { 1 }
        );
        assert_eq!(counts.unread, 1, "one unread thread either way");

        // The dock shows the same number.
        let monos = s.manager.clone();
        let dock = cx.update(|cx| cx.new(|cx| AgentDock::new(&monos, cx)));
        s.manager.update(cx, |m, _| {
            m.prefs.dock = DockPrefs {
                agent_dock: true,
                ..DockPrefs::default()
            };
            m.dock = Some(dock.clone());
        });
        cx.run_until_parked();
        let badge = cx.update(|cx| {
            dock.read(cx)
                .presentation()
                .seats
                .iter()
                .find(|seat| seat.id == SeatId::Mono(mono.clone()))
                .map(|seat| (seat.state, seat.badge))
        });
        assert_eq!(
            badge,
            Some((
                DockState::Idle,
                Badge::Count(if chat_type == ChatType::Single { 2 } else { 1 })
            )),
            "{chat_type:?}"
        );

        // Opening the thread reads it: the row, the counts and (Single) the phone's mark follow.
        s.manager.update(cx, |m, cx| m.thread_seen(session, cx));
        s.manager.update(cx, |m, cx| m.save(cx));
        cx.run_until_parked();
        let (mono_seen, counts) = cx.update(|cx| {
            let m = s.manager.read(cx);
            (
                m.roster.get(&mono).unwrap().seen_rows,
                m.thread_counts(&mono),
            )
        });
        let row = row_of(&s, session).unwrap();
        assert!(!row.unread);
        assert_eq!(counts.unread, 0);
        let rows = cx.update(|cx| view.read(cx).mono_rows(cx).len());
        assert_eq!(row.seen_rows as usize, rows);
        if chat_type == ChatType::Single {
            assert_eq!(
                mono_seen, rows,
                "the Single Mono keeps the phone's mark equal"
            );
        }
    }
}

#[gpui::test]
fn a_thread_status_follows_its_turn_and_the_counts_follow_the_status(cx: &mut TestAppContext) {
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        submit(&s, &mono, "work", cx);
        let (session, view) = nth(&s, &mono, 0, cx);
        let counts =
            |cx: &mut TestAppContext| cx.update(|cx| s.manager.read(cx).thread_counts(&mono));
        assert_eq!(
            counts(cx).running,
            1,
            "{chat_type:?}: a turn in flight is running"
        );
        assert_eq!(row_of(&s, session).unwrap().status, ThreadStatus::Running);

        // A question waits for the owner.
        view.update(cx, |v, _| v.settings.usage_limit = Some(Default::default()));
        s.manager.update(cx, |m, cx| m.thread_changed(session, cx));
        cx.run_until_parked();
        let c = counts(cx);
        assert_eq!((c.running, c.needs_input), (0, 1), "{chat_type:?}");
        assert_eq!(
            row_of(&s, session).unwrap().status,
            ThreadStatus::NeedsInput
        );

        // The turn ends with an error: the thread shows Failed until its next turn starts.
        view.update(cx, |v, _| {
            v.settings.usage_limit = None;
            v.set_busy_for_test(false);
            v.set_status_for_test("Something broke");
        });
        s.manager.update(cx, |m, cx| m.thread_changed(session, cx));
        cx.run_until_parked();
        let c = counts(cx);
        assert_eq!((c.needs_input, c.failed), (0, 1), "{chat_type:?}");
        assert_eq!(row_of(&s, session).unwrap().status, ThreadStatus::Failed);
    }
}

#[gpui::test]
fn startup_settles_a_running_thread_to_done(cx: &mut TestAppContext) {
    // Core settles `running` rows at load; the Monos then read the settled counts.
    let (s, mono) = make(cx, ChatType::Threads);
    submit(&s, &mono, "work", cx);
    let (session, _) = nth(&s, &mono, 0, cx);
    assert_eq!(row_of(&s, session).unwrap().status, ThreadStatus::Running);
    {
        let db = locked(&s.store).unwrap();
        monocode_core::mono::Roster::load(&db).unwrap();
    }
    assert_eq!(row_of(&s, session).unwrap().status, ThreadStatus::Done);
    s.manager.update(cx, |m, _| {
        m.threads.counts.clear();
        m.load_thread_counts();
    });
    let counts = cx.update(|cx| s.manager.read(cx).thread_counts(&mono));
    assert_eq!(counts.running, 0);
}

#[gpui::test]
fn resetting_a_single_mono_moves_its_permanent_thread_and_a_threads_mono_has_no_reset(
    cx: &mut TestAppContext,
) {
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        s.manager
            .update(cx, |m, _| m.cleanup = Arc::new(|_, _| Vec::new()));
        submit(&s, &mono, "hello", cx);
        let (old, view) = nth(&s, &mono, 0, cx);
        s.manager.update(cx, |m, cx| m.close(cx));
        finish(&s, &mono, old, &view, cx);
        reply(&view, "an answer", cx);
        let before = rows_of(&s, &mono);
        assert!(row_of(&s, old).unwrap().unread);

        let answer: Arc<StdMutex<Option<Result<serde_json::Value, String>>>> = Default::default();
        let slot = answer.clone();
        cx.update(|cx| {
            let task = s
                .manager
                .update(cx, |m, cx| m.mobile_reset(&mono, Some(false), cx));
            cx.spawn(async move |_| *slot.lock().unwrap() = Some(task.await))
                .detach();
        });
        cx.run_until_parked();
        let answer = answer.lock().unwrap().clone().expect("the reset answered");
        match chat_type {
            ChatType::Threads => {
                assert_eq!(answer, Err(reset::NO_RESET.to_owned()));
                assert_eq!(rows_of(&s, &mono), before, "nothing changed");
                assert!(session_exists(&s, old));
                assert_eq!(views(&s, &mono, cx).len(), 1);
                // The desktop has no entry for it either.
                let handle: gpui::AnyWindowHandle = s.window.into();
                handle
                    .update(cx, |_, w, cx| {
                        s.manager.update(cx, |m, cx| m.request_reset(&mono, w, cx))
                    })
                    .unwrap();
                cx.run_until_parked();
                assert!(cx.update(|cx| s.manager.read(cx).reset.is_none()));
            }
            ChatType::Single => {
                assert_eq!(answer, Ok(serde_json::Value::Null));
                let new = cx.update(|cx| s.manager.read(cx).roster.get(&mono).unwrap().session_id);
                let new = new.expect("a fresh conversation was made");
                let fresh = cx.update(|cx| s.manager.read(cx).open_chat(&mono).unwrap());
                assert_ne!(
                    fresh.entity_id(),
                    view.entity_id(),
                    "a new conversation view"
                );
                let rows = rows_of(&s, &mono);
                assert_eq!(rows.len(), 1, "still its one permanent thread");
                let row = &rows[0];
                assert_eq!(row.session_id, Some(new));
                assert_eq!(
                    (row.seen_rows, row.unread, row.status),
                    (0, false, ThreadStatus::Done)
                );
                let (seen, hidden) = cx.update(|cx| {
                    let m = s.manager.read(cx);
                    (
                        m.roster.get(&mono).unwrap().seen_rows,
                        m.roster.hidden_sessions.contains(&new),
                    )
                });
                assert_eq!(seen, 0);
                assert!(hidden, "a Single Mono's session stays in hidden_sessions");
                assert_eq!(
                    cx.update(|cx| s.manager.read(cx).thread_counts(&mono).unread),
                    0
                );
            }
        }
    }
}

#[gpui::test]
fn deleting_a_mono_ends_every_thread_deletes_its_rows_and_thread_sessions_and_keeps_a_single_chat(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        let fake = Arc::new(Fake::default());
        let ops = fake.clone();
        s.manager.update(cx, |m, _| m.browser_ui.use_fakes(ops));
        submit(&s, &mono, "one", cx);
        if chat_type == ChatType::Threads {
            submit(&s, &mono, "two", cx);
        }
        let sessions: Vec<i64> = views(&s, &mono, cx).iter().map(|(id, _)| *id).collect();
        assert_eq!(
            sessions.len(),
            if chat_type == ChatType::Single { 1 } else { 2 }
        );
        assert!(sessions.iter().all(|id| session_exists(&s, *id)));
        s.manager.update(cx, |m, cx| m.save(cx));
        cx.run_until_parked();
        assert_eq!(rows_of(&s, &mono).len(), sessions.len());

        s.manager.update(cx, |m, cx| m.remove_mono(&mono, cx));
        cx.run_until_parked();
        assert!(
            rows_of(&s, &mono).is_empty(),
            "{chat_type:?}: the rows are gone"
        );
        for session in &sessions {
            assert!(row_of(&s, *session).is_none());
            // A Threads Mono's thread sessions go; a Single Mono's chat session stays saved
            // and hidden, as the confirm copy says.
            assert_eq!(
                session_exists(&s, *session),
                chat_type == ChatType::Single,
                "{chat_type:?}: the session"
            );
        }
        if chat_type == ChatType::Single {
            cx.update(|cx| {
                let hidden = &s.manager.read(cx).roster.hidden_sessions;
                assert!(sessions.iter().all(|id| hidden.contains(id)));
            });
        }
        let stops = fake.stops.lock().unwrap().clone();
        for session in &sessions {
            assert!(
                stops.contains(&(mono.clone(), *session)),
                "{chat_type:?}: the browser conversation of {session} ended"
            );
        }
        cx.update(|cx| {
            let m = s.manager.read(cx);
            assert!(m.views_of(&mono).is_empty());
            assert!(sessions.iter().all(|id| !m.chats.contains_key(id)));
            assert!(m.thread_counts(&mono).running == 0);
        });
    }
}

#[gpui::test]
fn thread_sessions_are_known_to_is_mono_session_and_app_caller(cx: &mut TestAppContext) {
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        submit(&s, &mono, "one", cx);
        let (session, _) = nth(&s, &mono, 0, cx);
        s.manager.update(cx, |m, cx| m.save(cx));
        cx.run_until_parked();
        let stranger = {
            let db = locked(&s.store).unwrap();
            db.create("codex", &s.project).unwrap().id
        };
        let known = |cx: &mut TestAppContext, id: i64| {
            cx.update(|cx| s.manager.read(cx).is_mono_session(id))
        };
        assert!(known(cx, session), "{chat_type:?}: a live thread session");
        assert!(
            !known(cx, stranger),
            "{chat_type:?}: an ordinary session is not a Mono's"
        );
        // Hidden from the lists through the index: only a Single Mono's is also in hidden_sessions.
        let hidden = cx.update(|cx| s.manager.read(cx).roster.hidden_sessions.contains(&session));
        assert_eq!(hidden, chat_type == ChatType::Single, "{chat_type:?}");

        // The app tool resolves a thread session to its Mono.
        let listed = call_from(&s, session, "list", "monos.list", json!({}), cx)
            .try_recv()
            .unwrap();
        assert!(listed.is_ok(), "{chat_type:?}: {listed:?}");
        let refused = call_from(&s, stranger, "stranger", "monos.list", json!({}), cx)
            .try_recv()
            .unwrap();
        assert!(refused.is_err(), "{chat_type:?}");

        // A search hit opens the Mono and answers with the thread's own view.
        let handle: gpui::AnyWindowHandle = s.window.into();
        let opened = handle
            .update(cx, |_, w, cx| {
                s.manager
                    .update(cx, |m, cx| m.open_search_session(session, w, cx))
            })
            .unwrap();
        assert!(opened.is_some(), "{chat_type:?}");
        assert_eq!(
            cx.update(|cx| s.manager.read(cx).active.clone()).as_deref(),
            Some(mono.as_str())
        );

        // An unloaded thread is still found, through the `session_id` index.
        if chat_type == ChatType::Threads {
            s.manager.update(cx, |m, _| {
                m.drop_thread_view_for_test(session);
            });
            assert!(known(cx, session), "the index finds an unloaded thread");
            let owner = cx.update(|cx| {
                s.manager
                    .read(cx)
                    .mono_of_session(session)
                    .map(|m| m.id.clone())
            });
            assert_eq!(owner.as_deref(), Some(mono.as_str()));
            let listed = call_from(&s, session, "list-again", "monos.list", json!({}), cx)
                .try_recv()
                .unwrap();
            assert!(listed.is_ok(), "{listed:?}");
        }
    }
}

#[gpui::test]
fn a_thread_session_counts_for_the_peer_hop_limit(cx: &mut TestAppContext) {
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        // The message goes to a second Mono.
        let project = s.project.clone();
        let handle: gpui::AnyWindowHandle = s.window.into();
        handle
            .update(cx, |_, w, cx| {
                s.manager.update(cx, |m, cx| m.create(vec![project], w, cx))
            })
            .unwrap();
        cx.run_until_parked();
        let target = cx.update(|cx| {
            s.manager
                .read(cx)
                .roster
                .monos
                .iter()
                .find(|m| m.id != mono && m.id != s.id)
                .unwrap()
                .id
                .clone()
        });
        s.manager.update(cx, |m, _| {
            m.roster.get_mut(&target).unwrap().name = "Peer".into();
        });
        submit(&s, &mono, "go", cx);
        let (session, _) = nth(&s, &mono, 0, cx);
        s.manager.update(cx, |m, _| {
            m.roster
                .get_mut(&mono)
                .unwrap()
                .peer_inbox
                .push(mono::peers::PeerMessage {
                    reply_thread: None,
                    target_thread: None,
                    message_id: "deep".into(),
                    from: "other".into(),
                    depth: mono::peers::MAX_DEPTH,
                    notify_on_reply: false,
                });
            // The thread's running turn handles that message.
            m.inflight.insert(
                session,
                Message {
                    thread: None,
                    id: "deep".into(),
                    text: String::new(),
                    sent_at: None,
                    internal: true,
                    error: None,
                    attachments: Vec::new(),
                },
            );
        });
        let error = call_from(
            &s,
            session,
            "deep",
            "monos.send",
            json!({"mono":"Peer","message":"And again"}),
            cx,
        )
        .try_recv()
        .unwrap()
        .unwrap_err();
        assert!(error.contains("hops"), "{chat_type:?}: {error}");
    }
}

#[gpui::test]
fn only_a_thread_with_work_keeps_its_view_and_a_reply_loads_it_again(cx: &mut TestAppContext) {
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        submit(&s, &mono, "work", cx);
        s.manager.update(cx, |m, _| m.keep_idle_threads = false);
        let (session, view) = nth(&s, &mono, 0, cx);
        let thread = message_thread(&s, &mono, session, cx);
        // The turn runs, takes the message and ends.
        finish(&s, &mono, session, &view, cx);
        let loaded = views(&s, &mono, cx).len();
        match chat_type {
            ChatType::Single => assert_eq!(loaded, 1, "a Single Mono's thread stays loaded"),
            ChatType::Threads => {
                assert_eq!(loaded, 0, "an idle thread holds no view");
                assert!(row_of(&s, session).is_some(), "its row and session stay");
                // A reply loads it again, through the same session.
                s.manager.update(cx, |m, cx| {
                    m.enqueue_in(
                        &mono,
                        thread.clone(),
                        mono::new_id(),
                        "more".into(),
                        Vec::new(),
                        false,
                        cx,
                    );
                });
                cx.run_until_parked();
                let again = views(&s, &mono, cx);
                assert_eq!(again.len(), 1);
                assert_eq!(again[0].0, session);
                assert_eq!(launched(&again[0].1, cx), vec!["more".to_owned()]);
            }
        }
    }
}

#[gpui::test]
fn a_thread_open_in_a_view_stays_loaded(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    submit(&s, &mono, "work", cx);
    s.manager.update(cx, |m, _| m.keep_idle_threads = false);
    let (session, view) = nth(&s, &mono, 0, cx);
    s.manager.update(cx, |m, cx| m.pin_thread(session, cx));
    finish(&s, &mono, session, &view, cx);
    assert_eq!(views(&s, &mono, cx).len(), 1, "an open thread is kept");
    s.manager.update(cx, |m, cx| {
        m.unpin_thread(session, cx);
        m.thread_changed(session, cx);
    });
    cx.run_until_parked();
    assert!(views(&s, &mono, cx).is_empty(), "closed, it is let go");
}

#[gpui::test]
fn the_sidebar_row_of_a_threads_mono_shows_running_and_needs_input(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    cx.update(|cx| cx.set_reduce_motion(true));
    s.manager.update(cx, |m, cx| m.close(cx));
    submit(&s, &mono, "one", cx);
    submit(&s, &mono, "two", cx);
    let visual = &mut gpui::VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    visual.refresh().unwrap();
    let running: &'static str = Box::leak(format!("mono-rail-running-{mono}").into_boxed_str());
    let needs: &'static str = Box::leak(format!("mono-rail-needs-input-{mono}").into_boxed_str());
    assert!(visual.debug_bounds(running).is_some(), "two threads run");
    assert!(visual.debug_bounds(needs).is_none());
    let (session, view) = {
        let all = s.manager.read_with(visual, |m, _| m.views_of(&mono));
        all[0].clone()
    };
    view.update(visual, |v, _| {
        v.settings.usage_limit = Some(Default::default())
    });
    s.manager
        .update(visual, |m, cx| m.thread_changed(session, cx));
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(
        visual.debug_bounds(needs).is_some(),
        "a thread needs the owner"
    );
    assert!(
        visual.debug_bounds(running).is_some(),
        "the other one still runs"
    );
}

fn card_request(mono: &str, session: i64) -> approval::Request {
    let facts = CardFacts::new(
        "Mira",
        "airbnb.com",
        ActionDesc::Click {
            label: "Book now".into(),
        },
        vec![Category::Sharing],
    );
    approval::Request {
        mono_id: mono.into(),
        session_id: session,
        tool: "browser_click".into(),
        tab: Some(7),
        facts,
        screenshot: None,
        offer_conversation: true,
        offer_session: None,
    }
}

#[gpui::test]
fn a_browser_card_shows_in_its_own_thread_and_stop_browser_stops_that_conversation(
    cx: &mut TestAppContext,
) {
    // The Mono's gate asks on its own thread and wakes the app's pump from there.
    cx.executor().allow_parking();
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        let fake = Arc::new(Fake::default());
        let ops = fake.clone();
        s.manager.update(cx, |m, _| m.browser_ui.use_fakes(ops));
        submit(&s, &mono, "one", cx);
        if chat_type == ChatType::Threads {
            submit(&s, &mono, "two", cx);
        }
        let all = views(&s, &mono, cx);
        let (target, target_view) = all[0].clone();
        // Threads: the other thread of the Mono. Single: a conversation that is not this chat's.
        let other = all.get(1).cloned();
        // A card of a session that is no thread of this Mono (a habit or plan run asking).
        let foreign = 424_242;

        let queue = approval::queue_for(&mono);
        let (tx, rx) = std::sync::mpsc::channel();
        let _subscription = queue.subscribe(move || {
            let _ = tx.send(());
        });
        let asked = {
            let (queue, request) = (queue.clone(), card_request(&mono, target));
            std::thread::spawn(move || {
                queue.ask(
                    request,
                    Duration::from_secs(30),
                    Duration::from_millis(10),
                    || {},
                )
            })
        };
        // Bounded: the card is in the queue once the notification arrives.
        rx.recv_timeout(Duration::from_secs(10))
            .expect("the card was queued");
        s.manager
            .update(cx, |m, cx| m.browser_approval_refresh(&mono, false, cx));
        let cards = |view: &Entity<Conversation>, cx: &mut TestAppContext| {
            cx.update(|cx| view.read(cx).browser_surface().cards.len())
        };
        assert_eq!(
            cards(&target_view, cx),
            1,
            "{chat_type:?}: its own thread shows the card"
        );
        if let Some((_, view)) = &other {
            assert_eq!(
                cards(view, cx),
                0,
                "the other thread is not blocked or shown it"
            );
        }
        let card = cx.update(|cx| target_view.read(cx).browser_surface().cards[0].clone());
        assert_eq!(card.session_id, target);

        // The card's own conversation answers it.
        assert!(target_view.update(cx, |c, cx| {
            c.browser_answer(&card.id, UserAnswer::Deny, cx)
        }));
        asked.join().unwrap();

        // A foreign-session card shows in a Single Mono's one chat, as it always did; a Threads
        // Mono shows it in none of its threads.
        let asked_foreign = {
            let (queue, request) = (queue.clone(), card_request(&mono, foreign));
            std::thread::spawn(move || {
                queue.ask(
                    request,
                    Duration::from_secs(30),
                    Duration::from_millis(10),
                    || {},
                )
            })
        };
        // Bounded failure guard only: the queue notifies once the card is in it.
        while !queue.pending().iter().any(|c| c.session_id == foreign) {
            rx.recv_timeout(Duration::from_secs(10))
                .expect("the foreign card was queued");
        }
        s.manager
            .update(cx, |m, cx| m.browser_approval_refresh(&mono, false, cx));
        let expected = usize::from(chat_type == ChatType::Single);
        assert_eq!(
            cards(&target_view, cx),
            expected,
            "{chat_type:?}: the foreign card in the first view"
        );
        if let Some((_, view)) = &other {
            assert_eq!(cards(view, cx), 0, "{chat_type:?}: nor in another thread");
        }
        if chat_type == ChatType::Single {
            let card = cx.update(|cx| target_view.read(cx).browser_surface().cards[0].clone());
            assert!(target_view.update(cx, |c, cx| {
                c.browser_answer(&card.id, UserAnswer::Deny, cx)
            }));
        } else {
            let pending = queue.pending();
            assert!(queue.answer(&pending[0].id, UserAnswer::Deny));
        }
        asked_foreign.join().unwrap();

        // "Stop browser" in a thread stops that thread's conversation.
        let stopped = other.as_ref().map_or(target, |(id, _)| *id);
        s.manager.update(cx, |m, cx| {
            m.browser_action_in(&mono, Some(stopped), BrowserAction::StopBrowser, cx)
        });
        assert_eq!(*fake.stops.lock().unwrap(), vec![(mono.clone(), stopped)]);
    }
}

#[gpui::test]
fn a_report_thread_has_no_session_until_its_first_reply_and_its_seed_comes_first(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let mut report = MonoThread::new(
        &mono,
        core_threads::ThreadSource::Habit,
        "Habit \u{b7} Review PRs",
        "Three PRs are open.",
        ThreadStatus::Quiet,
        1_000,
    );
    report.root_body = Some("Three PRs are open.".into());
    {
        let db = locked(&s.store).unwrap();
        let conn = core_threads::open(&db).unwrap();
        core_threads::ensure_schema(&conn).unwrap();
        core_threads::insert(&conn, &report).unwrap();
    }
    assert!(
        views(&s, &mono, cx).is_empty(),
        "nothing is loaded for a report nobody opened"
    );
    assert_eq!(rows_of(&s, &mono)[0].session_id, None);

    s.manager.update(cx, |m, cx| {
        m.enqueue_in(
            &mono,
            Some(report.id.clone()),
            mono::new_id(),
            "What about the third one?".into(),
            Vec::new(),
            false,
            cx,
        );
    });
    cx.run_until_parked();
    let (session, view) = nth(&s, &mono, 0, cx);
    assert_eq!(
        rows_of(&s, &mono)[0].session_id,
        Some(session),
        "the first reply gave it a session"
    );
    assert_eq!(
        launched(&view, cx),
        vec!["What about the third one?".to_owned()]
    );
    let first = locked(&s.store)
        .unwrap()
        .load(session)
        .unwrap()
        .rows
        .first()
        .cloned()
        .unwrap();
    assert_eq!(first.role, "mono-system");
    assert!(
        first.text.contains("Habit") && first.text.contains("Three PRs are open."),
        "{}",
        first.text
    );
}

#[gpui::test]
fn a_new_thread_takes_its_title_from_the_first_sixty_characters(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let long = "x".repeat(100);
    submit(&s, &mono, &long, cx);
    let (_, view) = nth(&s, &mono, 0, cx);
    assert_eq!(
        cx.update(|cx| view.read(cx).summary.title.clone()),
        "x".repeat(60)
    );
}

#[gpui::test]
fn a_message_for_a_thread_that_no_longer_exists_is_retargeted_once_for_both_chat_types(
    cx: &mut TestAppContext,
) {
    for chat_type in BOTH {
        let (s, mono) = make(cx, chat_type);
        s.manager.update(cx, |m, _| {
            m.roster.get_mut(&mono).unwrap().outbox.push(Message {
                id: "lost-1".into(),
                text: "for a deleted thread".into(),
                sent_at: Some(1),
                internal: false,
                error: None,
                attachments: Vec::new(),
                thread: Some("gone-thread".into()),
            });
        });
        s.manager
            .update(cx, |m, cx| m.ensure_thread(&mono, "gone-thread", cx));
        cx.run_until_parked();
        // Dispatching again must not open the missing thread or raise the error again.
        for _ in 0..2 {
            s.manager.update(cx, |m, cx| m.dispatch(&mono, cx));
            cx.run_until_parked();
        }
        cx.update(|cx| {
            let m = s.manager.read(cx);
            assert_eq!(m.error, None, "{chat_type:?}: no error is raised");
            let message = m
                .roster
                .get(&mono)
                .unwrap()
                .outbox
                .iter()
                .find(|q| q.id == "lost-1")
                .cloned();
            match chat_type {
                // The permanent thread takes it.
                ChatType::Single => {
                    assert!(message.is_none_or(|q| q.thread.is_none()));
                }
                // A new root thread takes it.
                ChatType::Threads => {
                    let thread = message.and_then(|q| q.thread);
                    assert!(thread.is_none_or(|t| t != "gone-thread"));
                    assert_eq!(m.views_of(&mono).len(), 1, "one new root thread");
                }
            }
        });
    }
}

/// Asks one card on the Mono's queue from its own thread and returns once it is queued.
fn card_waiting(mono: &str, session: i64) -> std::thread::JoinHandle<(String, approval::Outcome)> {
    let queue = approval::queue_for(mono);
    let (tx, rx) = std::sync::mpsc::channel();
    let _subscription = queue.subscribe(move || {
        let _ = tx.send(());
    });
    let asked = {
        let (queue, request) = (queue.clone(), card_request(mono, session));
        std::thread::spawn(move || {
            queue.ask(
                request,
                Duration::from_secs(30),
                Duration::from_millis(10),
                || {},
            )
        })
    };
    // Bounded failure guard only: the queue notifies once the card is in it.
    while queue.pending().is_empty() {
        rx.recv_timeout(Duration::from_secs(10))
            .expect("the card was queued");
    }
    asked
}

#[gpui::test]
fn the_browser_page_refreshes_once_per_changed_mono_whatever_its_number_of_views(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    // A Mono with no loaded chat (a Threads Mono before its first thread) still refreshes.
    let (s, mono) = make(cx, ChatType::Threads);
    s.manager.update(cx, |m, _| {
        m.settings = Some(crate::monos::SettingsSection::Browser);
    });
    assert!(views(&s, &mono, cx).is_empty());
    let refreshes =
        |cx: &mut TestAppContext| s.manager.read_with(cx, |m, _| m.browser_page_refreshes());
    let before = refreshes(cx);
    let asked = card_waiting(&mono, 424_242);
    // The app's own pump may have refreshed already; the count is the same either way.
    cx.run_until_parked();
    s.manager
        .update(cx, |m, cx| m.browser_approval_refresh(&mono, false, cx));
    assert_eq!(refreshes(cx), before + 1, "no view: refreshed once");
    s.manager
        .update(cx, |m, cx| m.browser_approval_refresh(&mono, false, cx));
    assert_eq!(refreshes(cx), before + 1, "nothing changed: not again");
    let queue = approval::queue_for(&mono);
    let card = queue.pending()[0].id.clone();
    queue.answer(&card, approval::UserAnswer::Deny);
    asked.join().unwrap();

    // Two views of one Mono: one refresh for the change, not one per view.
    let (s, mono) = make(cx, ChatType::Threads);
    submit(&s, &mono, "one", cx);
    submit(&s, &mono, "two", cx);
    assert_eq!(views(&s, &mono, cx).len(), 2);
    s.manager.update(cx, |m, _| {
        m.settings = Some(crate::monos::SettingsSection::Browser);
    });
    let refreshes =
        |cx: &mut TestAppContext| s.manager.read_with(cx, |m, _| m.browser_page_refreshes());
    let before = refreshes(cx);
    let asked = card_waiting(&mono, views(&s, &mono, cx)[0].0);
    cx.run_until_parked();
    s.manager
        .update(cx, |m, cx| m.browser_approval_refresh(&mono, false, cx));
    assert_eq!(refreshes(cx), before + 1, "two views: refreshed once");
    let queue = approval::queue_for(&mono);
    let card = queue.pending()[0].id.clone();
    queue.answer(&card, approval::UserAnswer::Deny);
    asked.join().unwrap();
}

fn single_row(mono: &str, text: &str) -> MonoThread {
    MonoThread::new(
        mono,
        core_threads::ThreadSource::Single,
        "You",
        text,
        ThreadStatus::Done,
        1,
    )
}

#[gpui::test]
fn a_permanent_write_failure_is_dropped_and_later_writes_still_apply(cx: &mut TestAppContext) {
    use crate::monos::threads::{ThreadOp, apply_ops};
    let (s, mono) = make(cx, ChatType::Single);
    let (first, second) = (single_row(&mono, "a"), single_row(&mono, "b"));
    // The unique index of the permanent thread refuses a second row for the Mono.
    let mut ops = vec![
        ThreadOp::Insert(first.clone()),
        ThreadOp::Insert(second),
        ThreadOp::SetSession {
            thread: first.id.clone(),
            session: 4242,
        },
    ];
    let mut db = locked(&s.store).unwrap();
    // The Mono already has its own permanent row from setup; remove it so the first one fits.
    let conn = core_threads::open(&db).unwrap();
    conn.execute("DELETE FROM mono_threads WHERE mono_id=?1", [&mono])
        .unwrap();
    let applied = apply_ops(&mut db, &mut ops);
    assert!(ops.is_empty(), "the refused write is dropped, not retried");
    assert!(applied.error.is_none(), "{:?}", applied.error);
    let row = core_threads::get(&conn, &first.id).unwrap().unwrap();
    assert_eq!(row.session_id, Some(4242), "the write after it applied");
}

#[test]
fn a_transient_failure_keeps_the_op_and_the_ones_after_it_queued() {
    use crate::monos::threads::{Applied, ThreadOp, drain};
    let mono = "m";
    let mut ops = vec![
        ThreadOp::Insert(single_row(mono, "a")),
        ThreadOp::Insert(single_row(mono, "b")),
        ThreadOp::Insert(single_row(mono, "c")),
    ];
    let mut applied = Applied::default();
    let mut runs = 0;
    drain(&mut ops, &mut applied, |_, _| {
        runs += 1;
        if runs == 2 {
            Err(core_threads::transient_message("database is locked"))
        } else {
            Ok(())
        }
    });
    assert_eq!(runs, 2, "it stops at the busy write");
    assert_eq!(ops.len(), 2, "the busy write and the one after it stay");
    assert!(applied.error.is_some());
    // The next save runs them again, in the same order.
    let mut again = 0;
    drain(&mut ops, &mut Applied::default(), |_, _| {
        again += 1;
        Ok(())
    });
    assert_eq!((again, ops.len()), (2, 0));
}

#[gpui::test]
fn a_failed_save_puts_its_ops_back_in_front_of_the_ones_queued_after_it(cx: &mut TestAppContext) {
    use crate::monos::threads::{OpQueue, ThreadOp, apply_ops, requeue, take_queued};
    let (s, mono) = make(cx, ChatType::Threads);
    let mut row = MonoThread::new(
        &mono,
        core_threads::ThreadSource::You,
        "You",
        "topic",
        ThreadStatus::Running,
        1,
    );
    row.session_id = Some(777);
    let live = |status| {
        ThreadOp::Live(core_threads::LiveState {
            session: 777,
            status,
            unread: false,
            seen_rows: 3,
            reply_count: 1,
            activity_at: None,
        })
    };
    let queue = OpQueue::default();
    let push = |op| queue.lock().unwrap().push(op);
    push(ThreadOp::Insert(row.clone()));
    push(live(ThreadStatus::Running));
    // The first save took its ops and failed; a later save's op was queued meanwhile.
    let failed = take_queued(&queue);
    push(live(ThreadStatus::Done));
    requeue(&queue, failed);
    let mut taken = take_queued(&queue);
    assert!(
        matches!(taken[0], ThreadOp::Insert(_)),
        "Insert comes first"
    );
    assert_eq!(taken.len(), 3);
    let mut db = locked(&s.store).unwrap();
    let applied = apply_ops(&mut db, &mut taken);
    assert!(applied.error.is_none() && taken.is_empty());
    let conn = core_threads::open(&db).unwrap();
    let stored = core_threads::get(&conn, &row.id).unwrap().unwrap();
    assert_eq!(stored.status, ThreadStatus::Done, "the newest write wins");
}
