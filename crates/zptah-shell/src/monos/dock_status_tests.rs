//! What feeds the Agent Dock's status: failed chat turns, failed launches, the
//! waiting status, and the acknowledgment that opening a panel gives (spec 6.2,
//! 6.2.1). No sleeps: everything advances through `run_until_parked`.
use super::needs_input_tests::{launched, question, view};
use super::tests::{Setup, setup};
use super::*;
use crate::agent_dock::AgentDock;
use crate::agent_dock::model::SeatId;
use crate::agent_dock::status::{Badge, DockState};
use gpui::TestAppContext;
use monocode_core::agent::Control;

/// The dock controller, started the way the preference starts it.
fn dock_on(s: &Setup, cx: &mut TestAppContext) -> Entity<AgentDock> {
    let dock = s.manager.update(cx, |m, cx| {
        let mut prefs = m.prefs.clone();
        prefs.dock.agent_dock = true;
        m.set_preferences(prefs, cx);
        m.dock.clone().expect("the preference started the dock")
    });
    cx.run_until_parked();
    dock
}

fn seat(dock: &Entity<AgentDock>, id: &str, cx: &mut TestAppContext) -> (DockState, Badge) {
    cx.update(|cx| {
        let seat = dock
            .read(cx)
            .presentation()
            .seats
            .iter()
            .find(|s| s.id == SeatId::Mono(id.into()))
            .cloned()
            .expect("the seat exists");
        (seat.state, seat.badge)
    })
}

/// The Mono's own chat finishes a turn with `status`.
fn finish_turn(s: &Setup, status: &str, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id).unwrap().update(cx, |chat, cx| {
            chat.finish_for_test(status);
            cx.notify();
        });
    });
    cx.run_until_parked();
}

/// A session this Mono started. `launched` parks the Mono behind a usage limit so its reports
/// queue without running a provider; the dock must not see that limit.
fn launch(s: &Setup, cx: &mut TestAppContext) -> (i64, std::sync::mpsc::Receiver<Control>) {
    let started = launched(s, "start", cx);
    s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id)
            .unwrap()
            .update(cx, |chat, _| chat.settings.usage_limit = None);
        cx.notify();
    });
    started
}

fn look_at_launches(s: &Setup, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, cx| m.refresh_dock_launch(cx));
    cx.run_until_parked();
}

#[gpui::test]
fn a_failed_chat_turn_sets_failed_and_a_success_clears_it(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Idle);
    finish_turn(&s, "The provider exited with code 1", cx);
    assert_eq!(seat(&dock, &s.id, cx), (DockState::Failed, Badge::RedDot));
    finish_turn(&s, "Ready", cx);
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Idle);
}

#[gpui::test]
fn a_user_stop_is_not_a_failed_turn(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    finish_turn(&s, "Stopped by you", cx);
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Idle);
}

#[gpui::test]
fn a_failed_launch_sets_failed(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    let (session, _controls) = launch(&s, cx);
    look_at_launches(&s, cx);
    assert_eq!(
        seat(&dock, &s.id, cx).0,
        DockState::Idle,
        "a draft is not failed"
    );
    view(&s, session, cx).update(cx, |view, cx| {
        view.summary.has_messages = true;
        view.finish_for_test("The provider exited with code 1");
        cx.notify();
    });
    look_at_launches(&s, cx);
    assert_eq!(seat(&dock, &s.id, cx), (DockState::Failed, Badge::RedDot));
    // A dismissed launch is no longer failed.
    s.manager.update(cx, |m, cx| {
        m.roster.get_mut(&s.id).unwrap().launches[0].dismissed = true;
        cx.notify();
    });
    look_at_launches(&s, cx);
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Idle);
}

#[gpui::test]
fn a_question_in_a_session_the_mono_started_sets_waiting(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    let (session, _controls) = launch(&s, cx);
    view(&s, session, cx).update(cx, |view, cx| view.push_question(question("q1"), cx));
    look_at_launches(&s, cx);
    assert_eq!(seat(&dock, &s.id, cx), (DockState::Waiting, Badge::Bang));
}

#[gpui::test]
fn an_approval_in_the_monos_own_chat_sets_waiting(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id).unwrap().update(cx, |chat, cx| {
            chat.push_question(question("q1"), cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(seat(&dock, &s.id, cx), (DockState::Waiting, Badge::Bang));
}

#[gpui::test]
fn waiting_outranks_failed(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    finish_turn(&s, "boom", cx);
    s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id).unwrap().update(cx, |chat, cx| {
            chat.push_question(question("q1"), cx);
            cx.notify();
        });
    });
    cx.run_until_parked();
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Waiting);
}

#[gpui::test]
fn opening_the_panel_from_the_tray_clears_all_four_failed_sources(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    // (a) a failed turn.
    finish_turn(&s, "boom", cx);
    // (b) an outbox error, (c) a failed report.
    s.manager.update(cx, |m, cx| {
        m.roster
            .get_mut(&s.id)
            .unwrap()
            .outbox
            .push(monocode_core::mono::Message {
                thread: None,
                id: "m1".into(),
                text: "Hello".into(),
                internal: false,
                sent_at: None,
                error: Some("not sent".into()),
                attachments: Vec::new(),
            });
        let key = m
            .roster
            .get(&s.id)
            .and_then(|x| x.session_id)
            .expect("the Mono has its session")
            .to_string();
        m.failed_reports.insert(key);
        cx.notify();
    });
    // (d) a failed launch.
    let (session, _controls) = launch(&s, cx);
    view(&s, session, cx).update(cx, |view, cx| {
        view.summary.has_messages = true;
        view.finish_for_test("boom");
        cx.notify();
    });
    look_at_launches(&s, cx);
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Failed);
    // The tray path: no dock click involved.
    s.manager
        .update(cx, |m, cx| m.open_floating(s.id.clone(), cx));
    cx.run_until_parked();
    assert_eq!(
        seat(&dock, &s.id, cx).0,
        DockState::Idle,
        "all of (a) to (d)"
    );
    // A newer failure shows the dot again.
    finish_turn(&s, "boom again", cx);
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Failed);
}

#[gpui::test]
fn opening_the_mono_in_the_main_window_clears_its_failed_dot(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    finish_turn(&s, "boom", cx);
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Failed);
    s.window
        .update(cx, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.open(&s.id, w, cx))
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Idle);
    // A newer failure shows the dot again.
    finish_turn(&s, "boom again", cx);
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Failed);
}

#[gpui::test]
fn a_seen_failure_does_not_come_back_when_the_dock_is_turned_off_and_on(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    finish_turn(&s, "boom", cx);
    s.manager
        .update(cx, |m, cx| m.open_floating(s.id.clone(), cx));
    cx.run_until_parked();
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Idle);
    let set = |on: bool, cx: &mut TestAppContext| {
        s.manager.update(cx, |m, cx| {
            let mut prefs = m.prefs.clone();
            prefs.dock.agent_dock = on;
            m.set_preferences(prefs, cx);
        });
        cx.run_until_parked();
    };
    set(false, cx);
    set(true, cx);
    let dock = s.manager.read_with(cx, |m, _| m.dock.clone().unwrap());
    cx.run_until_parked();
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Idle);
}

#[gpui::test]
fn a_hidden_mono_shows_a_temporary_seat_only_while_it_needs_the_owner(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    let has_seat = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            dock.read(cx)
                .presentation()
                .seats
                .iter()
                .any(|x| x.id == SeatId::Mono(s.id.clone()))
        })
    };
    assert!(has_seat(cx), "a visible Mono has a seat");
    s.manager.update(cx, |m, cx| {
        m.roster.get_mut(&s.id).unwrap().hidden = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!has_seat(cx), "hidden and quiet: no seat");
    // A failure gives it a seat until the user looks at it.
    finish_turn(&s, "boom", cx);
    assert!(has_seat(cx));
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Failed);
    s.manager
        .update(cx, |m, cx| m.open_floating(s.id.clone(), cx));
    cx.run_until_parked();
    assert!(!has_seat(cx), "seen: the temporary seat goes");
    // A question gives it a seat until answered.
    let provider = s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id).unwrap().update(cx, |chat, cx| {
            let provider = chat.mono_test_listen();
            chat.push_question(question("q1"), cx);
            cx.notify();
            provider
        })
    });
    cx.run_until_parked();
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Waiting);
    // Answering it takes the seat away.
    s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id).unwrap().update(cx, |chat, cx| {
            chat.answer_question("q1", Some(vec![vec!["Rebase".into()]]), cx)
                .unwrap();
        });
    });
    cx.run_until_parked();
    assert!(provider.try_recv().is_ok(), "the provider got the answer");
    assert!(!has_seat(cx), "answered: the temporary seat goes");
}

#[gpui::test]
fn the_rail_skips_a_hidden_mono(cx: &mut TestAppContext) {
    let s = setup(cx);
    s.manager.update(cx, |m, cx| {
        m.roster.get_mut(&s.id).unwrap().hidden = true;
        let _ = m.rail(None, cx);
        assert!(m.rail_ids.is_empty());
        m.roster.get_mut(&s.id).unwrap().hidden = false;
        let _ = m.rail(None, cx);
        assert_eq!(m.rail_ids, vec![s.id.clone()]);
    });
}

#[gpui::test]
fn a_report_that_fails_while_the_dock_is_off_shows_when_it_is_turned_on(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_on(&s, cx);
    s.manager.update(cx, |m, cx| {
        let session = m
            .roster
            .get(&s.id)
            .and_then(|x| x.session_id)
            .expect("the Mono has its session");
        m.report_failed_thread(session);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Failed);
    s.manager
        .update(cx, |m, cx| m.open_floating(s.id.clone(), cx));
    cx.run_until_parked();
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Idle);
    let set = |on: bool, cx: &mut TestAppContext| {
        s.manager.update(cx, |m, cx| {
            let mut prefs = m.prefs.clone();
            prefs.dock.agent_dock = on;
            m.set_preferences(prefs, cx);
        });
        cx.run_until_parked();
    };
    set(false, cx);
    s.manager.update(cx, |m, cx| {
        m.dismiss_error(cx);
        let session = m
            .roster
            .get(&s.id)
            .and_then(|x| x.session_id)
            .expect("the Mono has its session");
        m.report_failed_thread(session);
        cx.notify();
    });
    cx.run_until_parked();
    set(true, cx);
    let dock = s.manager.read_with(cx, |m, _| m.dock.clone().unwrap());
    cx.run_until_parked();
    assert_eq!(seat(&dock, &s.id, cx).0, DockState::Failed);
}

#[gpui::test]
fn hidden_monos_stay_reachable_from_the_hidden_group(cx: &mut TestAppContext) {
    let s = setup(cx);
    s.manager.update(cx, |m, cx| {
        assert!(m.hidden_group(None, false, cx).is_none(), "nothing hidden");
        m.roster.get_mut(&s.id).unwrap().hidden = true;
        assert!(m.hidden_group(None, false, cx).is_some());
        assert!(
            m.hidden_group(None, true, cx).is_none(),
            "not on the compact rail"
        );
    });
}
