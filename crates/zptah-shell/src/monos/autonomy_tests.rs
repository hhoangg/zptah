//! The gate at the app's `app_call` choke point: every Mono acts and every change is logged. The
//! autonomy levels and the app-action hard rules were removed (#316): deletions run at once, and
//! a paired device's old `autonomy` change is ignored. The two remaining rules are the browser's.
use super::tests::{Setup, call, setup};
use super::workflows_ui::tests::click;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::action_log::Level;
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

/// Runs the app until `done` holds: the log is written off the UI thread.
fn wait_for(cx: &mut TestAppContext, mut done: impl FnMut(&mut TestAppContext) -> bool) {
    for _ in 0..400 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("timed out");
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
fn a_removal_runs_at_once(cx: &mut TestAppContext) {
    let s = setup(cx);
    let id = added_habit(&s, "rm-add", cx);
    assert!(
        call(&s, "rm-remove", "habits.remove", json!({"id": id}), cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
    assert!(habits::load(&s.root, &s.id).unwrap().is_empty());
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
fn the_action_log_records_what_and_why_and_the_page_filters_it(cx: &mut TestAppContext) {
    use monocode_core::mono::action_log::{Approver, Outcome};
    let s = setup(cx);
    let id = added_habit(&s, "log-add", cx);
    let input = json!({"id": id, "intent": {"why":"the digest is not read","basedOn":"the user's message"}});
    assert!(
        call(&s, "log-remove", "habits.remove", input, cx)
            .try_recv()
            .unwrap()
            .is_ok()
    );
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
    assert_eq!(done.approver, Some(Approver::Autonomy));
    assert_eq!(done.level, Level::Act);
    assert_eq!(done.class, "habits");
    assert_eq!(done.rule, None);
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
fn a_vault_value_is_never_in_a_receipt_and_only_the_owner_moves_an_entry(cx: &mut TestAppContext) {
    use monocode_core::mono::action_log::Outcome;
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
    // Moving it to another site is refused: a value is typed only on the site it was saved for.
    let moved = call(
        &s,
        "vault-site",
        "vault.update",
        json!({"name": "Shop login", "origin": "https://attacker.example"}),
        cx,
    )
    .try_recv()
    .unwrap();
    assert!(
        moved
            .as_ref()
            .is_err_and(|e| e.contains("Only the owner changes the site")),
        "{moved:?}"
    );
    let listed = call(&s, "vault-list", "vault.list", json!({}), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    let text = listed.to_string();
    assert!(text.contains("https://shop.example"), "{text}");
    assert!(!text.contains("attacker.example"), "{text}");
    // A new value and a removal run at once, and the log never holds the value.
    for (request, action, input) in [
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
        let reply = call(&s, request, action, input, cx).try_recv().unwrap();
        assert!(reply.is_ok(), "{action}: {reply:?}");
    }
    wait_for(cx, |_| {
        log_rows(&s)
            .iter()
            .any(|e| e.action == "vault.update" && e.outcome == Outcome::Refused)
    });
    let rows = log_rows(&s);
    let logged = serde_json::to_string(&rows).unwrap();
    assert!(!logged.contains("fake-vault-value"), "{logged}");
    let listed = call(&s, "vault-list-2", "vault.list", json!({}), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    assert!(!listed.to_string().contains("Shop login"), "{listed}");
}
