//! Mono actions (`mono::quick_actions`): one click sends the action's prompt to the Mono's chat as
//! the user's message, Settings > Actions defines them and the Overview and a paired device run
//! them. The turn runs like any other (the task categories that capped it were removed, #316).
use super::tests::{Setup, call, setup};
use super::workflows_ui::tests::click;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::action_log::Level;
use monocode_core::mono::quick_actions::QuickAction;
use serde_json::json;

fn habit() -> serde_json::Value {
    json!({"name":"Digest","instructions":"Summarize changes","schedule":{"kind":"daily","time":"09:00"}})
}

/// A Mono with one action; its chat, idle, records what it is sent instead of starting a provider.
fn with_action(s: &Setup, cx: &mut TestAppContext) {
    let id = s.id.clone();
    s.manager.update(cx, |m, cx| {
        m.roster.get_mut(&id).unwrap().quick_actions = vec![QuickAction {
            id: "qa1".into(),
            name: "Upgrade".into(),
            prompt: "Upgrade the VPS on {{date}} for {{mono}}".into(),
        }];
        m.chats[&id].update(cx, |v, _| {
            v.test_hold_launches();
        });
    });
    cx.run_until_parked();
}

/// The text of message `message`, moved from the outbox to in flight as `dispatch` would.
fn put_in_flight(s: &Setup, message: &str, cx: &mut TestAppContext) -> String {
    s.manager.update(cx, |m, _| {
        if let Some(sent) = m.inflight.get(&s.id).filter(|sent| sent.id == message) {
            return sent.text.clone();
        }
        let outbox = &mut m.roster.get_mut(&s.id).unwrap().outbox;
        let index = outbox.iter().position(|q| q.id == message).unwrap();
        let sent = outbox.remove(index);
        let text = sent.text.clone();
        m.inflight.insert(s.id.clone(), sent);
        text
    })
}

#[gpui::test]
fn a_mono_action_runs_its_prompt_in_the_chat(cx: &mut TestAppContext) {
    let s = setup(cx);
    with_action(&s, cx);
    let message = s
        .manager
        .update(cx, |m, cx| m.run_quick_action(&s.id, "qa1", cx))
        .unwrap();
    let text = put_in_flight(&s, &message, cx);
    assert!(
        text.starts_with("[Action: Upgrade]\n\nUpgrade the VPS on "),
        "{text}"
    );
    assert!(!text.contains("{{"), "placeholders are filled in: {text}");
    // Nothing about the turn is saved with the Mono.
    s.manager.read_with(cx, |m, _| {
        let saved = serde_json::to_value(m.roster.get(&s.id).unwrap()).unwrap();
        assert!(saved.get("quickTurns").is_none(), "{saved}");
    });
    // A second click while that turn runs would join it: refused.
    let busy = s
        .manager
        .update(cx, |m, cx| m.run_quick_action(&s.id, "qa1", cx))
        .unwrap_err();
    assert_eq!(busy, monocode_core::mono::quick_actions::BUSY);
    let unknown = s
        .manager
        .update(cx, |m, cx| m.run_quick_action(&s.id, "qa-missing", cx))
        .unwrap_err();
    assert!(unknown.contains("no longer exists"), "{unknown}");

    // The turn acts like any other: a change runs at once and is logged at Act.
    let reply = call(&s, "qa-add", "habits.add", habit(), cx)
        .try_recv()
        .unwrap();
    assert!(reply.is_ok(), "{reply:?}");
    assert_eq!(habits::load(&s.root, &s.id).unwrap().len(), 1);
    for _ in 0..200 {
        cx.run_until_parked();
        if !log_rows(&s).is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let rows = log_rows(&s);
    let done = rows.iter().find(|e| e.action == "habits.add").unwrap();
    assert_eq!(done.level, Level::Act);
    assert_eq!(done.task, None);
}

#[gpui::test]
fn a_paired_device_runs_an_action_and_sees_it_in_the_profile(cx: &mut TestAppContext) {
    let s = setup(cx);
    with_action(&s, cx);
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
    assert_eq!(
        actions[0],
        json!({"id": "qa1", "name": "Upgrade", "prompt": "Upgrade the VPS on {{date}} for {{mono}}"})
    );
}

#[gpui::test]
fn the_actions_page_adds_edits_and_removes_an_action_and_the_overview_runs_it(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    with_action(&s, cx);
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&s.id).unwrap().quick_actions.clear();
    });
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    click(&mut visual, "mono-settings-Actions");
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("mono-quick-actions-page").is_some());

    // A new action.
    let fill = |visual: &mut VisualTestContext, name: &str, prompt: &str| {
        s.manager.update(visual, |m, cx| {
            for (key, text) in [("quick-action-name", name), ("quick-action-prompt", prompt)] {
                m.fields[key].update(cx, |f, cx| f.set_text(text.to_owned(), cx));
            }
        });
    };
    fill(&mut visual, "Upgrade", "Upgrade the VPS");
    click(&mut visual, "quick-action-save");
    visual.run_until_parked();
    let saved = s.manager.read_with(&visual, |m, _| {
        m.roster.get(&s.id).unwrap().quick_actions.clone()
    });
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].name, "Upgrade");

    // An empty name is refused and nothing changes.
    fill(&mut visual, " ", "x");
    click(&mut visual, "quick-action-save");
    visual.run_until_parked();
    s.manager.read_with(&visual, |m, _| {
        assert_eq!(m.roster.get(&s.id).unwrap().quick_actions.len(), 1)
    });

    // Edit it: renamed.
    visual.refresh().unwrap();
    click(&mut visual, "quick-action-edit-0");
    fill(&mut visual, "Upgrade now", "Upgrade the VPS today");
    click(&mut visual, "quick-action-save");
    visual.run_until_parked();
    let edited = s.manager.read_with(&visual, |m, _| {
        m.roster.get(&s.id).unwrap().quick_actions.clone()
    });
    assert_eq!(edited.len(), 1);
    assert_eq!(edited[0].id, saved[0].id);
    assert_eq!(edited[0].name, "Upgrade now");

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
            .chain(m.inflight.get(&s.id))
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
