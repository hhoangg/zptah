//! Clone Mono dialog (spec 12.3): the prefilled name, the empty name, the clone at the end of the
//! roster with chat type Single and paused habits, and a failed copy.
use super::workflows_ui::tests::click;
use super::*;
use crate::monos::tests::{Setup, setup};
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::{ChatDefaults, ChatType};

fn daily(name: &str) -> Habit {
    let mut h = Habit::new(
        name.into(),
        "Check the build".into(),
        habits::Schedule::default(),
        monocode_core::time::now_ms(),
    )
    .unwrap();
    h.id = format!("h-{}", mono::new_id());
    h
}

fn open(s: &Setup, cx: &mut TestAppContext) {
    let handle: gpui::AnyWindowHandle = s.window.into();
    handle
        .update(cx, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.request_clone(&s.id, w, cx))
        })
        .unwrap();
    cx.run_until_parked();
}

fn typed(s: &Setup, cx: &mut VisualTestContext) -> String {
    s.manager.read_with(cx, |m, cx| {
        m.clone_dialog
            .as_ref()
            .unwrap()
            .input
            .read(cx)
            .content
            .to_string()
    })
}

fn set_name(s: &Setup, text: &str, cx: &mut VisualTestContext) {
    let input = s
        .manager
        .read_with(cx, |m, _| m.clone_dialog.as_ref().unwrap().input.clone());
    input.update(cx, |field, cx| field.set_text(text.into(), cx));
    cx.run_until_parked();
}

fn prepare(s: &Setup, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&s.id).unwrap().name = "Scout".into();
    });
    habits::update(&s.root, &s.id, |list| {
        list.push(daily("Morning"));
        Ok(())
    })
    .unwrap();
}

#[gpui::test]
fn the_dialog_prefills_the_name_and_an_empty_name_disables_clone(cx: &mut TestAppContext) {
    let s = setup(cx);
    prepare(&s, cx);
    open(&s, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    assert!(visual.debug_bounds("mono-clone-dialog").is_some());
    assert_eq!(typed(&s, visual), "Scout (copy)");
    for id in [
        "mono-clone-chat-type",
        "mono-clone-copied",
        "mono-clone-not-copied",
        "mono-clone-note",
    ] {
        assert!(visual.debug_bounds(id).is_some(), "{id}");
    }
    let before = s.manager.read_with(visual, |m, _| m.roster.monos.len());
    set_name(&s, "   ", visual);
    visual.refresh().unwrap();
    click(visual, "mono-clone-confirm");
    visual.run_until_parked();
    s.manager.read_with(visual, |m, _| {
        assert!(
            m.clone_dialog.is_some(),
            "an empty name keeps the dialog open"
        );
        assert_eq!(m.roster.monos.len(), before);
    });
    click(visual, "mono-clone-cancel");
    visual.run_until_parked();
    s.manager.read_with(visual, |m, _| {
        assert!(m.clone_dialog.is_none());
        assert_eq!(m.roster.monos.len(), before);
    });
}

#[gpui::test]
fn the_name_is_cut_to_the_limit(cx: &mut TestAppContext) {
    let s = setup(cx);
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&s.id).unwrap().name = "n".repeat(40);
    });
    open(&s, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    assert_eq!(typed(&s, visual).chars().count(), 40);
}

#[gpui::test]
fn cloning_adds_the_clone_at_the_end_with_paused_habits_and_opens_it(cx: &mut TestAppContext) {
    let s = setup(cx);
    prepare(&s, cx);
    let handle: gpui::AnyWindowHandle = s.window.into();
    handle
        .update(cx, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.create(vec![], w, cx))
        })
        .unwrap();
    cx.run_until_parked();
    open(&s, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    set_name(&s, "Scout 2", visual);
    visual.refresh().unwrap();
    click(visual, "mono-clone-confirm");
    visual.run_until_parked();
    let (copy, count, current) = s.manager.read_with(visual, |m, _| {
        assert!(m.clone_dialog.is_none());
        (
            m.roster.monos.last().unwrap().clone(),
            m.roster.monos.len(),
            m.current().map(|c| c.id.clone()),
        )
    });
    assert_eq!(count, 3);
    assert_eq!(copy.name, "Scout 2");
    assert_ne!(copy.id, s.id);
    assert_eq!(copy.chat_type, ChatType::Single);
    assert!(copy.heartbeat_paused);
    assert_eq!(current.as_deref(), Some(copy.id.as_str()));
    let copied = habits::load(&s.root, &copy.id).unwrap();
    assert_eq!(copied.len(), 1);
    assert!(copied.iter().all(|h| !h.enabled));
    // The source keeps its habit running.
    assert!(
        habits::load(&s.root, &s.id)
            .unwrap()
            .iter()
            .all(|h| h.enabled)
    );
    // The saved roster has it too.
    let saved = monocode_core::mono::Roster::load(&s.store.lock().unwrap()).unwrap();
    assert_eq!(saved.monos.last().unwrap().id, copy.id);
    // The clone opens on its settings, where the heartbeat can be resumed.
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("mono-heartbeat-resume").is_some());
    s.manager.update(visual, |m, cx| m.resume_heartbeat(cx));
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("mono-heartbeat-resume").is_none());
    s.manager.read_with(visual, |m, _| {
        assert!(!m.roster.get(&copy.id).unwrap().heartbeat_paused);
    });
}

#[gpui::test]
fn a_failed_copy_leaves_the_roster_and_shows_the_reason(cx: &mut TestAppContext) {
    let s = setup(cx);
    prepare(&s, cx);
    std::fs::write(s.root.join(&s.id).join("habits.json"), "not json").unwrap();
    open(&s, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    let before = s.manager.read_with(visual, |m, _| m.roster.monos.len());
    click(visual, "mono-clone-confirm");
    visual.run_until_parked();
    s.manager.read_with(visual, |m, _| {
        let dialog = m.clone_dialog.as_ref().expect("the dialog stays open");
        let error = dialog.error.as_deref().unwrap();
        assert!(error.starts_with("Could not clone Scout: "), "{error}");
        assert_eq!(m.roster.monos.len(), before);
    });
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("mono-clone-error").is_some());
    let folders = std::fs::read_dir(&s.root).unwrap().count();
    assert_eq!(folders, 1, "no folder was left for the clone");
}

fn session_of(s: &Setup, id: &str, cx: &mut VisualTestContext) -> i64 {
    s.manager
        .read_with(cx, |m, _| m.roster.get(id).unwrap().session_id)
        .expect("the chat has a session")
}

fn new_mono_with(s: &Setup, defaults: ChatDefaults, cx: &mut VisualTestContext) -> String {
    let id = s.manager.update(cx, |m, _| {
        let id = m.roster.create(vec![]).id.clone();
        m.roster.get_mut(&id).unwrap().chat_defaults = Some(defaults);
        id
    });
    s.manager.update(cx, |m, cx| m.ensure_chat(&id, cx));
    cx.run_until_parked();
    id
}

#[gpui::test]
fn the_first_session_of_a_clone_uses_its_chat_defaults_once(cx: &mut TestAppContext) {
    let s = setup(cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    let id = new_mono_with(
        &s,
        ChatDefaults {
            harness: Some("claude".into()),
            model: Some("model-x".into()),
            effort: Some("high".into()),
            account: None,
            access: None,
        },
        visual,
    );
    let session = session_of(&s, &id, visual);
    let db = s.store.lock().unwrap();
    assert_eq!(
        db.mono_session(session).unwrap().unwrap().provider,
        "claude"
    );
    let settings = db.agent_settings(session).unwrap().unwrap();
    assert_eq!(settings.model.as_deref(), Some("model-x"));
    assert_eq!(settings.effort.as_deref(), Some("high"));
    drop(db);
    s.manager.read_with(visual, |m, _| {
        assert_eq!(m.roster.get(&id).unwrap().chat_defaults, None);
    });
}

#[gpui::test]
fn an_unknown_harness_falls_back_to_the_default_provider_without_its_model(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    let id = new_mono_with(
        &s,
        ChatDefaults {
            harness: Some("no-such-harness".into()),
            model: Some("model-x".into()),
            effort: Some("high".into()),
            account: None,
            access: None,
        },
        visual,
    );
    let session = session_of(&s, &id, visual);
    let db = s.store.lock().unwrap();
    let settings = db.agent_settings(session).unwrap().unwrap();
    assert_ne!(settings.model.as_deref(), Some("model-x"));
    assert_eq!(settings.effort.as_deref(), Some("low"));
}

#[gpui::test]
fn a_clone_of_a_mono_whose_chat_is_not_loaded_reads_the_saved_session(cx: &mut TestAppContext) {
    let s = setup(cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    let id = new_mono_with(
        &s,
        ChatDefaults {
            harness: Some("claude".into()),
            model: Some("model-x".into()),
            effort: Some("high".into()),
            account: None,
            access: None,
        },
        visual,
    );
    s.manager.update(visual, |m, _| {
        m.drop_chat_for_test(&id);
    });
    let handle: gpui::AnyWindowHandle = s.window.into();
    handle
        .update(visual, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.request_clone(&id, w, cx))
        })
        .unwrap();
    visual.run_until_parked();
    visual.refresh().unwrap();
    click(visual, "mono-clone-confirm");
    visual.run_until_parked();
    let copy = s
        .manager
        .read_with(visual, |m, _| m.roster.monos.last().unwrap().clone());
    assert_ne!(copy.id, id);
    // The chat of the clone is created once the page opened: its session carries the settings
    // read from the source's saved session, and the defaults are used up.
    assert_eq!(copy.chat_defaults, None);
    let session = copy.session_id.expect("the clone's chat was created");
    let db = s.store.lock().unwrap();
    let got = (
        db.mono_session(session).unwrap().unwrap().provider,
        db.agent_settings(session).unwrap().unwrap().model,
    );
    assert_eq!(got, ("claude".to_string(), Some("model-x".to_string())));
}

#[gpui::test]
fn a_finished_copy_is_kept_when_the_dialog_is_gone(cx: &mut TestAppContext) {
    let s = setup(cx);
    prepare(&s, cx);
    open(&s, cx);
    let handle: gpui::AnyWindowHandle = s.window.into();
    let before = s.manager.read_with(cx, |m, _| m.roster.monos.len());
    handle
        .update(cx, |_, w, cx| {
            s.manager.update(cx, |m, cx| m.confirm_clone(w, cx))
        })
        .unwrap();
    // The dialog disappears while the copy is still running.
    s.manager.update(cx, |m, _| m.clone_dialog = None);
    cx.run_until_parked();
    let (count, last) = s.manager.read_with(cx, |m, _| {
        (
            m.roster.monos.len(),
            m.roster.monos.last().unwrap().id.clone(),
        )
    });
    assert_eq!(count, before + 1);
    assert!(s.root.join(&last).is_dir());
}

#[gpui::test]
fn a_paused_heartbeat_is_not_a_candidate_until_resumed(cx: &mut TestAppContext) {
    let s = setup(cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    let candidates = |visual: &mut VisualTestContext| {
        s.manager
            .read_with(visual, |m, cx| m.heartbeat_candidate_ids(cx))
    };
    s.manager.update(visual, |m, _| {
        let mono = m.roster.get_mut(&s.id).unwrap();
        assert!(mono.session_id.is_some());
        mono.heartbeat_minutes = 30;
        mono.heartbeat_paused = false;
    });
    assert!(candidates(visual).contains(&s.id));
    s.manager.update(visual, |m, _| {
        m.roster.get_mut(&s.id).unwrap().heartbeat_paused = true;
    });
    assert!(!candidates(visual).contains(&s.id));
    s.manager.update(visual, |m, cx| m.resume_heartbeat(cx));
    assert!(candidates(visual).contains(&s.id));
}

#[gpui::test]
fn the_first_session_uses_an_existing_account_and_keeps_it(cx: &mut TestAppContext) {
    let s = setup(cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    let account = visual.update(|_, cx| {
        let center = crate::accounts::get(cx).expect("the shell installs the accounts");
        center.update(cx, |c, _| {
            c.book
                .add(monocode_core::provider::Kind::Claude, "Work")
                .unwrap()
                .id
        })
    });
    let id = new_mono_with(
        &s,
        ChatDefaults {
            harness: Some("claude".into()),
            account: Some(account.clone()),
            ..Default::default()
        },
        visual,
    );
    let session = session_of(&s, &id, visual);
    let saved = s
        .store
        .lock()
        .unwrap()
        .agent_settings(session)
        .unwrap()
        .unwrap();
    assert_eq!(saved.account.id, account);
    let missing = new_mono_with(
        &s,
        ChatDefaults {
            harness: Some("claude".into()),
            account: Some("no-such-account".into()),
            ..Default::default()
        },
        visual,
    );
    let session = session_of(&s, &missing, visual);
    let saved = s
        .store
        .lock()
        .unwrap()
        .agent_settings(session)
        .unwrap()
        .unwrap();
    assert_ne!(saved.account.id, "no-such-account");
}
