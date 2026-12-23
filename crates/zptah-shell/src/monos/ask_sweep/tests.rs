use super::*;
use crate::monos::tests::setup;
use gpui::TestAppContext;

#[gpui::test]
fn the_sweep_removes_question_sessions_a_quit_left_behind(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (leftover, lookalike) = {
        let db = locked(&s.store).unwrap();
        let leftover = db.create("codex", &s.project).unwrap();
        db.title(leftover.id, "Mono \u{b7} workflow question")
            .unwrap();
        // A hidden session whose title only looks like one: the roster never recorded it.
        let lookalike = db.create("codex", &s.project).unwrap();
        db.title(lookalike.id, "Mono \u{b7} workflow question")
            .unwrap();
        (leftover.id, lookalike.id)
    };
    cx.update(|cx| {
        s.manager.update(cx, |m, cx| {
            m.roster.hidden_sessions.extend([leftover, lookalike]);
            m.roster.ask_sessions.push(leftover);
            m.sweep_asks(cx);
        })
    });
    cx.run_until_parked();
    let (hidden, asks, sessions): (Vec<i64>, Vec<i64>, Vec<i64>) = (
        cx.update(|cx| s.manager.read(cx).roster.hidden_sessions.clone()),
        cx.update(|cx| s.manager.read(cx).roster.ask_sessions.clone()),
        locked(&s.store)
            .unwrap()
            .sessions()
            .unwrap()
            .into_iter()
            .map(|session| session.id)
            .collect(),
    );
    assert!(!hidden.contains(&leftover) && !sessions.contains(&leftover));
    assert!(!asks.contains(&leftover));
    assert!(hidden.contains(&lookalike) && sessions.contains(&lookalike));
    // The Mono's own chat is never taken for one.
    assert!(hidden.contains(&s.session) && sessions.contains(&s.session));
}

#[gpui::test]
fn a_leftover_question_that_is_already_gone_does_not_hold_up_the_others(cx: &mut TestAppContext) {
    let s = setup(cx);
    let real = locked(&s.store)
        .unwrap()
        .create("codex", &s.project)
        .unwrap()
        .id;
    let gone = real + 1000;
    // Nothing failed: the missing one counts as deleted, the real one is deleted.
    assert_eq!(
        delete_asks(&s.store, &[gone, real]).unwrap(),
        Vec::<i64>::new()
    );
    let remaining: Vec<i64> = locked(&s.store)
        .unwrap()
        .sessions()
        .unwrap()
        .into_iter()
        .map(|session| session.id)
        .collect();
    assert!(!remaining.contains(&real));
    // And the same ids again: nothing left, nothing fails.
    assert_eq!(
        delete_asks(&s.store, &[gone, real]).unwrap(),
        Vec::<i64>::new()
    );
}

#[gpui::test]
fn forgetting_a_question_session_never_writes_over_a_newer_roster(cx: &mut TestAppContext) {
    let s = setup(cx);
    let id = locked(&s.store)
        .unwrap()
        .create("codex", &s.project)
        .unwrap()
        .id;
    cx.update(|cx| {
        s.manager.update(cx, |m, cx| {
            m.roster.ask_sessions.push(id);
            m.forget_asks(vec![id], cx);
            // A change made right after, saved through the manager's ordered writes.
            m.roster.hidden_sessions.push(424_242);
            m.save(cx);
        })
    });
    cx.run_until_parked();
    let roster = monocode_core::mono::Roster::load(&locked(&s.store).unwrap()).unwrap();
    assert!(
        roster.hidden_sessions.contains(&424_242),
        "the newer write is the last"
    );
    assert!(!roster.ask_sessions.contains(&id));
}
