//! A Mono's model and account. A Threads Mono keeps them in its chat settings (`chat_defaults`):
//! its settings page shows and changes them, new threads, the channel draft and idle threads
//! follow, and a choice made in a thread's composer becomes the Mono's.
use super::tests::Setup;
use super::thread_tests::{finish, make, nth, submit, views};
use super::workflows_ui::tests::click;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::{ChatDefaults, ChatType};

fn add_codex(s: &Setup, label: &'static str, cx: &mut TestAppContext) -> String {
    s.window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().update(cx, |center, _| {
                center.book.add(Kind::Codex, label).unwrap().id
            })
        })
        .unwrap()
}

fn account_of(view: &Entity<Conversation>, cx: &mut TestAppContext) -> String {
    view.read_with(cx, |v, _| v.settings.account.id.clone())
}

fn open_settings(s: &Setup, mono: &str, cx: &mut TestAppContext) -> VisualTestContext {
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        crate::shell::bind_keys(cx);
        crate::popover::bind(cx);
    });
    s.manager.update(cx, |m, cx| {
        m.active = Some(mono.to_owned());
        m.settings = Some(SettingsSection::General);
        cx.notify();
    });
    cx.run_until_parked();
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    visual.refresh().unwrap();
    visual
}

fn defaults_of(s: &Setup, mono: &str, cx: &mut TestAppContext) -> Option<ChatDefaults> {
    cx.update(|cx| {
        s.manager
            .read(cx)
            .roster
            .get(mono)
            .unwrap()
            .chat_defaults
            .clone()
    })
}

#[gpui::test]
fn a_threads_mono_settings_show_the_model_and_a_pick_sets_the_mono_and_its_new_threads(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&mono).unwrap().chat_defaults = Some(ChatDefaults {
            harness: Some("codex".into()),
            model: Some("model-a".into()),
            ..Default::default()
        });
    });
    let visual = &mut open_settings(&s, &mono, cx);
    let label = s
        .manager
        .read_with(visual, |m, cx| m.mono_model_label(cx).to_string());
    assert_eq!(label, "model-a", "never Loading");
    click(visual, "mono-settings-model");
    assert!(
        s.manager.read_with(visual, |m, _| m.picker.is_some()),
        "the model list opens"
    );
    s.manager.update(visual, |m, cx| {
        m.set_threads_defaults(&mono, |d| d.model = Some("model-b".into()), cx)
    });
    visual.run_until_parked();
    assert_eq!(
        defaults_of(&s, &mono, visual).unwrap().model.as_deref(),
        Some("model-b")
    );
    submit(&s, &mono, "hello", visual);
    let (_, view) = nth(&s, &mono, 0, visual);
    assert_eq!(
        view.read_with(visual, |v, _| v.mono_model()).as_deref(),
        Some("model-b")
    );
}

#[gpui::test]
fn an_account_picked_in_a_threads_mono_settings_reaches_new_and_idle_threads_and_retry(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let _first = add_codex(&s, "First", cx);
    let other = add_codex(&s, "Other", cx);
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&mono).unwrap().chat_defaults = Some(ChatDefaults {
            harness: Some("codex".into()),
            ..Default::default()
        });
    });
    // Two threads: the first ends its turn (idle), the second keeps running.
    submit(&s, &mono, "one", cx);
    submit(&s, &mono, "two", cx);
    let all = views(&s, &mono, cx);
    let (idle_session, idle) = all[0].clone();
    let (_, busy) = all[1].clone();
    finish(&s, &mono, idle_session, &idle, cx);
    let before = account_of(&idle, cx);
    assert_ne!(before, other);
    let visual = &mut open_settings(&s, &mono, cx);
    click(visual, "mono-settings-account");
    click(
        visual,
        Box::leak(format!("menu-action-account:{other}").into_boxed_str()),
    );
    visual.run_until_parked();
    assert_eq!(
        defaults_of(&s, &mono, visual).unwrap().account,
        Some(other.clone())
    );
    assert_eq!(
        account_of(&idle, visual),
        other,
        "an idle loaded thread follows"
    );
    assert_eq!(
        account_of(&busy, visual),
        before,
        "a running turn is not changed"
    );
    // A new thread starts on it.
    submit(&s, &mono, "three", visual);
    let fresh = views(&s, &mono, visual)
        .into_iter()
        .map(|(_, v)| v)
        .find(|v| v.entity_id() != idle.entity_id() && v.entity_id() != busy.entity_id())
        .unwrap();
    assert_eq!(account_of(&fresh, visual), other);
    // The running thread ends: its next message (a Retry takes the same path) goes out on it.
    let (busy_session, _) = views(&s, &mono, visual)
        .into_iter()
        .find(|(_, v)| v.entity_id() == busy.entity_id())
        .unwrap();
    finish(&s, &mono, busy_session, &busy, visual);
    let thread = super::thread_tests::thread_id(&s, busy_session, visual);
    s.manager.update(visual, |m, cx| {
        m.enqueue_in(
            &mono,
            thread,
            mono::new_id(),
            "again".into(),
            Vec::new(),
            false,
            cx,
        );
    });
    visual.run_until_parked();
    assert_eq!(
        account_of(&busy, visual),
        other,
        "the next turn runs on the new account"
    );
}

#[gpui::test]
fn an_account_picked_in_a_threads_composer_becomes_the_mono_account_but_a_model_does_not(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let other = add_codex(&s, "Other", cx);
    submit(&s, &mono, "one", cx);
    submit(&s, &mono, "two", cx);
    let all = views(&s, &mono, cx);
    let (first_session, first) = all[0].clone();
    let (_, second) = all[1].clone();
    finish(&s, &mono, first_session, &first, cx);
    first.update(cx, |v, cx| {
        let _ = v.mono_config(
            Kind::Codex,
            Some("thread-model".into()),
            Default::default(),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(
        defaults_of(&s, &mono, cx).and_then(|d| d.model),
        None,
        "a thread's own model stays its own"
    );
    let profile = s
        .window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().read(cx).profile(&other)
        })
        .unwrap();
    first.update(cx, |v, cx| v.set_blank_account(profile, cx));
    cx.run_until_parked();
    assert_eq!(
        defaults_of(&s, &mono, cx).and_then(|d| d.account),
        Some(other.clone())
    );
    submit(&s, &mono, "three", cx);
    let third = views(&s, &mono, cx)
        .into_iter()
        .map(|(_, v)| v)
        .find(|v| v.entity_id() != first.entity_id() && v.entity_id() != second.entity_id())
        .unwrap();
    assert_eq!(account_of(&third, cx), other);
    assert_ne!(
        third.read_with(cx, |v, _| v.mono_model()).as_deref(),
        Some("thread-model")
    );
}

#[gpui::test]
fn a_same_harness_model_pick_keeps_the_account_and_another_harness_drops_it(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let other = add_codex(&s, "Other", cx);
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&mono).unwrap().chat_defaults = Some(ChatDefaults {
            account: Some(other.clone()),
            ..Default::default()
        });
    });
    s.manager.update(cx, |m, cx| {
        let (kind, _) = m.threads_choice(&mono).unwrap();
        m.pick_threads_model(&mono, kind, Some("model-b".into()), cx)
    });
    let d = defaults_of(&s, &mono, cx).unwrap();
    assert_eq!(
        (d.account, d.model.as_deref()),
        (Some(other), Some("model-b"))
    );
    s.manager.update(cx, |m, cx| {
        m.pick_threads_model(&mono, Kind::Claude, None, cx)
    });
    let d = defaults_of(&s, &mono, cx).unwrap();
    assert_eq!((d.account, d.harness.as_deref()), (None, Some("claude")));
}

/// The first idle thread with history, and two more accounts.
fn idle_with_history(
    s: &Setup,
    mono: &str,
    cx: &mut TestAppContext,
) -> (i64, Entity<Conversation>) {
    submit(s, mono, "one", cx);
    let (session, view) = nth(s, mono, 0, cx);
    finish(s, mono, session, &view, cx);
    view.update(cx, |v, _| v.summary.has_messages = true);
    (session, view)
}

#[gpui::test]
fn a_thread_with_history_switches_on_a_settings_pick_and_a_newer_pick_wins_the_race(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let b = add_codex(&s, "B", cx);
    let c = add_codex(&s, "C", cx);
    let (_, idle) = idle_with_history(&s, &mono, cx);
    s.manager.update(cx, |m, cx| {
        m.set_threads_defaults(&mono, |d| d.account = Some(b.clone()), cx);
    });
    assert!(
        idle.read_with(cx, |v, _| v.mono_account_switching()),
        "the real async switch"
    );
    s.manager.update(cx, |m, cx| {
        m.set_threads_defaults(&mono, |d| d.account = Some(c.clone()), cx);
    });
    cx.run_until_parked();
    assert_eq!(defaults_of(&s, &mono, cx).unwrap().account, Some(c.clone()));
    assert_eq!(
        account_of(&idle, cx),
        c,
        "the thread ends on the newer pick"
    );
}

#[gpui::test]
fn retry_waits_for_the_account_switch_and_then_runs_on_the_new_account(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let other = add_codex(&s, "Other", cx);
    let (session, view) = idle_with_history(&s, &mono, cx);
    let thread = super::thread_tests::thread_id(&s, session, cx);
    let before = account_of(&view, cx);
    // The Mono's account changed while the thread was not looking (a thread loaded later).
    let message = s.manager.update(cx, |m, cx| {
        m.roster.get_mut(&mono).unwrap().chat_defaults = Some(ChatDefaults {
            account: Some(other.clone()),
            ..Default::default()
        });
        let id = m
            .enqueue_in(
                &mono,
                thread,
                mono::new_id(),
                "again".into(),
                Vec::new(),
                false,
                cx,
            )
            .unwrap();
        m.roster
            .get_mut(&mono)
            .unwrap()
            .outbox
            .iter_mut()
            .find(|q| q.id == id)
            .unwrap()
            .error = Some("The account hit its limit".into());
        id
    });
    cx.run_until_parked();
    assert_eq!(
        account_of(&view, cx),
        before,
        "a failed post waits for Retry"
    );
    s.manager
        .update(cx, |m, cx| m.queue_changed(&mono, &message, false, cx));
    cx.run_until_parked();
    assert_eq!(account_of(&view, cx), other, "Retry switched first");
    assert!(
        view.read_with(cx, |v, _| v.test_launched())
            .contains(&"again".to_owned()),
        "and then ran the turn once"
    );
}

#[gpui::test]
fn the_mono_effort_reaches_idle_threads_without_the_global_effort_and_survives_no_thread(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    s.manager
        .update(cx, |m, cx| m.pick_mono_option("effort:high", cx));
    assert_eq!(
        defaults_of(&s, &mono, cx).and_then(|d| d.effort).as_deref(),
        Some("high"),
        "kept with no thread loaded"
    );
    submit(&s, &mono, "one", cx);
    let (session, view) = nth(&s, &mono, 0, cx);
    finish(&s, &mono, session, &view, cx);
    let remembered = cx.update(|cx| {
        cx.try_global::<crate::prefs::Preferences>()
            .map(|p| p.provider_efforts.clone())
    });
    s.manager
        .update(cx, |m, cx| m.pick_mono_option("effort:medium", cx));
    assert_eq!(
        view.read_with(cx, |v, _| v.settings.effort.clone())
            .as_deref(),
        Some("medium")
    );
    let after = cx.update(|cx| {
        cx.try_global::<crate::prefs::Preferences>()
            .map(|p| p.provider_efforts.clone())
    });
    assert_eq!(
        remembered, after,
        "the app's remembered effort is untouched"
    );
}

#[gpui::test]
fn a_single_mono_account_pick_in_settings_still_switches_its_chat(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Single);
    let _first = add_codex(&s, "First", cx);
    let other = add_codex(&s, "Other", cx);
    let chat = cx.update(|cx| s.manager.read(cx).open_chat(&mono).unwrap());
    chat.update(cx, |v, _| v.set_busy_for_test(false));
    let visual = &mut open_settings(&s, &mono, cx);
    click(visual, "mono-settings-account");
    click(
        visual,
        Box::leak(format!("menu-action-account:{other}").into_boxed_str()),
    );
    visual.run_until_parked();
    assert_eq!(account_of(&chat, visual), other);
    assert!(
        defaults_of(&s, &mono, visual).is_none(),
        "a Single Mono has no Mono-level chat settings"
    );
}

fn ask(s: &Setup, mono: &str, session: i64, text: &str, cx: &mut TestAppContext) {
    let thread = super::thread_tests::thread_id(s, session, cx);
    s.manager.update(cx, |m, cx| {
        m.enqueue_in(
            mono,
            thread,
            mono::new_id(),
            text.into(),
            Vec::new(),
            false,
            cx,
        );
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_thread_that_missed_a_settings_change_takes_it_on_its_next_turn_and_keeps_later_picks(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    // A running thread cannot take the change now.
    submit(&s, &mono, "one", cx);
    let (session, view) = nth(&s, &mono, 0, cx);
    s.manager.update(cx, |m, cx| {
        m.pick_threads_model(&mono, Kind::Codex, Some("model-b".into()), cx)
    });
    assert_ne!(
        view.read_with(cx, |v, _| v.mono_model()).as_deref(),
        Some("model-b")
    );
    finish(&s, &mono, session, &view, cx);
    ask(&s, &mono, session, "next", cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.mono_model()).as_deref(),
        Some("model-b"),
        "the next turn runs on the Mono's model"
    );
    // The thread's own pick afterwards is kept.
    view.update(cx, |v, cx| {
        let _ = v.mono_config(Kind::Codex, Some("own".into()), Default::default(), cx);
    });
    let (_, view) = (session, view);
    finish(&s, &mono, session, &view, cx);
    ask(&s, &mono, session, "later", cx);
    assert_eq!(
        view.read_with(cx, |v, _| v.mono_model()).as_deref(),
        Some("own")
    );
}

#[gpui::test]
fn an_unset_effort_in_settings_clears_the_effort_of_idle_threads(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    submit(&s, &mono, "one", cx);
    let (session, view) = nth(&s, &mono, 0, cx);
    finish(&s, &mono, session, &view, cx);
    s.manager
        .update(cx, |m, cx| m.pick_mono_option("effort:high", cx));
    assert_eq!(
        view.read_with(cx, |v, _| v.settings.effort.clone())
            .as_deref(),
        Some("high")
    );
    s.manager
        .update(cx, |m, cx| m.pick_mono_option("effort:", cx));
    assert_eq!(view.read_with(cx, |v, _| v.settings.effort.clone()), None);
}

#[gpui::test]
fn a_switch_that_cannot_move_the_thread_does_not_stop_its_turn(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let kind = Kind::Cursor;
    assert!(!monocode_core::accounts::supports_accounts(kind));
    let (session, view) = idle_with_history(&s, &mono, cx);
    let stale = s
        .window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().read(cx).profile("stale")
        })
        .unwrap();
    view.update(cx, |v, _| {
        v.summary.provider = kind.id().into();
        v.settings.account = stale;
    });
    s.manager.update(cx, |m, _| {
        m.roster.get_mut(&mono).unwrap().chat_defaults = Some(ChatDefaults {
            account: Some(monocode_core::accounts::DEFAULT.into()),
            ..Default::default()
        });
    });
    ask(&s, &mono, session, "go", cx);
    assert!(
        view.read_with(cx, |v, _| v.test_launched())
            .contains(&"go".to_owned()),
        "the turn went out"
    );
}

#[gpui::test]
fn a_draft_restored_after_a_settings_change_and_its_thread_use_the_new_model(
    cx: &mut TestAppContext,
) {
    use crate::monos::channel_ui::Slot;
    let (s, mono) = make(cx, ChatType::Threads);
    s.manager.update(cx, |m, cx| {
        m.ensure_draft(&mono, Slot::Floating, cx);
    });
    cx.run_until_parked();
    // The draft is gone from memory (a restart) while the Mono's model changes.
    s.manager.update(cx, |m, cx| {
        m.forget_drafts_for_test();
        m.pick_threads_model(&mono, Kind::Codex, Some("model-b".into()), cx)
    });
    s.manager.update(cx, |m, cx| {
        m.ensure_draft(&mono, Slot::Floating, cx);
    });
    cx.run_until_parked();
    let draft = s
        .manager
        .read_with(cx, |m, cx| m.draft_model_for_test(&mono, cx));
    assert_eq!(draft.as_deref(), Some("model-b"), "the restored draft");
}
