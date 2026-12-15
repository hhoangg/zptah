//! Mono actions (`mono::quick_actions`): one click sends the action's prompt to the Mono's chat as
//! the user's message, the gate caps that turn at the action's task category, a removed category
//! refuses the run, Settings > Actions defines them and the Overview and a paired device run them.
use super::tests::{Setup, call, setup};
use super::workflows_ui::tests::click;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::autonomy::{Level, TaskCategory};
use monocode_core::mono::quick_actions::QuickAction;
use serde_json::json;

fn habit() -> serde_json::Value {
    json!({"name":"Digest","instructions":"Summarize changes","schedule":{"kind":"daily","time":"09:00"}})
}

/// A Mono at Act with a "VPS upgrades" category at Propose and one action in it; its chat, idle,
/// records what it is sent instead of starting a provider.
fn with_action(s: &Setup, category: &str, cx: &mut TestAppContext) {
    let id = s.id.clone();
    let session = s.session;
    let category = category.to_owned();
    s.manager.update(cx, |m, cx| {
        m.set_autonomy(
            &id,
            |a| {
                a.tasks = vec![TaskCategory {
                    name: "VPS upgrades".into(),
                    level: Level::Propose,
                }]
            },
            cx,
        );
        m.roster.get_mut(&id).unwrap().quick_actions = vec![QuickAction {
            id: "qa1".into(),
            name: "Upgrade".into(),
            prompt: "Upgrade the VPS on {{date}} for {{mono}}".into(),
            category: Some(category),
        }];
        m.chats[&session].update(cx, |v, _| {
            v.test_hold_launches();
        });
    });
    cx.run_until_parked();
}

/// The text of message `message`, moved from the outbox to in flight as `dispatch` would.
fn put_in_flight(s: &Setup, message: &str, cx: &mut TestAppContext) -> String {
    s.manager.update(cx, |m, _| {
        if let Some(sent) = m.inflight.get(&s.session).filter(|sent| sent.id == message) {
            return sent.text.clone();
        }
        let outbox = &mut m.roster.get_mut(&s.id).unwrap().outbox;
        let index = outbox.iter().position(|q| q.id == message).unwrap();
        let sent = outbox.remove(index);
        let text = sent.text.clone();
        m.inflight.insert(s.session, sent);
        text
    })
}

#[gpui::test]
fn a_mono_action_runs_its_prompt_in_the_chat_capped_at_its_category(cx: &mut TestAppContext) {
    let s = setup(cx);
    // The card waits on a thread of its own.
    cx.executor().allow_parking();
    with_action(&s, "VPS upgrades", cx);
    let message = s
        .manager
        .update(cx, |m, cx| m.run_quick_action(&s.id, "qa1", cx))
        .unwrap();
    let text = put_in_flight(&s, &message, cx);
    assert!(
        text.starts_with("[Action: Upgrade] Autonomy for this turn: Propose (VPS upgrades)."),
        "{text}"
    );
    // The cap is saved with the Mono, so it holds after a restart.
    s.manager.read_with(cx, |m, _| {
        let saved = serde_json::to_value(m.roster.get(&s.id).unwrap()).unwrap();
        assert_eq!(saved["quickTurns"][0]["message"], message.as_str());
        assert_eq!(saved["quickTurns"][0]["level"], "propose");
    });
    // A second click while that turn runs would join it at the Mono's own levels: refused.
    let busy = s
        .manager
        .update(cx, |m, cx| m.run_quick_action(&s.id, "qa1", cx))
        .unwrap_err();
    assert_eq!(busy, monocode_core::mono::quick_actions::BUSY);
    assert!(!text.contains("{{"), "placeholders are filled in: {text}");

    // The Mono runs at Act, but this turn asks first, and the call belongs to the category.
    let reply = call(&s, "qa-add", "habits.add", habit(), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    assert_eq!(reply["status"], "waitingForApproval");
    assert!(habits::load(&s.root, &s.id).unwrap().is_empty());
    for _ in 0..200 {
        cx.run_until_parked();
        if !log_rows(&s).is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let rows = log_rows(&s);
    let waiting = rows.iter().find(|e| e.action == "habits.add").unwrap();
    assert_eq!(waiting.level, Level::Propose);
    assert_eq!(waiting.task.as_deref(), Some("VPS upgrades"));

    // Once the turn is over, the Mono's own level applies again.
    s.manager.update(cx, |m, _| {
        m.inflight.remove(&s.session);
    });
    let reply = call(&s, "after-add", "habits.add", habit(), cx)
        .try_recv()
        .unwrap();
    assert!(reply.is_ok(), "{reply:?}");
    assert_eq!(habits::load(&s.root, &s.id).unwrap().len(), 1);
}

#[gpui::test]
fn a_mono_action_whose_category_was_removed_does_not_run(cx: &mut TestAppContext) {
    let s = setup(cx);
    with_action(&s, "Gone", cx);
    let before = s
        .manager
        .read_with(cx, |m, _| m.roster.get(&s.id).unwrap().outbox.len());
    let error = s
        .manager
        .update(cx, |m, cx| m.run_quick_action(&s.id, "qa1", cx))
        .unwrap_err();
    assert!(error.contains("was removed"), "{error}");
    let unknown = s
        .manager
        .update(cx, |m, cx| m.run_quick_action(&s.id, "qa-missing", cx))
        .unwrap_err();
    assert!(unknown.contains("no longer exists"), "{unknown}");
    s.manager.read_with(cx, |m, _| {
        assert_eq!(m.roster.get(&s.id).unwrap().outbox.len(), before);
        assert!(m.roster.get(&s.id).unwrap().quick_turns.is_empty());
    });
}

#[gpui::test]
fn a_paired_device_runs_an_action_and_sees_it_in_the_profile(cx: &mut TestAppContext) {
    let s = setup(cx);
    with_action(&s, "VPS upgrades", cx);
    let reply = s
        .manager
        .update(cx, |m, cx| {
            m.mobile_run_action(&s.id, &json!({"actionId": "qa1"}), cx)
        })
        .unwrap();
    assert_eq!(reply["queued"], true);
    let message = reply["messageId"].as_str().unwrap().to_owned();
    assert!(put_in_flight(&s, &message, cx).starts_with("[Action: Upgrade]"));
    assert!(
        s.manager
            .update(cx, |m, cx| m.mobile_run_action(&s.id, &json!({}), cx))
            .is_err()
    );
    let profile = s
        .manager
        .update(cx, |m, cx| m.mobile_profile(&s.id, &[], cx))
        .unwrap();
    let actions = profile["quickActions"].as_array().unwrap();
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0]["name"], "Upgrade");
    assert_eq!(actions[0]["level"], "propose");
}

#[gpui::test]
fn the_actions_page_adds_edits_and_removes_an_action_and_the_overview_runs_it(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    with_action(&s, "VPS upgrades", cx);
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&s.id).unwrap().quick_actions.clear();
    });
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    click(&mut visual, "mono-settings-Actions");
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("mono-quick-actions-page").is_some());

    // A new action in the category.
    let fill = |visual: &mut VisualTestContext, name: &str, prompt: &str| {
        s.manager.update(visual, |m, cx| {
            for (key, text) in [("quick-action-name", name), ("quick-action-prompt", prompt)] {
                m.fields[key].update(cx, |f, cx| f.set_text(text.to_owned(), cx));
            }
        });
    };
    fill(&mut visual, "Upgrade", "Upgrade the VPS");
    click(&mut visual, "quick-action-category-1");
    click(&mut visual, "quick-action-save");
    visual.run_until_parked();
    let saved = s.manager.read_with(&visual, |m, _| {
        m.roster.get(&s.id).unwrap().quick_actions.clone()
    });
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "Upgrade");
    assert_eq!(saved[0].category.as_deref(), Some("VPS upgrades"));

    // An empty name is refused and nothing changes.
    fill(&mut visual, " ", "x");
    click(&mut visual, "quick-action-save");
    visual.run_until_parked();
    s.manager.read_with(&visual, |m, _| {
        assert_eq!(m.roster.get(&s.id).unwrap().quick_actions.len(), 1)
    });

    // Edit it: renamed, no category.
    visual.refresh().unwrap();
    click(&mut visual, "quick-action-edit-0");
    fill(&mut visual, "Upgrade now", "Upgrade the VPS today");
    click(&mut visual, "quick-action-category-0");
    click(&mut visual, "quick-action-save");
    visual.run_until_parked();
    let edited = s.manager.read_with(&visual, |m, _| {
        m.roster.get(&s.id).unwrap().quick_actions.clone()
    });
    assert_eq!(edited.len(), 1);
    assert_eq!(edited[0].id, saved[0].id);
    assert_eq!(edited[0].name, "Upgrade now");
    assert_eq!(edited[0].category, None);

    // The Overview runs it with one click.
    s.manager.update(&mut visual, |m, cx| {
        m.settings = None;
        cx.notify();
    });
    visual.run_until_parked();
    visual.refresh().unwrap();
    click(&mut visual, "quick-action-run-0");
    visual.run_until_parked();
    s.manager.read_with(&visual, |m, _| {
        let mono = m.roster.get(&s.id).unwrap();
        let sent = mono
            .outbox
            .iter()
            .chain(m.inflight.get(&s.session))
            .any(|q| q.text == "[Action: Upgrade now]\n\nUpgrade the VPS today");
        assert!(sent, "{:?}", mono.outbox);
    });

    // Removed from the settings page.
    s.manager.update(&mut visual, |m, cx| {
        m.settings = Some(SettingsSection::Actions);
        cx.notify();
    });
    visual.run_until_parked();
    visual.refresh().unwrap();
    click(&mut visual, "quick-action-remove-0");
    visual.run_until_parked();
    s.manager.read_with(&visual, |m, _| {
        assert!(m.roster.get(&s.id).unwrap().quick_actions.is_empty())
    });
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

/// Ends the Mono's turn with `status` through the chat's own change notification.
fn end_turn(s: &Setup, status: &str, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, cx| {
        m.chats[&s.session].update(cx, |v, _| {
            v.set_busy_for_test(false);
            v.set_status_for_test(status);
        });
        m.chat_changed(&s.id, cx);
    });
}

#[gpui::test]
fn a_failed_action_message_sent_again_keeps_its_cap_under_the_new_id(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    with_action(&s, "VPS upgrades", cx);
    let message = s
        .manager
        .update(cx, |m, cx| m.run_quick_action(&s.id, "qa1", cx))
        .unwrap();
    put_in_flight(&s, &message, cx);
    // The turn fails: the message is put back at the front under a fresh id, and the cap follows.
    end_turn(&s, "Error: the provider failed", cx);
    let again = s.manager.read_with(cx, |m, _| {
        let mono = m.roster.get(&s.id).unwrap();
        let queued = &mono.outbox[0];
        assert_ne!(queued.id, message, "a fresh id");
        assert!(queued.error.is_some());
        assert_eq!(mono.quick_turns.len(), 1);
        assert_eq!(mono.quick_turns[0].message, queued.id);
        assert_eq!(mono.quick_turns[0].level, Level::Propose);
        queued.id.clone()
    });
    // Sent again, the cap is still on the message in flight.
    put_in_flight(&s, &again, cx);
    s.manager.read_with(cx, |m, _| {
        assert_eq!(m.inflight[&s.session].id, again);
        let turn = &m.roster.get(&s.id).unwrap().quick_turns[0];
        assert_eq!(
            (turn.message.as_str(), turn.level),
            (again.as_str(), Level::Propose)
        );
    });
    // It succeeds: the turn is over and its cap is dropped.
    end_turn(&s, "Ready", cx);
    s.manager.read_with(cx, |m, _| {
        assert!(m.roster.get(&s.id).unwrap().quick_turns.is_empty());
    });
}

#[gpui::test]
fn a_failed_action_message_still_queued_keeps_its_id_and_its_cap(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.executor().allow_parking();
    with_action(&s, "VPS upgrades", cx);
    let message = s
        .manager
        .update(cx, |m, cx| m.run_quick_action(&s.id, "qa1", cx))
        .unwrap();
    put_in_flight(&s, &message, cx);
    // A retry already put it back in the outbox before the failed turn ended.
    s.manager.update(cx, |m, _| {
        let sent = m.inflight[&s.session].clone();
        m.roster.get_mut(&s.id).unwrap().outbox.push(sent);
    });
    end_turn(&s, "Error: the provider failed", cx);
    s.manager.read_with(cx, |m, _| {
        let mono = m.roster.get(&s.id).unwrap();
        assert_eq!(mono.outbox[0].id, message);
        assert_eq!(mono.quick_turns[0].message, message);
    });
}
