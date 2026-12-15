//! Autonomy levels at the app's `app_call` choke point: Observe refuses a change, Propose and the
//! hard rules open an approval card and run the call only when the owner approves, Act runs it.
//! Also the PWA's lowering-only change and the Settings > Autonomy page.
use super::tests::{Setup, call, setup};
use super::workflows_ui::tests::click;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::autonomy::{self, Class, Level, TaskCategory};
use monocode_core::mono::browser::trust::approval::{self, UserAnswer};
use serde_json::json;

fn habit() -> serde_json::Value {
    json!({"name":"Digest","instructions":"Summarize changes","schedule":{"kind":"daily","time":"09:00"}})
}

fn set(s: &Setup, cx: &mut TestAppContext, change: impl FnOnce(&mut autonomy::Autonomy)) {
    let id = s.id.clone();
    s.manager
        .update(cx, |m, cx| m.set_autonomy(&id, change, cx));
    cx.run_until_parked();
}

/// Runs the app until `done` holds: the card waits on a thread of its own.
pub(super) fn wait_for(cx: &mut TestAppContext, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..400 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("timed out");
}

fn reports(s: &Setup, cx: &mut TestAppContext) -> Vec<String> {
    s.manager.read_with(cx, |m, _| {
        m.roster
            .get(&s.id)
            .map(|mono| mono.pending_reports.clone())
            .unwrap_or_default()
    })
}

pub(super) fn chat_saw(s: &Setup, cx: &mut TestAppContext, text: &str) -> bool {
    reports(s, cx).iter().any(|r| r.contains(text))
        || super::tests::chat_rows(s).iter().any(|r| r.contains(text))
}

#[gpui::test]
fn observe_refuses_a_change_but_reads_and_own_notes_still_work(cx: &mut TestAppContext) {
    let s = setup(cx);
    set(&s, cx, |a| a.level = Level::Observe);
    let error = call(&s, "observe-add", "habits.add", habit(), cx)
        .try_recv()
        .unwrap()
        .unwrap_err();
    assert!(error.contains("Observe"), "{error}");
    assert!(habits::load(&s.root, &s.id).unwrap().is_empty());
    assert!(
        call(&s, "observe-list", "habits.list", json!({}), cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
    assert!(
        call(
            &s,
            "observe-memory",
            "memory.add",
            json!({"fact":"The user prefers short replies"}),
            cx
        )
        .try_recv()
        .unwrap()
        .is_ok()
    );
}

#[gpui::test]
fn intent_is_taken_out_before_the_action_reads_its_input(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut input = habit();
    input["intent"] =
        json!({"why":"the user asked for a daily digest","basedOn":"chat","task":"digests"});
    assert!(
        call(&s, "intent-add", "habits.add", input, cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
    assert_eq!(habits::load(&s.root, &s.id).unwrap().len(), 1);
    let error = call(
        &s,
        "intent-bad",
        "habits.list",
        json!({"intent":{"level":"act"}}),
        cx,
    )
    .try_recv()
    .unwrap()
    .unwrap_err();
    assert!(error.contains("intent does not take level"), "{error}");
}

#[gpui::test]
fn propose_opens_a_card_and_runs_the_call_only_when_the_owner_approves(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    set(&s, cx, |a| {
        a.classes.insert(Class::Habits, Level::Propose);
    });
    let mut input = habit();
    input["intent"] = json!({"why":"a digest each morning"});
    let reply = call(&s, "propose-add", "habits.add", input, cx)
        .try_recv()
        .unwrap()
        .unwrap();
    assert_eq!(reply["status"], "waitingForApproval");
    let card = reply["approvalId"].as_str().unwrap().to_owned();
    assert!(
        habits::load(&s.root, &s.id).unwrap().is_empty(),
        "nothing runs before approval"
    );
    let queue = approval::queue_for(&s.id);
    wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    let open = queue.pending().into_iter().find(|c| c.id == card).unwrap();
    assert_eq!(open.tool, "habits.add");
    assert_eq!(open.session_id, autonomy::CARD_SESSION);
    assert_eq!(open.facts.purpose.as_deref(), Some("a digest each morning"));
    // The model cannot answer its own card: only the queue's answer (the owner's click) runs it.
    assert!(queue.answer(&card, UserAnswer::AllowOnce));
    wait_for(cx, |_| habits::load(&s.root, &s.id).unwrap().len() == 1);
    wait_for(cx, |cx| chat_saw(&s, cx, "Approved: habits.add"));
}

#[gpui::test]
fn a_declined_card_changes_nothing_and_tells_the_chat(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    set(&s, cx, |a| a.level = Level::Propose);
    let reply = call(&s, "decline-add", "habits.add", habit(), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    let card = reply["approvalId"].as_str().unwrap().to_owned();
    let queue = approval::queue_for(&s.id);
    wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    assert!(queue.answer(&card, UserAnswer::Deny));
    wait_for(cx, |cx| chat_saw(&s, cx, "Not approved: habits.add"));
    assert!(habits::load(&s.root, &s.id).unwrap().is_empty());
}

#[gpui::test]
fn a_hard_rule_asks_even_at_act(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    assert!(
        call(&s, "rule-add", "habits.add", habit(), cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
    let id = habits::load(&s.root, &s.id).unwrap()[0].id.clone();
    let reply = call(&s, "rule-remove", "habits.remove", json!({"id": id}), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    assert_eq!(reply["status"], "waitingForApproval");
    assert!(
        reply["because"]
            .as_str()
            .unwrap()
            .contains("Never delete data")
    );
    assert_eq!(habits::load(&s.root, &s.id).unwrap().len(), 1);
    let card = reply["approvalId"].as_str().unwrap().to_owned();
    let queue = approval::queue_for(&s.id);
    wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    assert!(queue.answer(&card, UserAnswer::AllowOnce));
    wait_for(cx, |_| habits::load(&s.root, &s.id).unwrap().is_empty());
}

#[gpui::test]
fn a_paired_device_may_lower_autonomy_but_never_raise_it(cx: &mut TestAppContext) {
    let s = setup(cx);
    set(&s, cx, |a| {
        a.level = Level::Propose;
        a.tasks.push(TaskCategory {
            name: "VPS upgrades".into(),
            level: Level::Propose,
        });
    });
    let update = |s: &Setup, change: serde_json::Value, cx: &mut TestAppContext| {
        let id = s.id.clone();
        s.manager.update(cx, |m, cx| {
            m.mobile_update(&id, &json!({"autonomy": change}), cx)
        })
    };
    let current = |s: &Setup, cx: &mut TestAppContext| {
        s.manager
            .read_with(cx, |m, _| m.roster.get(&s.id).unwrap().autonomy.clone())
    };
    assert!(update(&s, json!({"classes": {"terminals": "observe"}}), cx).is_ok());
    assert_eq!(
        current(&s, cx).class_level(Class::Terminals),
        Level::Observe
    );
    for raise in [
        json!({"level": "act"}),
        json!({"classes": {"terminals": "act"}}),
        json!({"tasks": []}),
    ] {
        assert_eq!(
            update(&s, raise.clone(), cx).unwrap_err(),
            autonomy::RAISE_ON_COMPUTER,
            "{raise}"
        );
    }
    assert!(update(&s, json!({"level": "superuser"}), cx).is_err());
    let after = current(&s, cx);
    assert_eq!(after.level, Level::Propose);
    assert_eq!(after.tasks.len(), 1);
    let profile = s
        .manager
        .update(cx, |m, cx| m.mobile_profile(&s.id, &[], cx))
        .unwrap();
    assert_eq!(profile["autonomy"]["level"], "propose");
    assert_eq!(
        profile["autonomy"]["hardRules"].as_array().unwrap().len(),
        autonomy::HARD_RULES.len()
    );
}

#[gpui::test]
fn the_settings_page_sets_levels_and_lists_the_hard_rules(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    click(&mut visual, "mono-settings-Autonomy");
    visual.refresh().unwrap();
    click(&mut visual, "autonomy-level-1");
    visual.refresh().unwrap();
    click(&mut visual, "autonomy-class-terminals-1");
    let autonomy = s.manager.read_with(&visual, |m, _| {
        m.roster.get(&s.id).unwrap().autonomy.clone()
    });
    assert_eq!(autonomy.level, Level::Propose);
    assert_eq!(autonomy.class_level(Class::Terminals), Level::Observe);
    assert_eq!(autonomy.class_level(Class::Sessions), Level::Propose);
}

fn log_rows(s: &Setup) -> Vec<monocode_core::mono::action_log::Entry> {
    let filter = monocode_core::mono::action_log::Filter {
        limit: 50,
        ..Default::default()
    };
    locked(&s.store)
        .unwrap()
        .mono_actions(&s.id, &filter)
        .unwrap()
}

#[gpui::test]
fn the_action_log_records_what_why_and_who_approved_and_the_page_filters_it(
    cx: &mut TestAppContext,
) {
    use monocode_core::mono::action_log::{Approver, Outcome};
    let s = setup(cx);
    cx.executor().allow_parking();
    set(&s, cx, |a| {
        a.classes.insert(Class::Habits, Level::Propose);
    });
    let mut input = habit();
    input["intent"] = json!({"why":"a digest each morning","basedOn":"the user's message"});
    let reply = call(&s, "log-add", "habits.add", input, cx)
        .try_recv()
        .unwrap()
        .unwrap();
    let card = reply["approvalId"].as_str().unwrap().to_owned();
    let queue = approval::queue_for(&s.id);
    wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    // Answered from a paired device: the row says so.
    assert!(queue.answer_from(&card, UserAnswer::AllowOnce, approval::Answerer::Device));
    wait_for(cx, |_| {
        log_rows(&s)
            .iter()
            .any(|e| e.outcome == Outcome::Done && e.action == "habits.add")
    });
    let rows = log_rows(&s);
    let done = rows.iter().find(|e| e.outcome == Outcome::Done).unwrap();
    assert_eq!(done.approver, Some(Approver::Device));
    assert!(done.approved_at.is_some());
    assert_eq!(done.level, Level::Propose);
    assert_eq!(done.why.as_deref(), Some("a digest each morning"));
    assert_eq!(done.based_on.as_deref(), Some("the user's message"));
    assert_eq!(done.card.as_deref(), Some(card.as_str()));
    assert!(
        rows.iter()
            .any(|e| e.outcome == Outcome::Waiting && e.card.as_deref() == Some(card.as_str())),
        "the open card is a row of its own"
    );

    // Observe refuses and the refusal is a row; a read is not.
    set(&s, cx, |a| {
        a.classes.clear();
        a.level = Level::Observe;
    });
    assert!(
        call(&s, "log-refused", "habits.add", habit(), cx)
            .try_recv()
            .unwrap()
            .is_err()
    );
    assert!(
        call(&s, "log-read", "habits.list", json!({}), cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
    wait_for(cx, |_| {
        log_rows(&s).iter().any(|e| e.outcome == Outcome::Refused)
    });
    let rows = log_rows(&s);
    assert!(rows.iter().all(|e| e.action != "habits.list"));
    let refused = rows.iter().find(|e| e.outcome == Outcome::Refused).unwrap();
    assert_eq!(refused.level, Level::Observe);
    let done_seq = rows
        .iter()
        .find(|e| e.outcome == Outcome::Done)
        .unwrap()
        .seq;

    // Settings > Action log shows both and filters by outcome.
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    click(&mut visual, "mono-settings-Action log");
    visual.run_until_parked();
    visual.refresh().unwrap();
    let row = |seq: i64| Box::leak(format!("mono-action-{seq}").into_boxed_str()) as &'static str;
    assert!(visual.debug_bounds(row(done_seq)).is_some());
    assert!(visual.debug_bounds(row(refused.seq)).is_some());
    click(&mut visual, "action-log-outcome-3");
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds(row(refused.seq)).is_some());
    assert!(visual.debug_bounds(row(done_seq)).is_none());
}

#[gpui::test]
fn a_mono_cannot_pile_up_approval_cards(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    set(&s, cx, |a| a.level = Level::Propose);
    let queue = approval::queue_for(&s.id);
    for index in 0..autonomy::MAX_OPEN_CARDS {
        let reply = call(&s, &format!("pile-{index}"), "habits.add", habit(), cx)
            .try_recv()
            .unwrap()
            .unwrap();
        let card = reply["approvalId"].as_str().unwrap().to_owned();
        wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    }
    let error = call(&s, "pile-over", "habits.add", habit(), cx)
        .try_recv()
        .unwrap()
        .unwrap_err();
    assert_eq!(error, autonomy::TOO_MANY_CARDS);
    // Answering one makes room again.
    let first = queue.pending()[0].id.clone();
    assert!(queue.answer(&first, UserAnswer::Deny));
    wait_for(cx, |_| queue.pending().len() < autonomy::MAX_OPEN_CARDS);
    let reply = call(&s, "pile-room", "habits.add", habit(), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    assert_eq!(reply["status"], "waitingForApproval");
}
