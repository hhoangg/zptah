//! A session a Mono started that waits on a question or permission prompt: the Mono hears of it
//! once, answers it with `sessions.answer`, and the user is told when it waits too long.
use super::tests::{Setup, call, call_from, setup};
use super::*;
use gpui::TestAppContext;
use monocode_core::agent::{Approval, Control, Decision, Question, QuestionItem, QuestionOption};
use monocode_core::mono::needs_input::{self, ESCALATE_AFTER_MS};
use serde_json::{Value, json};
use std::{cell::RefCell, rc::Rc, sync::mpsc::Receiver};

pub(super) fn question(id: &str) -> Question {
    let option = |label: &str, description: &str| QuestionOption {
        id: label.to_lowercase(),
        label: label.into(),
        description: description.into(),
    };
    Question {
        id: id.into(),
        title: String::new(),
        auto_resolve_at: None,
        items: vec![QuestionItem {
            id: "q".into(),
            prompt: "The branch is behind main. What now?".into(),
            multiple: false,
            allow_custom: true,
            options: vec![
                option("Merge main (Recommended)", "Keeps the history"),
                option("Rebase", ""),
            ],
        }],
    }
}

fn approval(id: &str) -> Approval {
    Approval {
        id: id.into(),
        title: "Run git fetch?".into(),
        detail: "git fetch origin main".into(),
        can_remember: true,
        can_allow_once: true,
    }
}

/// A session this Mono started (a draft, so no provider runs), listening for answers.
pub(super) fn launched(
    s: &Setup,
    request: &str,
    cx: &mut TestAppContext,
) -> (i64, Receiver<Control>) {
    // The reports queue in the Mono's chat without starting a provider.
    s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id).unwrap().update(cx, |chat, _| {
            chat.settings.usage_limit = Some(Default::default());
        });
    });
    let started = call(
        s,
        request,
        "sessions.start",
        json!({"project":s.project,"prompt":"Fix the build","title":"Fix build","draft":true}),
        cx,
    )
    .try_recv()
    .unwrap()
    .unwrap();
    let id = started["sessionId"].as_i64().unwrap();
    let controls = view(s, id, cx).update(cx, |view, _| view.mono_test_listen());
    (id, controls)
}

pub(super) fn view(s: &Setup, id: i64, cx: &mut TestAppContext) -> Entity<Conversation> {
    s.window
        .update(cx, |shell, _, _| shell.mono_session_entity(id).unwrap())
        .unwrap()
}

pub(super) fn ask(s: &Setup, id: i64, request: Question, cx: &mut TestAppContext) {
    view(s, id, cx).update(cx, |view, cx| view.push_question(request, cx));
}

fn ask_permission(s: &Setup, id: i64, request: Approval, cx: &mut TestAppContext) {
    view(s, id, cx).update(cx, |view, _| view.mobile_test_use_approvals(vec![request]));
}

/// The messages one look at the waiting sessions put in the Mono's outbox.
fn look(s: &Setup, now: u64, cx: &mut TestAppContext) -> Vec<String> {
    s.manager.update(cx, |m, cx| {
        let before: HashSet<String> = m
            .roster
            .get(&s.id)
            .unwrap()
            .outbox
            .iter()
            .map(|message| message.id.clone())
            .collect();
        m.check_waiting_inputs(now, cx);
        m.roster
            .get(&s.id)
            .unwrap()
            .outbox
            .iter()
            .filter(|message| !before.contains(&message.id))
            .map(|message| message.text.clone())
            .collect()
    })
}

fn answer(
    s: &Setup,
    request: &str,
    input: Value,
    cx: &mut TestAppContext,
) -> Result<Value, String> {
    call(s, request, "sessions.answer", input, cx)
        .try_recv()
        .unwrap()
}

#[gpui::test]
fn a_question_is_reported_once_and_a_new_one_again(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (id, _controls) = launched(&s, "start", cx);
    assert!(look(&s, 1_000, cx).is_empty(), "nothing waits yet");
    ask(&s, id, question("q1"), cx);
    let told = look(&s, 2_000, cx);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with(&format!("{} Fix build ({id})", needs_input::LABEL)));
    assert!(told[0].contains("The branch is behind main. What now?"));
    assert!(told[0].contains("1. Merge main (Recommended) - Keeps the history"));
    assert!(told[0].contains("2. Rebase"));
    assert!(told[0].contains("free text allowed"));
    // The same question is never reported twice.
    assert!(look(&s, 3_000, cx).is_empty());
    assert!(look(&s, 4_000, cx).is_empty());
    assert!(answer(&s, "a1", json!({"sessionId":id,"choice":1}), cx).is_ok());
    assert!(look(&s, 5_000, cx).is_empty());
    ask(&s, id, question("q2"), cx);
    assert_eq!(
        look(&s, 6_000, cx).len(),
        1,
        "a new question notifies again"
    );
}

#[gpui::test]
fn a_permission_prompt_is_reported_with_what_it_asks(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (id, _controls) = launched(&s, "start", cx);
    ask_permission(&s, id, approval("p1"), cx);
    let told = look(&s, 1_000, cx);
    assert_eq!(told.len(), 1);
    assert!(told[0].contains("Asked: Run git fetch?"));
    assert!(told[0].contains("git fetch origin main"));
    assert!(told[0].contains("approve:true"));
}

#[gpui::test]
fn sessions_answer_sends_what_the_card_would(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (id, controls) = launched(&s, "start", cx);
    let sent = |controls: &Receiver<Control>| controls.try_recv().unwrap().decision;

    ask(&s, id, question("by-number"), cx);
    let reply = answer(&s, "number", json!({"sessionId":id,"choice":1}), cx).unwrap();
    assert_eq!(reply["result"], "answered");
    let Decision::Answer(labels) = sent(&controls) else {
        panic!("expected an answer")
    };
    assert_eq!(labels, vec![vec!["Merge main (Recommended)".to_string()]]);

    ask(&s, id, question("by-label"), cx);
    answer(&s, "label", json!({"sessionId":id,"choice":"rebase"}), cx).unwrap();
    let Decision::Answer(labels) = sent(&controls) else {
        panic!("expected an answer")
    };
    assert_eq!(labels, vec![vec!["Rebase".to_string()]]);

    ask(&s, id, question("by-text"), cx);
    answer(
        &s,
        "text",
        json!({"sessionId":id,"text":"Cherry-pick the fix"}),
        cx,
    )
    .unwrap();
    let Decision::Answer(labels) = sent(&controls) else {
        panic!("expected an answer")
    };
    assert_eq!(labels, vec![vec!["Cherry-pick the fix".to_string()]]);

    ask(&s, id, question("skipped"), cx);
    let reply = answer(&s, "skip", json!({"sessionId":id,"skip":true}), cx).unwrap();
    assert_eq!(reply["result"], "skipped");
    assert!(matches!(sent(&controls), Decision::Deny));

    ask_permission(&s, id, approval("allow"), cx);
    let reply = answer(&s, "approve", json!({"sessionId":id,"approve":true}), cx).unwrap();
    assert_eq!(reply["result"], "approved");
    // Allow once, never "for this session".
    assert!(matches!(sent(&controls), Decision::Allow));

    ask_permission(&s, id, approval("deny"), cx);
    let reply = answer(&s, "deny", json!({"sessionId":id,"approve":false}), cx).unwrap();
    assert_eq!(reply["result"], "denied");
    assert!(matches!(sent(&controls), Decision::Deny));
    view(&s, id, cx).read_with(cx, |view, cx| {
        assert!(view.mono_pending_input(cx).is_none())
    });
}

#[gpui::test]
fn sessions_answer_refuses_what_does_not_fit(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (id, controls) = launched(&s, "start", cx);
    let refused = |reply: Result<Value, String>| reply.unwrap_err();
    // Nothing waits.
    assert_eq!(
        refused(answer(&s, "none", json!({"sessionId":id,"choice":1}), cx)),
        needs_input::NOTHING_PENDING
    );
    ask(&s, id, question("q"), cx);
    assert!(answer(&s, "far", json!({"sessionId":id,"choice":9}), cx).is_err());
    assert!(answer(&s, "name", json!({"sessionId":id,"choice":"Squash"}), cx).is_err());
    assert!(answer(&s, "kind", json!({"sessionId":id,"approve":true}), cx).is_err());
    assert!(answer(&s, "empty", json!({"sessionId":id}), cx).is_err());
    assert!(controls.try_recv().is_err(), "a refusal sends nothing");
    view(&s, id, cx).read_with(cx, |view, cx| {
        assert!(view.mono_pending_input(cx).is_some())
    });
    // A permission that can only be allowed for good is left to the user.
    view(&s, id, cx).update(cx, |view, cx| {
        view.cancel_questions();
        let mut always = approval("always");
        always.can_allow_once = false;
        view.mobile_test_use_approvals(vec![always]);
        cx.notify();
    });
    assert!(answer(&s, "widen", json!({"sessionId":id,"approve":true}), cx).is_err());
    assert!(controls.try_recv().is_err());
}

#[gpui::test]
fn the_same_request_id_replays_the_answer_once(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (id, controls) = launched(&s, "start", cx);
    ask(&s, id, question("q"), cx);
    let input = json!({"sessionId":id,"choice":2});
    let first = answer(&s, "same", input.clone(), cx).unwrap();
    let again = answer(&s, "same", input, cx).unwrap();
    assert_eq!(first, again);
    assert!(controls.try_recv().is_ok());
    assert!(controls.try_recv().is_err(), "the retry sent nothing more");
}

#[gpui::test]
fn only_sessions_this_mono_started_and_only_from_its_chat(cx: &mut TestAppContext) {
    let s = setup(cx);
    // A session the user started.
    let other = locked(&s.store)
        .unwrap()
        .create("claude", &s.project)
        .unwrap()
        .id;
    assert_eq!(
        answer(&s, "user", json!({"sessionId":other,"skip":true}), cx).unwrap_err(),
        needs_input::NOT_OWNED
    );
    // A heartbeat reads untrusted text: it never answers for the user.
    let (id, controls) = launched(&s, "start", cx);
    ask(&s, id, question("q"), cx);
    s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id).unwrap().update(cx, |chat, _| {
            chat.settings.usage_limit = Some(Default::default());
        });
        m.start_heartbeat(&s.id, "Check for follow-ups".into(), cx);
    });
    cx.run_until_parked();
    let run = s
        .manager
        .read_with(cx, |m, _| m.active_run.expect("heartbeat session"));
    let reply = call_from(
        &s,
        run,
        "beat",
        "sessions.answer",
        json!({"sessionId":id,"choice":1}),
        cx,
    )
    .try_recv()
    .unwrap();
    assert_eq!(reply.unwrap_err(), needs_input::UNATTENDED);
    assert!(controls.try_recv().is_err());
}

#[gpui::test]
fn an_unanswered_request_tells_the_user_once_after_the_wait(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (id, _controls) = launched(&s, "start", cx);
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = events.clone();
    let _watch = cx.update(|cx| {
        cx.subscribe(&s.manager, move |_, event: &NotificationWaiting, _| {
            seen.borrow_mut()
                .push((event.session, event.summary.clone()))
        })
    });
    ask(&s, id, question("q"), cx);
    let start = 10_000;
    look(&s, start, cx);
    look(&s, start + ESCALATE_AFTER_MS - 1, cx);
    cx.run_until_parked();
    assert!(events.borrow().is_empty(), "too early");
    look(&s, start + ESCALATE_AFTER_MS, cx);
    look(&s, start + 2 * ESCALATE_AFTER_MS, cx);
    cx.run_until_parked();
    let events = events.borrow().clone();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, id);
    assert!(
        events[0]
            .1
            .starts_with("Session Fix build waits for an answer")
    );
    let notices = cx.update(|cx| {
        cx.default_global::<crate::shell::WaitingNotices>()
            .0
            .clone()
    });
    assert_eq!(
        notices, events,
        "the shell posts the desktop and web notice"
    );
}

#[gpui::test]
fn sessions_list_and_read_say_what_waits(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (id, _controls) = launched(&s, "start", cx);
    let row = |request: &str, cx: &mut TestAppContext| {
        let list = call(
            &s,
            request,
            "sessions.list",
            json!({"project":s.project}),
            cx,
        )
        .try_recv()
        .unwrap()
        .unwrap();
        list["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .cloned()
            .unwrap()
    };
    let read = |request: &str, cx: &mut TestAppContext| {
        call(&s, request, "sessions.read", json!({"sessionId":id}), cx)
            .try_recv()
            .unwrap()
            .unwrap()
    };
    let idle = row("list-idle", cx);
    assert_eq!(idle["waitingForInput"], false);
    assert!(idle["pendingInput"].is_null());
    ask(&s, id, question("q"), cx);
    let listed = row("list-waiting", cx);
    assert_eq!(listed["waitingForInput"], true);
    assert_eq!(
        listed["pendingInput"],
        json!({"kind":"question","summary":"The branch is behind main. What now?"})
    );
    let page = read("read-question", cx);
    assert_eq!(page["waitingForInput"], true);
    assert_eq!(page["pendingInput"]["kind"], "question");
}

#[gpui::test]
fn approving_a_merge_prompt_asks_the_owner_first(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    let (id, controls) = launched(&s, "start", cx);
    let mut merge = approval("merge");
    merge.title = "Run gh pr merge?".into();
    merge.detail = "gh pr merge 12 --squash".into();
    ask_permission(&s, id, merge, cx);
    // The Mono acts on its own (Act), but approving the session's merge is merging: a card.
    let reply = answer(
        &s,
        "approve-merge",
        json!({"sessionId":id,"approve":true}),
        cx,
    )
    .unwrap();
    assert_eq!(reply["status"], "waitingForApproval", "{reply}");
    assert!(controls.try_recv().is_err(), "nothing reached the session");
    // Denying it needs no card.
    let reply = answer(
        &s,
        "deny-merge",
        json!({"sessionId":id,"approve":false}),
        cx,
    )
    .unwrap();
    assert_eq!(reply["result"], "denied");
    assert!(matches!(
        controls.try_recv().unwrap().decision,
        Decision::Deny
    ));
}

#[gpui::test]
fn a_card_answers_only_the_request_the_owner_was_shown(cx: &mut TestAppContext) {
    use super::autonomy_tests::{chat_saw, wait_for};
    use monocode_core::mono::browser::trust::approval::{self, UserAnswer};
    let s = setup(cx);
    cx.executor().allow_parking();
    let (id, controls) = launched(&s, "start", cx);
    let mut first = approval("first");
    first.title = "Run gh pr merge?".into();
    first.detail = "gh pr merge 12 --squash".into();
    ask_permission(&s, id, first, cx);
    let reply = answer(&s, "bound-card", json!({"sessionId":id,"approve":true}), cx).unwrap();
    assert_eq!(reply["status"], "waitingForApproval", "{reply}");
    let card = reply["approvalId"].as_str().unwrap().to_owned();
    let queue = approval::queue_for(&s.id);
    wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    // The card shows what the session asked, not just "answer session N".
    let open = queue.pending().into_iter().find(|c| c.id == card).unwrap();
    let shown = open.facts.agent_details.clone().unwrap_or_default();
    assert!(shown.contains("gh pr merge 12"), "{shown}");
    // Meanwhile the session moves on and asks something else.
    let mut next = approval("second");
    next.title = "Run git push --force?".into();
    next.detail = "git push --force origin main".into();
    ask_permission(&s, id, next, cx);
    assert!(queue.answer(&card, UserAnswer::AllowOnce));
    wait_for(cx, |cx| chat_saw(&s, cx, needs_input::REQUEST_CHANGED));
    assert!(
        controls.try_recv().is_err(),
        "the new request was not approved"
    );
}

#[gpui::test]
fn a_card_refuses_a_new_request_that_reuses_the_shown_id(cx: &mut TestAppContext) {
    use super::autonomy_tests::{chat_saw, wait_for};
    use monocode_core::mono::browser::trust::approval::{self, UserAnswer};
    let s = setup(cx);
    cx.executor().allow_parking();
    let (id, controls) = launched(&s, "start", cx);
    let mut first = approval("0");
    first.title = "Allow this command?".into();
    first.detail = "gh pr merge 12 --squash".into();
    ask_permission(&s, id, first, cx);
    let reply = answer(&s, "reused-id", json!({"sessionId":id,"approve":true}), cx).unwrap();
    let card = reply["approvalId"].as_str().unwrap().to_owned();
    let queue = approval::queue_for(&s.id);
    wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    // A later turn of the provider numbers its first request "0" again, with other text.
    let mut next = approval("0");
    next.title = "Allow this command?".into();
    next.detail = "git push --force origin main".into();
    ask_permission(&s, id, next, cx);
    assert!(queue.answer(&card, UserAnswer::AllowOnce));
    wait_for(cx, |cx| chat_saw(&s, cx, needs_input::REQUEST_CHANGED));
    assert!(
        controls.try_recv().is_err(),
        "the request with the same id but other text was not approved"
    );
}
