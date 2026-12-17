//! The gate at the app's `app_call` choke point: every Mono acts and every change is logged; a
//! merge, a force-push or a deletion (the hard rules) opens an approval card and runs only when
//! the owner approves. The autonomy levels were removed (#316): a paired device's old `autonomy`
//! change is ignored.
use super::tests::{Setup, call, setup};
use super::workflows_ui::tests::click;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::action_log::Level;
use monocode_core::mono::autonomy;
use monocode_core::mono::browser::trust::approval::{self, UserAnswer};
use serde_json::json;

fn habit() -> serde_json::Value {
    json!({"name":"Digest","instructions":"Summarize changes","schedule":{"kind":"daily","time":"09:00"}})
}

/// Adds a habit and returns its id.
fn added_habit(s: &Setup, name: &str, cx: &mut TestAppContext) -> String {
    assert!(
        call(s, name, "habits.add", habit(), cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
    habits::load(&s.root, &s.id)
        .unwrap()
        .last()
        .unwrap()
        .id
        .clone()
}

/// Runs the app until `done` holds: the log is written off the UI thread, a card waits on a
/// thread of its own.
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
fn every_mono_acts_on_a_change_reads_and_its_own_notes(cx: &mut TestAppContext) {
    let s = setup(cx);
    assert!(
        call(&s, "act-add", "habits.add", habit(), cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
    assert_eq!(habits::load(&s.root, &s.id).unwrap().len(), 1);
    assert!(
        call(&s, "act-list", "habits.list", json!({}), cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
    assert!(
        call(
            &s,
            "act-memory",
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
fn a_removal_opens_a_card_and_runs_only_when_the_owner_approves(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    let id = added_habit(&s, "rule-add", cx);
    let mut input = json!({"id": id});
    input["intent"] = json!({"why":"the digest is no longer needed"});
    let reply = call(&s, "rule-remove", "habits.remove", input, cx)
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
    let open = queue.pending().into_iter().find(|c| c.id == card).unwrap();
    assert_eq!(open.tool, "habits.remove");
    assert_eq!(open.session_id, autonomy::CARD_SESSION);
    assert_eq!(
        open.facts.purpose.as_deref(),
        Some("the digest is no longer needed")
    );
    // The model cannot answer its own card: only the queue's answer (the owner's click) runs it.
    assert!(queue.answer(&card, UserAnswer::AllowOnce));
    wait_for(cx, |_| habits::load(&s.root, &s.id).unwrap().is_empty());
    wait_for(cx, |cx| chat_saw(&s, cx, "Approved: habits.remove"));
}

#[gpui::test]
fn a_declined_card_changes_nothing_and_tells_the_chat(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    let id = added_habit(&s, "decline-add", cx);
    let reply = call(&s, "decline-remove", "habits.remove", json!({"id": id}), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    let card = reply["approvalId"].as_str().unwrap().to_owned();
    let queue = approval::queue_for(&s.id);
    wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    assert!(queue.answer(&card, UserAnswer::Deny));
    wait_for(cx, |cx| chat_saw(&s, cx, "Not approved: habits.remove"));
    assert_eq!(habits::load(&s.root, &s.id).unwrap().len(), 1);
}

#[gpui::test]
fn a_mono_cannot_pile_up_approval_cards(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    let id = added_habit(&s, "pile-add", cx);
    let queue = approval::queue_for(&s.id);
    let remove = json!({"id": id});
    for index in 0..autonomy::MAX_OPEN_CARDS {
        let reply = call(
            &s,
            &format!("pile-{index}"),
            "habits.remove",
            remove.clone(),
            cx,
        )
        .try_recv()
        .unwrap()
        .unwrap();
        let card = reply["approvalId"].as_str().unwrap().to_owned();
        wait_for(cx, |_| queue.pending().iter().any(|c| c.id == card));
    }
    let error = call(&s, "pile-over", "habits.remove", remove.clone(), cx)
        .try_recv()
        .unwrap()
        .unwrap_err();
    assert_eq!(error, autonomy::TOO_MANY_CARDS);
    // Answering one makes room again.
    let first = queue.pending()[0].id.clone();
    assert!(queue.answer(&first, UserAnswer::Deny));
    wait_for(cx, |_| queue.pending().len() < autonomy::MAX_OPEN_CARDS);
    let reply = call(&s, "pile-room", "habits.remove", remove, cx)
        .try_recv()
        .unwrap()
        .unwrap();
    assert_eq!(reply["status"], "waitingForApproval");
}

#[gpui::test]
fn a_paired_device_has_no_autonomy_to_change(cx: &mut TestAppContext) {
    let s = setup(cx);
    let id = s.id.clone();
    // An older web app may still send `autonomy`: it is ignored, the rest still applies.
    s.manager
        .update(cx, |m, cx| {
            m.mobile_update(
                &id,
                &json!({"name": "Ops", "autonomy": {"level": "observe"}}),
                cx,
            )
        })
        .unwrap();
    let profile = s
        .manager
        .update(cx, |m, cx| m.mobile_profile(&s.id, &[], cx))
        .unwrap();
    assert!(profile.get("autonomy").is_none(), "{profile}");
    let name = s
        .manager
        .read_with(cx, |m, _| m.roster.get(&s.id).unwrap().name.clone());
    assert_eq!(name, "Ops");
    // And the Mono still acts.
    assert!(
        call(&s, "device-add", "habits.add", habit(), cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
}

#[gpui::test]
fn the_settings_have_no_autonomy_page(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    click(&mut visual, "mono-settings-Action log");
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("mono-settings-Autonomy").is_none());
    assert!(visual.debug_bounds("mono-settings-Action log").is_some());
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
    let id = added_habit(&s, "log-add", cx);
    let added = log_rows(&s)
        .into_iter()
        .find(|e| e.action == "habits.add")
        .unwrap();
    assert_eq!(added.approver, Some(Approver::Autonomy));
    assert_eq!(added.rule, None);
    let input = json!({"id": id, "intent": {"why":"the digest is not read","basedOn":"the user's message"}});
    let reply = call(&s, "log-remove", "habits.remove", input, cx)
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
            .any(|e| e.outcome == Outcome::Done && e.action == "habits.remove")
    });
    let rows = log_rows(&s);
    let done = rows
        .iter()
        .find(|e| e.outcome == Outcome::Done && e.action == "habits.remove")
        .unwrap();
    assert_eq!(done.approver, Some(Approver::Device));
    assert!(done.approved_at.is_some());
    assert_eq!(done.level, Level::Act);
    assert_eq!(done.class, "habits");
    assert_eq!(done.rule.as_deref(), Some("no-deletion"));
    assert_eq!(done.card.as_deref(), Some(card.as_str()));
    assert_eq!(done.why.as_deref(), Some("the digest is not read"));
    assert_eq!(done.based_on.as_deref(), Some("the user's message"));

    // A call the app refuses anyway is a row; a read is not.
    assert!(
        call(
            &s,
            "log-refused",
            "projects.add",
            json!({"path": "/definitely/not/a/folder/zptah-test"}),
            cx
        )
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
    assert_eq!(refused.level, Level::Act);
    let done_seq = done.seq;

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
fn a_vault_value_is_never_in_a_receipt_and_re_pointing_an_entry_asks(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    let input =
        json!({"name": "Shop", "value": "fake-vault-value-123", "origin": "https://shop.example"});
    let added = call(&s, "vault-add", "vault.add", input.clone(), cx)
        .try_recv()
        .unwrap();
    assert!(added.is_ok(), "{added:?}");
    // The receipt kept for a retry holds neither the value nor a hash of the input with it.
    let key = format!(
        "mono-app-receipt:{}:{}",
        s.session,
        mono::files::content_hash("vault-add")
    );
    let receipt = locked(&s.store).unwrap().setting(&key).unwrap().unwrap();
    assert!(!receipt.contains("fake-vault-value"), "{receipt}");
    let verifier = mono::files::content_hash(&format!("vault.add:{input}"));
    assert!(!receipt.contains(&verifier), "{receipt}");
    // A retry with the same request id still answers the first result.
    let retry = call(&s, "vault-add", "vault.add", input, cx)
        .try_recv()
        .unwrap();
    assert_eq!(retry, added);
    // A rename runs at once.
    let renamed = call(
        &s,
        "vault-rename",
        "vault.update",
        json!({"name": "Shop", "newName": "Shop login"}),
        cx,
    )
    .try_recv()
    .unwrap()
    .unwrap();
    assert_ne!(renamed["status"], "waitingForApproval", "{renamed}");
    // Re-pointing it, giving it a new value or removing it waits for the owner, and nothing
    // changes before they approve.
    for (request, action, input) in [
        (
            "vault-site",
            "vault.update",
            json!({"name": "Shop login", "origin": "https://attacker.example"}),
        ),
        (
            "vault-value",
            "vault.update",
            json!({"name": "Shop login", "value": "fake-vault-value-456"}),
        ),
        (
            "vault-remove",
            "vault.remove",
            json!({"name": "Shop login"}),
        ),
    ] {
        let reply = call(&s, request, action, input, cx)
            .try_recv()
            .unwrap()
            .unwrap();
        assert_eq!(reply["status"], "waitingForApproval", "{action}: {reply}");
        assert!(
            reply["because"].as_str().unwrap().contains("vault entry"),
            "{reply}"
        );
    }
    let queue = approval::queue_for(&s.id);
    wait_for(cx, |_| queue.pending().len() >= 3);
    for card in queue.pending() {
        let shown = card.facts.agent_details.clone().unwrap_or_default();
        assert!(!shown.contains("fake-vault-value"), "{shown}");
    }
    let listed = call(&s, "vault-list", "vault.list", json!({}), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    let text = listed.to_string();
    assert!(text.contains("https://shop.example"), "{text}");
    assert!(!text.contains("attacker.example"), "{text}");
}
