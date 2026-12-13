//! A Threads Mono's own model, effort, access and account (spec 6, "Chat settings"). They are
//! edited in its settings page and in the channel's composer. A new thread starts with them as
//! they are at that moment; inside a thread a pick changes that thread only; and a change of the
//! Mono's values never reaches a thread that exists, idle or running.
use super::tests::Setup;
use super::thread_tests::{finish, make, nth, submit, thread_id, views};
use super::thread_ui_tests::{bounds_of, cx_motion, settled, started};
use super::workflows_ui::tests::click;
use super::*;
use crate::conversation::MonoDraftSubmitted;
use crate::monos::channel_ui::Slot;
use crate::monos::threads::ChatChoice;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::agent::AccessMode;
use monocode_core::mono::{ChatDefaults, ChatType};

/// What a conversation runs on: model, effort, access, account.
type Own = (Option<String>, Option<String>, AccessMode, String);

fn add_codex(s: &Setup, label: &'static str, cx: &mut TestAppContext) -> String {
    s.window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().update(cx, |center, cx| {
                let id = center.book.add(Kind::Codex, label).unwrap().id;
                cx.notify();
                id
            })
        })
        .unwrap()
}

fn own(view: &Entity<Conversation>, cx: &mut TestAppContext) -> Own {
    view.read_with(cx, |v, _| {
        (
            v.mono_model(),
            v.settings.effort.clone(),
            v.settings.access,
            v.settings.account.id.clone(),
        )
    })
}

fn account_of(view: &Entity<Conversation>, cx: &mut TestAppContext) -> String {
    view.read_with(cx, |v, _| v.settings.account.id.clone())
}

fn values(model: &str, effort: &str, access: AccessMode, account: &str) -> Own {
    (
        Some(model.into()),
        Some(effort.into()),
        access,
        account.into(),
    )
}

/// The Mono's own values, as its settings page and its channel composer write them.
fn set_mono(s: &Setup, mono: &str, (model, effort, access, account): Own, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, cx| {
        m.set_threads_defaults(
            mono,
            |d| {
                d.harness = Some("codex".into());
                d.model = model;
                d.effort = effort;
                d.access = Some(access);
                d.account = Some(account);
            },
            cx,
        )
    });
    cx.run_until_parked();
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

fn draft(s: &Setup, mono: &str, slot: Slot, cx: &mut TestAppContext) -> Entity<Conversation> {
    s.manager.update(cx, |m, cx| {
        m.ensure_draft(mono, slot, cx);
    });
    cx.run_until_parked();
    s.manager
        .read_with(cx, |m, _| m.draft_for_test(mono, slot))
        .expect("the draft is loaded")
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

/// The first idle thread with history.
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

fn seed_efforts(s: &Setup, account: &str, cx: &mut TestAppContext) {
    cx.update(|cx| {
        let profile = crate::accounts::get(cx).unwrap().read(cx).profile(account);
        let model = |id: &str| monocode_core::catalog::Model {
            id: id.into(),
            name: id.into(),
            alias_target: None,
            efforts: vec!["low".into(), "high".into()],
            default_effort: None,
            fast: true,
            thinking: false,
            default: true,
            tiers: Vec::new(),
            controls: Vec::new(),
        };
        monocode_core::catalog::seed_cached(
            Kind::Codex,
            &profile,
            vec![model("model-a"), model("model-b")],
        );
    });
    let _ = s;
}

// ---- 1: a new thread inherits the Mono's values ----

#[gpui::test]
fn a_new_thread_inherits_the_monos_model_effort_access_and_account(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let wanted = values("model-b", "high", AccessMode::FullAccess, &b);
    set_mono(&s, &mono, wanted.clone(), cx);
    // A message from the main composer (also what a report or a run thread starts from).
    submit(&s, &mono, "one", cx);
    let (_, first) = nth(&s, &mono, 0, cx);
    assert_eq!(own(&first, cx), wanted);
    // The channel composer shows the same values, and its thread starts with them.
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    assert_eq!(own(&channel, cx), wanted, "the composer shows the Mono's");
    let submitted = channel.read_with(cx, |v, _| MonoDraftSubmitted {
        text: "two".into(),
        attachments: Vec::new(),
        harness: v.summary.provider.clone(),
        model: v.mono_model(),
        effort: v.settings.effort.clone(),
        access: v.settings.access,
        account: v.settings.account.id.clone(),
    });
    s.manager
        .update(cx, |m, cx| m.submit_draft(&mono, submitted, cx));
    cx.run_until_parked();
    let second = views(&s, &mono, cx)
        .into_iter()
        .map(|(_, v)| v)
        .find(|v| v.entity_id() != first.entity_id())
        .unwrap();
    assert_eq!(own(&second, cx), wanted);
}

#[gpui::test]
fn the_choices_stored_with_a_thread_survive_a_reload(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let wanted = values("model-b", "high", AccessMode::ReadOnly, &b);
    set_mono(&s, &mono, wanted.clone(), cx);
    let thread = started(&s, &mono, "one", cx);
    let (session, view) = nth(&s, &mono, 0, cx);
    finish(&s, &mono, session, &view, cx);
    // The Mono changes, the thread view is dropped and loaded again from the store.
    set_mono(
        &s,
        &mono,
        values("model-a", "low", AccessMode::Auto, "default"),
        cx,
    );
    s.manager
        .update(cx, |m, _| m.drop_thread_view_for_test(session));
    s.manager
        .update(cx, |m, cx| m.ensure_thread(&mono, &thread, cx));
    cx.run_until_parked();
    let (_, again) = nth(&s, &mono, 0, cx);
    assert_eq!(own(&again, cx), wanted, "the thread kept its own values");
}

// ---- 2: changing the Mono leaves existing threads alone ----

#[gpui::test]
fn changing_the_mono_leaves_existing_threads_idle_and_running_unchanged(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let c = add_codex(&s, "C", cx);
    let first_values = values("model-b", "high", AccessMode::FullAccess, &b);
    set_mono(&s, &mono, first_values.clone(), cx);
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    submit(&s, &mono, "idle", cx);
    submit(&s, &mono, "running", cx);
    let all = views(&s, &mono, cx);
    let (idle_session, idle) = all[0].clone();
    let (_, running) = all[1].clone();
    finish(&s, &mono, idle_session, &idle, cx);
    let next = values("model-a", "low", AccessMode::ReadOnly, &c);
    set_mono(&s, &mono, next.clone(), cx);
    assert_eq!(own(&idle, cx), first_values, "an idle thread keeps its own");
    assert_eq!(own(&running, cx), first_values, "a running one too");
    // What shows the Mono's values (the channel composer) follows.
    assert_eq!(own(&channel, cx), next);
    // The idle thread's next turn runs on what it had.
    let thread = thread_id(&s, idle_session, cx);
    s.manager.update(cx, |m, cx| {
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
    cx.run_until_parked();
    assert_eq!(own(&idle, cx), first_values);
    assert!(
        idle.read_with(cx, |v, _| v.test_launched())
            .contains(&"again".to_owned())
    );
    // A thread made now starts with the new values.
    submit(&s, &mono, "fresh", cx);
    let fresh = views(&s, &mono, cx)
        .into_iter()
        .map(|(_, v)| v)
        .find(|v| {
            ![&idle, &running]
                .iter()
                .any(|o| o.entity_id() == v.entity_id())
        })
        .unwrap();
    assert_eq!(own(&fresh, cx), next);
}

#[gpui::test]
fn toggles_and_effort_of_the_settings_page_never_reach_a_thread_or_the_apps_remembered_effort(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let (session, view) = idle_with_history(&s, &mono, cx);
    let _ = session;
    let before = own(&view, cx);
    let fast = view.read_with(cx, |v, _| v.settings.fast);
    let remembered = cx.update(|cx| {
        cx.try_global::<crate::prefs::Preferences>()
            .map(|p| p.provider_efforts.clone())
    });
    let _visual = open_settings(&s, &mono, cx);
    s.manager.update(cx, |m, cx| {
        for id in ["fast", "thinking", "model-toggle:verbose", "effort:high"] {
            m.pick_mono_option(id, cx);
        }
    });
    cx.run_until_parked();
    assert_eq!(own(&view, cx), before, "no thread follows");
    assert_eq!(view.read_with(cx, |v, _| v.settings.fast), fast);
    assert_eq!(
        defaults_of(&s, &mono, cx).and_then(|d| d.effort).as_deref(),
        Some("high"),
        "the effort is the Mono's"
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

// ---- 3: changing a thread leaves the Mono and the others alone ----

#[gpui::test]
fn changing_a_thread_leaves_the_mono_and_other_threads_unchanged(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let c = add_codex(&s, "C", cx);
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::Auto, &b),
        cx,
    );
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    submit(&s, &mono, "one", cx);
    submit(&s, &mono, "two", cx);
    let all = views(&s, &mono, cx);
    let (first_session, first) = all[0].clone();
    let (second_session, second) = all[1].clone();
    finish(&s, &mono, first_session, &first, cx);
    finish(&s, &mono, second_session, &second, cx);
    let mono_before = defaults_of(&s, &mono, cx);
    let (channel_before, second_before) = (own(&channel, cx), own(&second, cx));
    let profile = s
        .window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().read(cx).profile(&c)
        })
        .unwrap();
    first.update(cx, |v, cx| {
        let _ = v.mono_config(Kind::Codex, Some("own".into()), Default::default(), cx);
        v.mono_apply_effort("low", cx);
        v.mono_access(AccessMode::ReadOnly, cx);
        assert!(v.mono_pick_account(profile, cx));
    });
    cx.run_until_parked();
    assert_eq!(
        own(&first, cx),
        values("own", "low", AccessMode::ReadOnly, &c),
        "the thread took its picks"
    );
    assert_eq!(
        defaults_of(&s, &mono, cx),
        mono_before,
        "the Mono is as it was"
    );
    assert_eq!(own(&second, cx), second_before, "so is another thread");
    assert_eq!(
        own(&channel, cx),
        channel_before,
        "and the channel composer"
    );
}

#[gpui::test]
fn what_the_channel_composer_picks_is_the_monos_choice_but_a_reply_composer_keeps_its_own(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    let floating = draft(&s, &mono, Slot::Floating, cx);
    let reply = draft(&s, &mono, Slot::MainThread, cx);
    channel.update(cx, |v, cx| {
        let _ = v.mono_config(Kind::Codex, Some("picked".into()), Default::default(), cx);
        v.choose_menu_for_test("effort:high", cx);
        v.choose_menu_for_test("access:read-only", cx);
        v.choose_menu_for_test(&format!("thread-account:{b}"), cx);
    });
    cx.run_until_parked();
    let d = defaults_of(&s, &mono, cx).expect("the Mono keeps what its composer picked");
    assert_eq!(d.model.as_deref(), Some("picked"));
    assert_eq!(d.effort.as_deref(), Some("high"));
    assert_eq!(d.access, Some(AccessMode::ReadOnly));
    assert_eq!(d.account.as_deref(), Some(b.as_str()));
    assert_eq!(
        own(&floating, cx),
        values("picked", "high", AccessMode::ReadOnly, &b),
        "the other channel composer follows"
    );
    // A reply composer belongs to its thread: its pick is not the Mono's.
    let before = defaults_of(&s, &mono, cx);
    reply.update(cx, |v, cx| {
        let _ = v.mono_config(
            Kind::Codex,
            Some("thread-only".into()),
            Default::default(),
            cx,
        );
        v.choose_menu_for_test("access:full-access", cx);
    });
    cx.run_until_parked();
    assert_eq!(defaults_of(&s, &mono, cx), before);
    // Its thread starts with what it shows.
    let submitted = reply.read_with(cx, |v, _| MonoDraftSubmitted {
        text: "r".into(),
        attachments: Vec::new(),
        harness: v.summary.provider.clone(),
        model: v.mono_model(),
        effort: v.settings.effort.clone(),
        access: v.settings.access,
        account: v.settings.account.id.clone(),
    });
    assert_eq!(submitted.model.as_deref(), Some("thread-only"));
    assert_eq!(submitted.access, AccessMode::FullAccess);
}

// ---- 4: the picker's account row ----

#[gpui::test]
fn the_pickers_account_row_switches_only_that_thread_and_never_mid_turn(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let c = add_codex(&s, "C", cx);
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::Auto, &b),
        cx,
    );
    let (_, idle) = idle_with_history(&s, &mono, cx);
    submit(&s, &mono, "running", cx);
    let running = views(&s, &mono, cx)
        .into_iter()
        .map(|(_, v)| v)
        .find(|v| v.entity_id() != idle.entity_id())
        .unwrap();
    let row = idle.read_with(cx, |v, cx| v.account_row_for_test(cx));
    assert!(
        row.first()
            .is_some_and(|r| r.starts_with("thread-account=")),
        "the account is the first row: {row:?}"
    );
    for id in [&b, &c] {
        assert!(row.contains(&format!("thread-account:{id}")), "{row:?}");
    }
    let mono_before = defaults_of(&s, &mono, cx);
    let running_before = own(&running, cx);
    // The row switches this thread only, for its next turn.
    idle.update(cx, |v, cx| {
        v.choose_menu_for_test(&format!("thread-account:{c}"), cx)
    });
    cx.run_until_parked();
    assert_eq!(account_of(&idle, cx), c);
    assert_eq!(defaults_of(&s, &mono, cx), mono_before);
    assert_eq!(own(&running, cx), running_before);
    // Never in the middle of a turn.
    running.update(cx, |v, cx| {
        v.choose_menu_for_test(&format!("thread-account:{c}"), cx)
    });
    cx.run_until_parked();
    assert_eq!(
        own(&running, cx),
        running_before,
        "a running turn keeps its account"
    );
}

#[gpui::test]
fn a_single_chat_has_no_account_row_in_its_model_picker(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Single);
    let _ = add_codex(&s, "B", cx);
    let _ = add_codex(&s, "C", cx);
    let chat = cx.update(|cx| s.manager.read(cx).open_chat(&mono).unwrap());
    assert!(
        chat.read_with(cx, |v, cx| v.account_row_for_test(cx))
            .is_empty()
    );
}

// ---- 5: Switch account on a failed account error, then Retry ----

#[gpui::test]
fn switch_account_on_a_failed_message_then_retry_runs_on_the_new_account(cx: &mut TestAppContext) {
    use crate::transcript::MonoResponseAction;
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let thread = started(&s, &mono, "ask", cx);
    let (session, view) = nth(&s, &mono, 0, cx);
    finish(&s, &mono, session, &view, cx);
    view.update(cx, |v, _| {
        v.summary.has_messages = true;
        v.summary.provider_id = Some("provider-session".into());
    });
    // A message that failed on an account error holds the thread.
    let message = s.manager.update(cx, |m, cx| {
        let id = m
            .enqueue_in(
                &mono,
                Some(thread.clone()),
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
            .error = Some("oauth_org_not_allowed".into());
        id
    });
    cx.run_until_parked();
    let before = account_of(&view, cx);
    assert_ne!(before, b);
    assert!(
        !view
            .read_with(cx, |v, _| v.test_launched())
            .contains(&"again".to_owned()),
        "the failed message waits"
    );
    // Switch account opens the thread's account list.
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    let transcript = view.read_with(visual, |v, _| v.transcript.clone());
    transcript.update(visual, |_, cx| cx.emit(MonoResponseAction::SwitchAccount));
    visual.run_until_parked();
    assert!(view.read_with(visual, |v, _| v.thread_accounts_open()));
    // Picking moves the thread to the account. Its provider session stays: it is not found under
    // the new account, and the turn continues from a summary of the saved transcript.
    view.update(visual, |v, cx| {
        v.choose_menu_for_test(&format!("thread-account:{b}"), cx)
    });
    visual.run_until_parked();
    assert_eq!(account_of(&view, visual), b);
    view.read_with(visual, |v, _| {
        assert_eq!(v.summary.provider_id.as_deref(), Some("provider-session"));
        assert!(
            v.settings.handoff.is_none(),
            "no handoff: the runtime summarizes"
        );
    });
    // Picking is not a retry: the failed message keeps waiting until Retry is clicked.
    assert!(
        !view
            .read_with(visual, |v, _| v.test_launched())
            .contains(&"again".to_owned()),
        "an account pick does not retry the failed message"
    );
    assert!(
        s.manager.read_with(visual, |m, _| m
            .roster
            .get(&mono)
            .unwrap()
            .outbox
            .iter()
            .any(|q| q.id == message && q.error.is_some())),
        "the message still shows its failure"
    );
    // Retry takes the same path as the app's own retry and runs on the new account.
    s.manager
        .update(visual, |m, cx| m.queue_changed(&mono, &message, false, cx));
    visual.run_until_parked();
    assert!(
        view.read_with(visual, |v, _| v.test_launched())
            .contains(&"again".to_owned()),
        "Retry ran the message"
    );
    assert_eq!(account_of(&view, visual), b, "on the thread's new account");
}

#[gpui::test]
fn another_threads_failure_is_not_retried_by_this_threads_account_switch(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let (first_session, first) = idle_with_history(&s, &mono, cx);
    let _ = first_session;
    submit(&s, &mono, "two", cx);
    let (second_session, second) = views(&s, &mono, cx)
        .into_iter()
        .find(|(_, v)| v.entity_id() != first.entity_id())
        .unwrap();
    finish(&s, &mono, second_session, &second, cx);
    second.update(cx, |v, _| v.summary.has_messages = true);
    let second_thread = thread_id(&s, second_session, cx);
    let failed = s.manager.update(cx, |m, cx| {
        let id = m
            .enqueue_in(
                &mono,
                second_thread,
                mono::new_id(),
                "keep failed".into(),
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
            .error = Some("oauth_org_not_allowed".into());
        id
    });
    first.update(cx, |v, cx| {
        let profile = crate::accounts::get(cx).unwrap().read(cx).profile(&b);
        v.mono_pick_account(profile, cx);
    });
    cx.run_until_parked();
    let error = s.manager.read_with(cx, |m, _| {
        m.roster
            .get(&mono)
            .unwrap()
            .outbox
            .iter()
            .find(|q| q.id == failed)
            .and_then(|q| q.error.clone())
    });
    assert_eq!(
        error.as_deref(),
        Some("oauth_org_not_allowed"),
        "the other thread's failed message still waits for its own Retry"
    );
}

// ---- 6: the settings page shows the Mono's own values with no thread loaded ----

#[gpui::test]
fn the_settings_rows_show_the_monos_values_with_no_thread_loaded(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let b = add_codex(&s, "B", cx);
    seed_efforts(&s, &b, cx);
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::ReadOnly, &b),
        cx,
    );
    assert!(views(&s, &mono, cx).is_empty(), "no thread is loaded");
    let visual = &mut open_settings(&s, &mono, cx);
    let (model, options, account, access) = s.manager.read_with(visual, |m, cx| {
        (
            m.mono_model_label(cx).to_string(),
            m.settings_options_for_test(cx),
            m.settings_account_for_test(cx),
            m.threads_access(&mono),
        )
    });
    assert_eq!(model, "model-b", "never Loading");
    assert_eq!(options, [("Effort".to_owned(), "high".to_owned())]);
    assert_eq!(account, "B");
    assert_eq!(access, AccessMode::ReadOnly);
    for id in [
        "mono-settings-model",
        "mono-settings-account",
        "mono-settings-access",
        "mono-option-reasoning",
    ] {
        assert!(visual.debug_bounds(id).is_some(), "{id} is drawn");
    }
}

#[gpui::test]
fn a_permissions_pick_in_settings_is_the_monos_access_for_new_threads(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let visual = &mut open_settings(&s, &mono, cx);
    click(visual, "mono-settings-access");
    click(visual, "menu-action-access:full-access");
    visual.run_until_parked();
    assert_eq!(
        defaults_of(&s, &mono, visual).and_then(|d| d.access),
        Some(AccessMode::FullAccess)
    );
    submit(&s, &mono, "one", visual);
    let (_, view) = nth(&s, &mono, 0, visual);
    assert_eq!(own(&view, visual).2, AccessMode::FullAccess);
}

#[gpui::test]
fn a_threads_mono_settings_pick_a_model_and_an_account_for_new_threads_only(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    let b = add_codex(&s, "B", cx);
    let other = add_codex(&s, "Other", cx);
    let (_, idle) = idle_with_history(&s, &mono, cx);
    let before = own(&idle, cx);
    let visual = &mut open_settings(&s, &mono, cx);
    click(visual, "mono-settings-account");
    click(
        visual,
        Box::leak(format!("menu-action-account:{other}").into_boxed_str()),
    );
    s.manager.update(visual, |m, cx| {
        m.pick_threads_model(&mono, Kind::Codex, Some("model-c".into()), cx)
    });
    visual.run_until_parked();
    let d = defaults_of(&s, &mono, visual).unwrap();
    assert_eq!(d.account.as_deref(), Some(other.as_str()));
    assert_eq!(d.model.as_deref(), Some("model-c"));
    assert_eq!(own(&idle, visual), before, "the idle thread is not moved");
    submit(&s, &mono, "next", visual);
    let fresh = views(&s, &mono, visual)
        .into_iter()
        .map(|(_, v)| v)
        .find(|v| v.entity_id() != idle.entity_id())
        .unwrap();
    assert_eq!(account_of(&fresh, visual), other);
    assert_eq!(
        fresh.read_with(visual, |v, _| v.mono_model()).as_deref(),
        Some("model-c")
    );
    let _ = b;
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

#[gpui::test]
fn a_draft_restored_after_a_settings_change_shows_the_monos_values(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    draft(&s, &mono, Slot::Floating, cx);
    // The draft is gone from memory (a restart) while the Mono's values change.
    s.manager.update(cx, |m, _| m.forget_drafts_for_test());
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::ReadOnly, &b),
        cx,
    );
    let restored = draft(&s, &mono, Slot::Floating, cx);
    cx.run_until_parked();
    assert_eq!(
        own(&restored, cx),
        values("model-b", "high", AccessMode::ReadOnly, &b)
    );
}

// ---- 7: a Single Mono is as it was ----

#[gpui::test]
fn a_single_monos_settings_still_act_on_its_chat_and_it_keeps_no_chat_defaults(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Single);
    let _first = add_codex(&s, "First", cx);
    let other = add_codex(&s, "Other", cx);
    let chat = cx.update(|cx| s.manager.read(cx).open_chat(&mono).unwrap());
    chat.update(cx, |v, _| {
        v.set_busy_for_test(false);
        v.seed_mono_model_for_test("model-a", &["low", "high"]);
    });
    let visual = &mut open_settings(&s, &mono, cx);
    // Model: the chat's own label.
    let label = s
        .manager
        .read_with(visual, |m, cx| m.mono_model_label(cx).to_string());
    assert_eq!(
        label,
        chat.read_with(visual, |v, _| v.mono_model_label().to_string())
    );
    // Account.
    click(visual, "mono-settings-account");
    click(
        visual,
        Box::leak(format!("menu-action-account:{other}").into_boxed_str()),
    );
    visual.run_until_parked();
    assert_eq!(account_of(&chat, visual), other);
    // Permissions.
    click(visual, "mono-settings-access");
    click(visual, "menu-action-access:read-only");
    visual.run_until_parked();
    assert_eq!(
        chat.read_with(visual, |v, _| v.settings.access),
        AccessMode::ReadOnly
    );
    // Effort and the other options are the chat's.
    s.manager
        .update(visual, |m, cx| m.pick_mono_option("effort:high", cx));
    assert_eq!(
        chat.read_with(visual, |v, _| v.settings.effort.clone())
            .as_deref(),
        Some("high")
    );
    assert!(
        defaults_of(&s, &mono, visual).is_none(),
        "a Single Mono has no Mono-level chat settings"
    );
}

// ---- 8: the header shows the account ----

#[gpui::test]
fn the_thread_header_shows_the_account_and_follows_a_switch(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let _ = add_codex(&s, "Dat", cx);
    let other = add_codex(&s, "Work", cx);
    let thread = started(&s, &mono, "ask", cx);
    let (session, view) = nth(&s, &mono, 0, cx);
    finish(&s, &mono, session, &view, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    cx_motion(visual);
    s.manager
        .update(visual, |m, cx| m.show_thread(&thread, None, cx));
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("thread-account").is_some(),
        "the header names the account"
    );
    let label =
        |visual: &mut VisualTestContext| view.read_with(visual, |v, cx| v.mono_account_label(cx));
    let before = label(visual);
    view.update(visual, |v, cx| {
        v.choose_menu_for_test(&format!("thread-account:{other}"), cx)
    });
    visual.run_until_parked();
    assert_eq!(label(visual).as_deref(), Some("Work"));
    assert_ne!(before.as_deref(), Some("Work"));
    let _ = bounds_of(visual, "thread-account");
}

// ---- drafts are released with their Mono ----

#[gpui::test]
fn the_listeners_of_a_draft_are_dropped_with_the_draft(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    draft(&s, &mono, Slot::MainChannel, cx);
    draft(&s, &mono, Slot::MainThread, cx);
    assert_eq!(
        s.manager.read_with(cx, |m, _| m.draft_counts_for_test()),
        (2, 2)
    );
    s.manager.update(cx, |m, cx| m.remove_mono(&mono, cx));
    cx.run_until_parked();
    assert_eq!(
        s.manager.read_with(cx, |m, _| m.draft_counts_for_test()),
        (0, 0)
    );
}

// ---- review fixes ----

/// A report thread gets its session at the first reply (a run's thread is made the same way):
/// the session starts with the Mono's values, not the app's.
#[gpui::test]
fn a_report_thread_started_by_a_reply_inherits_the_monos_values(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let wanted = values("model-b", "high", AccessMode::ReadOnly, &b);
    set_mono(&s, &mono, wanted.clone(), cx);
    let thread = s.manager.update(cx, |m, cx| {
        m.create_report_thread_for_test(
            &mono,
            monocode_core::mono::threads::ThreadSource::Habit,
            "Habit \u{b7} Review",
            monocode_core::mono::threads::RootBody {
                text: "Report".into(),
                ..Default::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
    s.manager.update(cx, |m, cx| {
        m.enqueue_in(
            &mono,
            Some(thread.clone()),
            mono::new_id(),
            "More?".into(),
            Vec::new(),
            false,
            cx,
        );
    });
    cx.run_until_parked();
    let (_, view) = nth(&s, &mono, 0, cx);
    assert_eq!(own(&view, cx), wanted);
}

#[gpui::test]
fn a_same_harness_model_pick_in_the_channel_composer_keeps_the_monos_effort_everywhere(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    seed_efforts(&s, &b, cx);
    set_mono(
        &s,
        &mono,
        values("model-a", "high", AccessMode::Auto, &b),
        cx,
    );
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    channel.update(cx, |v, cx| {
        let _ = v.mono_config(Kind::Codex, Some("model-b".into()), Default::default(), cx);
    });
    cx.run_until_parked();
    let d = defaults_of(&s, &mono, cx).unwrap();
    assert_eq!(d.model.as_deref(), Some("model-b"));
    let shown = own(&channel, cx);
    assert_eq!(
        shown.1, d.effort,
        "the composer shows the effort the Mono stores"
    );
    let submitted = channel.read_with(cx, |v, _| MonoDraftSubmitted {
        text: "go".into(),
        attachments: Vec::new(),
        harness: v.summary.provider.clone(),
        model: v.mono_model(),
        effort: v.settings.effort.clone(),
        access: v.settings.access,
        account: v.settings.account.id.clone(),
    });
    s.manager
        .update(cx, |m, cx| m.submit_draft(&mono, submitted, cx));
    cx.run_until_parked();
    let (_, thread) = nth(&s, &mono, 0, cx);
    assert_eq!(own(&thread, cx).1, d.effort, "the new thread runs it too");
}

#[gpui::test]
fn the_effort_row_shows_the_stored_effort_while_the_catalog_is_not_cached(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    let b = add_codex(&s, "Cold", cx);
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::Auto, &b),
        cx,
    );
    let visual = &mut open_settings(&s, &mono, cx);
    let options = s
        .manager
        .read_with(visual, |m, cx| m.settings_options_for_test(cx));
    assert_eq!(options, [("Effort".to_owned(), "high".to_owned())]);
}

#[gpui::test]
fn the_settings_account_and_a_new_threads_account_agree_when_none_is_named(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "Home pick", cx);
    // The account chosen for the directory a thread starts in (home), not the Mono's project.
    s.window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().update(cx, |center, _| {
                center
                    .book
                    .select(Kind::Codex, &crate::monos::chief::home_dir(), &b)
                    .unwrap()
            })
        })
        .unwrap();
    assert!(defaults_of(&s, &mono, cx).and_then(|d| d.account).is_none());
    let visual = &mut open_settings(&s, &mono, cx);
    let shown = s
        .manager
        .read_with(visual, |m, cx| m.settings_account_for_test(cx));
    submit(&s, &mono, "one", visual);
    let (_, view) = nth(&s, &mono, 0, visual);
    assert_eq!(account_of(&view, visual), b);
    let label = view.read_with(visual, |v, cx| v.mono_account_label(cx));
    assert_eq!(
        Some(shown),
        label,
        "settings name the account the thread runs on"
    );
}

#[gpui::test]
fn switch_account_needs_a_second_account_and_a_threads_mono(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let (_, idle) = idle_with_history(&s, &mono, cx);
    let flag = |view: &Entity<Conversation>, cx: &mut TestAppContext| {
        view.read_with(cx, |v, cx| v.transcript.read(cx).switch_account_for_test())
    };
    let accounts = idle.read_with(cx, |v, cx| v.mono_account_rows(cx).len());
    assert_eq!(
        flag(&idle, cx),
        accounts >= 2,
        "one account: nothing to switch to"
    );
    let _ = add_codex(&s, "B", cx);
    cx.run_until_parked();
    assert!(flag(&idle, cx), "two accounts");
    // A Single chat never offers it.
    let (s, single) = make(cx, ChatType::Single);
    let _ = add_codex(&s, "B", cx);
    let _ = add_codex(&s, "C", cx);
    let chat = cx.update(|cx| s.manager.read(cx).open_chat(&single).unwrap());
    assert!(!flag(&chat, cx));
}

#[gpui::test]
fn a_run_of_a_threads_mono_starts_from_the_monos_values_not_a_threads_picks(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let c = add_codex(&s, "C", cx);
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::Auto, &b),
        cx,
    );
    submit(&s, &mono, "one", cx);
    let (_, thread) = nth(&s, &mono, 0, cx);
    // The thread picks its own account and model; they belong to it alone.
    let profile = cx.update(|cx| crate::accounts::get(cx).unwrap().read(cx).profile(&c));
    thread.update(cx, |v, _| {
        v.settings.model = Some("model-c".into());
        v.settings.account = profile;
    });
    s.manager.update(cx, |m, cx| {
        m.start_heartbeat(&mono, "Check for follow-ups".into(), cx)
    });
    cx.run_until_parked();
    let run = cx.update(|cx| {
        let m = s.manager.read(cx);
        m.roster.get(&mono).unwrap().habit_sessions.last().copied()
    });
    let run = run.expect("the heartbeat started its run");
    cx.run_until_parked();
    // The run's view launched with the Mono's values.
    let (model, account) = cx.update(|cx| {
        let view = s.manager.read(cx).running[&run].view.clone();
        let v = view.read(cx);
        (v.settings.model.clone(), v.settings.account.id.clone())
    });
    assert_eq!(account, b, "the Mono's account, not the thread's");
    assert_eq!(model.as_deref(), Some("model-b"), "the Mono's model");
}

// ---- review fixes: usage limit and unset effort ----

fn fail_message(
    s: &Setup,
    mono: &str,
    thread: Option<String>,
    text: &str,
    cx: &mut TestAppContext,
) -> String {
    s.manager.update(cx, |m, cx| {
        let id = m
            .enqueue_in(
                mono,
                thread,
                mono::new_id(),
                text.into(),
                Vec::new(),
                false,
                cx,
            )
            .unwrap();
        m.roster
            .get_mut(mono)
            .unwrap()
            .outbox
            .iter_mut()
            .find(|q| q.id == id)
            .unwrap()
            .error = Some("usage_limit".into());
        id
    })
}

#[gpui::test]
fn a_usage_limit_account_pick_in_a_thread_waits_for_retry_and_spares_other_threads(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let (first_session, first) = idle_with_history(&s, &mono, cx);
    submit(&s, &mono, "two", cx);
    let (second_session, second) = views(&s, &mono, cx)
        .into_iter()
        .find(|(_, v)| v.entity_id() != first.entity_id())
        .unwrap();
    finish(&s, &mono, second_session, &second, cx);
    second.update(cx, |v, _| v.summary.has_messages = true);
    let first_thread = thread_id(&s, first_session, cx);
    let second_thread = thread_id(&s, second_session, cx);
    let mine = fail_message(&s, &mono, first_thread, "mine", cx);
    let other = fail_message(&s, &mono, second_thread, "other", cx);
    first.update(cx, |v, _| {
        v.settings.usage_limit = Some(monocode_core::usage::Limit::default());
    });
    let launched = |cx: &mut TestAppContext| {
        (
            first.read_with(cx, |v, _| v.test_launched()),
            second.read_with(cx, |v, _| v.test_launched()),
        )
    };
    let before = launched(cx);
    let profile = cx.update(|cx| crate::accounts::get(cx).unwrap().read(cx).profile(&b));
    first.update(cx, |v, cx| assert!(v.mono_pick_account(profile, cx)));
    cx.run_until_parked();
    assert_eq!(account_of(&first, cx), b);
    assert_eq!(launched(cx), before, "nothing was launched by the pick");
    let errors = |cx: &mut TestAppContext| {
        s.manager.read_with(cx, |m, _| {
            let outbox = &m.roster.get(&mono).unwrap().outbox;
            let has = |id: &str| outbox.iter().any(|q| q.id == id && q.error.is_some());
            (has(&mine), has(&other))
        })
    };
    assert_eq!(errors(cx), (true, true), "both failures still wait");
    s.manager
        .update(cx, |m, cx| m.queue_changed(&mono, &mine, false, cx));
    cx.run_until_parked();
    assert!(
        first
            .read_with(cx, |v, _| v.test_launched())
            .contains(&"mine".to_owned()),
        "Retry ran it"
    );
    assert_eq!(account_of(&first, cx), b, "on the new account");
    assert_eq!(
        second.read_with(cx, |v, _| v.test_launched()),
        before.1,
        "the other thread's failure was not re-sent"
    );
}

#[gpui::test]
fn an_unset_effort_is_low_in_settings_the_draft_a_new_thread_and_a_run(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    seed_efforts(&s, &b, cx);
    set_mono(
        &s,
        &mono,
        values("model-a", "high", AccessMode::Auto, &b),
        cx,
    );
    s.manager.update(cx, |m, cx| {
        m.set_threads_defaults(&mono, |d| d.effort = None, cx)
    });
    cx.run_until_parked();
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    assert_eq!(own(&channel, cx).1.as_deref(), Some("low"), "the draft");
    let visual = &mut open_settings(&s, &mono, cx);
    let options = s
        .manager
        .read_with(visual, |m, cx| m.settings_options_for_test(cx));
    assert_eq!(options, [("Effort".to_owned(), "low".to_owned())]);
    let submitted = MonoDraftSubmitted {
        text: "go".into(),
        attachments: Vec::new(),
        harness: "codex".into(),
        model: Some("model-b".into()),
        effort: Some("high".into()),
        access: AccessMode::Auto,
        account: b.clone(),
    };
    s.manager
        .update(visual, |m, cx| m.submit_draft(&mono, submitted, cx));
    visual.run_until_parked();
    let (_, thread) = nth(&s, &mono, 0, visual);
    assert_eq!(own(&thread, visual).1.as_deref(), Some("low"), "the thread");
    s.manager
        .update(visual, |m, cx| m.start_heartbeat(&mono, "Check".into(), cx));
    visual.run_until_parked();
    let run = cx.update(|cx| {
        s.manager
            .read(cx)
            .roster
            .get(&mono)
            .unwrap()
            .habit_sessions
            .last()
            .copied()
    });
    let run = run.expect("the run started");
    let effort = cx.update(|cx| {
        let view = s.manager.read(cx).running[&run].view.clone();
        view.read(cx).settings.effort.clone()
    });
    assert_eq!(effort.as_deref(), Some("low"), "the run");
    // A same-harness model pick on the draft keeps the same effort.
    channel.update(cx, |v, cx| {
        let _ = v.mono_config(Kind::Codex, Some("model-a".into()), Default::default(), cx);
    });
    cx.run_until_parked();
    assert_eq!(own(&channel, cx).1.as_deref(), Some("low"), "after a pick");
}

// ---- review fixes: reply composers, usage banner, stale draft ----

fn report(s: &Setup, mono: &str, title: &str, cx: &mut TestAppContext) -> String {
    let thread = s.manager.update(cx, |m, cx| {
        m.create_report_thread_for_test(
            mono,
            monocode_core::mono::threads::ThreadSource::Habit,
            title,
            monocode_core::mono::threads::RootBody {
                text: "Report".into(),
                ..Default::default()
            },
            cx,
        )
    });
    cx.run_until_parked();
    thread
}

fn view_of(s: &Setup, mono: &str, thread: &str, cx: &mut TestAppContext) -> Entity<Conversation> {
    let all = views(s, mono, cx);
    all.into_iter()
        .find(|(session, _)| thread_id(s, *session, cx).as_deref() == Some(thread))
        .expect("the thread has its session")
        .1
}

fn show_reply(s: &Setup, mono: &str, slot: Slot, thread: &str, cx: &mut TestAppContext) {
    s.manager
        .update(cx, |m, cx| m.show_reply_draft(mono, slot, thread, cx));
    cx.run_until_parked();
}

fn reply_submitted(reply: &Entity<Conversation>, cx: &mut TestAppContext) -> MonoDraftSubmitted {
    reply.read_with(cx, |v, _| MonoDraftSubmitted {
        text: "more".into(),
        attachments: Vec::new(),
        harness: v.summary.provider.clone(),
        model: v.mono_model(),
        effort: v.settings.effort.clone(),
        access: v.settings.access,
        account: v.settings.account.id.clone(),
    })
}

#[gpui::test]
fn a_reply_composers_pick_belongs_to_its_thread_and_survives_the_mono_and_a_restart(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    // The Mono has a model of its own, so a pick holds one too.
    set_mono(
        &s,
        &mono,
        values("model-a", "low", AccessMode::Auto, "default"),
        cx,
    );
    let thread_a = report(&s, &mono, "Habit \u{b7} A", cx);
    let thread_b = report(&s, &mono, "Habit \u{b7} B", cx);
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    let reply = draft(&s, &mono, Slot::MainThread, cx);
    let mono_values = own(&channel, cx);
    show_reply(&s, &mono, Slot::MainThread, &thread_a, cx);
    reply.update(cx, |v, cx| v.choose_menu_for_test("access:full-access", cx));
    cx.run_until_parked();
    let picked = own(&reply, cx);
    assert_eq!(picked.2, AccessMode::FullAccess);
    // Another thread on the same surface shows the Mono's values, not A's pick.
    show_reply(&s, &mono, Slot::MainThread, &thread_b, cx);
    assert_eq!(own(&reply, cx), mono_values, "B shows the Mono's values");
    // B's first reply starts with them.
    let submitted = reply_submitted(&reply, cx);
    s.manager.update(cx, |m, cx| {
        m.submit_reply_draft(&mono, &thread_b, submitted, cx)
    });
    cx.run_until_parked();
    let (_, started) = nth(&s, &mono, 0, cx);
    assert_eq!(
        own(&started, cx).2,
        mono_values.2,
        "B uses the Mono's values"
    );
    // The Mono changes in its settings, then in its channel composer.
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::ReadOnly, &b),
        cx,
    );
    channel.update(cx, |v, cx| v.choose_menu_for_test("effort:medium", cx));
    cx.run_until_parked();
    show_reply(&s, &mono, Slot::MainThread, &thread_a, cx);
    assert_eq!(own(&reply, cx), picked, "A keeps its pick");
    // A restart: the drafts come back from the store and A still has it.
    s.manager.update(cx, |m, cx| {
        m.forget_drafts_for_test();
        m.reload_reply_picks_for_test(cx);
    });
    cx.run_until_parked();
    let reply = draft(&s, &mono, Slot::MainThread, cx);
    show_reply(&s, &mono, Slot::MainThread, &thread_a, cx);
    assert_eq!(own(&reply, cx), picked, "also after a restart");
    let submitted = reply_submitted(&reply, cx);
    s.manager.update(cx, |m, cx| {
        m.submit_reply_draft(&mono, &thread_a, submitted, cx)
    });
    cx.run_until_parked();
    let started = view_of(&s, &mono, &thread_a, cx);
    assert_eq!(own(&started, cx).2, AccessMode::FullAccess);
}

#[gpui::test]
fn an_untouched_reply_composer_follows_a_change_of_the_mono(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let thread = report(&s, &mono, "Habit \u{b7} A", cx);
    let reply = draft(&s, &mono, Slot::MainThread, cx);
    show_reply(&s, &mono, Slot::MainThread, &thread, cx);
    let changed = values("model-b", "high", AccessMode::ReadOnly, &b);
    set_mono(&s, &mono, changed.clone(), cx);
    cx.run_until_parked();
    assert_eq!(own(&reply, cx), changed);
}

#[gpui::test]
fn a_draft_made_while_the_mono_changes_shows_the_current_values(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    s.manager.update(cx, |m, cx| {
        m.ensure_draft(&mono, Slot::Floating, cx);
    });
    // The Mono changes after the draft was asked for and before it is attached.
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::ReadOnly, &b),
        cx,
    );
    let made = draft(&s, &mono, Slot::Floating, cx);
    cx.run_until_parked();
    assert_eq!(
        own(&made, cx),
        values("model-b", "high", AccessMode::ReadOnly, &b)
    );
}

fn usage_limited_thread(
    s: &Setup,
    mono: &str,
    cx: &mut TestAppContext,
) -> (Entity<Conversation>, String) {
    let (_, view) = idle_with_history(s, mono, cx);
    let thread = thread_id(s, nth(s, mono, 0, cx).0, cx);
    let message = fail_message(s, mono, thread, "mine", cx);
    view.update(cx, |v, _| {
        v.settings.usage_limit = Some(monocode_core::usage::Limit::default());
    });
    (view, message)
}

#[gpui::test]
fn the_usage_banners_account_pick_in_a_thread_waits_for_retry(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let (view, message) = usage_limited_thread(&s, &mono, cx);
    let before = view.read_with(cx, |v, _| v.test_launched());
    view.update(cx, |v, cx| {
        v.choose_menu_for_test(&format!("usage-account:{b}"), cx)
    });
    cx.run_until_parked();
    assert_eq!(account_of(&view, cx), b);
    assert!(view.read_with(cx, |v, _| v.settings.usage_limit.is_none()));
    assert_eq!(
        view.read_with(cx, |v, _| v.test_launched()),
        before,
        "nothing was launched by the pick"
    );
    s.manager
        .update(cx, |m, cx| m.queue_changed(&mono, &message, false, cx));
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |v, _| v.test_launched())
            .contains(&"mine".to_owned()),
        "Retry ran it on the new account"
    );
    assert_eq!(account_of(&view, cx), b);
}

#[gpui::test]
fn the_usage_banners_account_pick_in_a_single_chat_still_resumes(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Single);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let view = cx.update(|cx| s.manager.read(cx).open_chat(&mono).unwrap());
    let message = fail_message(&s, &mono, None, "mine", cx);
    view.update(cx, |v, _| {
        v.set_busy_for_test(false);
        v.settings.usage_limit = Some(monocode_core::usage::Limit::default());
    });
    view.update(cx, |v, cx| {
        v.choose_menu_for_test(&format!("usage-account:{b}"), cx)
    });
    cx.run_until_parked();
    assert_eq!(account_of(&view, cx), b);
    assert!(
        s.manager.read_with(cx, |m, _| m
            .roster
            .get(&mono)
            .unwrap()
            .outbox
            .iter()
            .all(|q| q.id != message || q.error.is_none())),
        "the switch resumed the failed message at once"
    );
}

// ---- review fixes, round 2 ----

fn pick_access(
    s: &Setup,
    mono: &str,
    thread: &str,
    cx: &mut TestAppContext,
) -> Entity<Conversation> {
    let reply = draft(s, mono, Slot::MainThread, cx);
    show_reply(s, mono, Slot::MainThread, thread, cx);
    reply.update(cx, |v, cx| v.choose_menu_for_test("access:full-access", cx));
    cx.run_until_parked();
    reply
}

fn pick_of(s: &Setup, thread: &str, cx: &mut TestAppContext) -> (Option<ChatChoice>, bool) {
    let (memory, stored) = s
        .manager
        .read_with(cx, |m, _| m.reply_pick_for_test(thread));
    (memory, stored.is_some())
}

#[gpui::test]
fn drawing_a_reply_composer_never_reads_the_store_for_a_pick(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = report(&s, &mono, "Habit \u{b7} A", cx);
    let reply = draft(&s, &mono, Slot::MainThread, cx);
    let before = own(&reply, cx);
    // A pick that appears in the store behind the app's back is not looked up while drawing.
    s.manager.read_with(cx, |m, _| {
        m.save_setting_for_test(
            &format!("mono-thread-choice:{thread}"),
            r#"{"harness":"codex","model":"sneaky","effort":"high","access":"full-access","account":"default"}"#,
        )
    });
    show_reply(&s, &mono, Slot::MainThread, &thread, cx);
    assert_eq!(own(&reply, cx), before);
    assert_eq!(pick_of(&s, &thread, cx).0, None);
}

#[gpui::test]
fn a_report_thread_opened_by_routing_uses_its_pick_and_the_key_goes_with_the_session(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = report(&s, &mono, "Habit \u{b7} A", cx);
    pick_access(&s, &mono, &thread, cx);
    assert!(pick_of(&s, &thread, cx).1, "the pick is stored");
    // A routed message, not the reply composer, gives the thread its session.
    s.manager.update(cx, |m, cx| {
        m.enqueue_in(
            &mono,
            Some(thread.clone()),
            mono::new_id(),
            "More?".into(),
            Vec::new(),
            false,
            cx,
        );
    });
    cx.run_until_parked();
    let started = view_of(&s, &mono, &thread, cx);
    assert_eq!(own(&started, cx).2, AccessMode::FullAccess);
    assert_eq!(pick_of(&s, &thread, cx), (None, false), "the key is gone");
}

#[gpui::test]
fn the_pick_stays_until_the_session_is_attached(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = report(&s, &mono, "Habit \u{b7} A", cx);
    let reply = pick_access(&s, &mono, &thread, cx);
    // Nothing opens a thread whose Mono is gone: its pick is not lost by a failed open.
    s.manager.update(cx, |m, cx| {
        m.open_thread_for_test("no-such-mono", &thread, cx)
    });
    cx.run_until_parked();
    assert!(
        pick_of(&s, &thread, cx).0.is_some(),
        "a failed open keeps it"
    );
    let submitted = reply_submitted(&reply, cx);
    s.manager.update(cx, |m, cx| {
        m.submit_reply_draft(&mono, &thread, submitted, cx)
    });
    assert!(
        pick_of(&s, &thread, cx).0.is_some(),
        "the submit alone does not drop it"
    );
    cx.run_until_parked();
    assert_eq!(pick_of(&s, &thread, cx), (None, false));
    assert_eq!(
        own(&view_of(&s, &mono, &thread, cx), cx).2,
        AccessMode::FullAccess
    );
}

#[gpui::test]
fn a_pick_is_complete_so_the_thread_runs_on_what_the_composer_showed(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = report(&s, &mono, "Habit \u{b7} A", cx);
    // The composer has a catalog whose default model it shows while none is set.
    draft(&s, &mono, Slot::MainThread, cx).update(cx, |v, _| {
        v.set_catalog_for_test(vec![monocode_core::catalog::Model {
            id: "model-a".into(),
            name: "model-a".into(),
            alias_target: None,
            efforts: vec!["low".into(), "high".into()],
            default_effort: None,
            fast: false,
            thinking: false,
            default: true,
            tiers: Vec::new(),
            controls: Vec::new(),
        }])
    });
    let reply = pick_access(&s, &mono, &thread, cx);
    let shown = reply.read_with(cx, |v, _| v.mono_shown_model());
    assert_eq!(
        shown.as_deref(),
        Some("model-a"),
        "the composer shows the catalog's"
    );
    assert_eq!(reply.read_with(cx, |v, _| v.mono_model()), None);
    let pick = pick_of(&s, &thread, cx).0.expect("a pick");
    assert_eq!(
        pick.model, shown,
        "the pick holds the model the composer shows"
    );
    assert!(pick.effort.is_some() && pick.account.is_some());
    s.manager.update(cx, |m, cx| {
        m.enqueue_in(
            &mono,
            Some(thread.clone()),
            mono::new_id(),
            "More?".into(),
            Vec::new(),
            false,
            cx,
        );
    });
    cx.run_until_parked();
    let started = view_of(&s, &mono, &thread, cx);
    assert_eq!(started.read_with(cx, |v, _| v.mono_shown_model()), shown);
    assert_eq!(own(&started, cx).1, pick.effort);
}

#[gpui::test]
fn deleting_a_mono_removes_the_picks_of_its_threads(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let thread = report(&s, &mono, "Habit \u{b7} A", cx);
    pick_access(&s, &mono, &thread, cx);
    assert!(pick_of(&s, &thread, cx).1);
    s.manager.update(cx, |m, cx| m.remove_mono(&mono, cx));
    cx.run_until_parked();
    assert_eq!(pick_of(&s, &thread, cx), (None, false));
}

#[gpui::test]
fn an_account_the_composer_cannot_take_is_not_a_pick(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let thread = report(&s, &mono, "Habit \u{b7} A", cx);
    let reply = draft(&s, &mono, Slot::MainThread, cx);
    // The Mono's account is not in the book (it was removed there).
    s.window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().update(cx, |center, cx| {
                center.book.remove(Kind::Codex, &b).unwrap();
                cx.notify();
            })
        })
        .unwrap();
    show_reply(&s, &mono, Slot::MainThread, &thread, cx);
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::ReadOnly, &b),
        cx,
    );
    cx.run_until_parked();
    assert_eq!(own(&reply, cx).0.as_deref(), Some("model-b"));
    assert_eq!(own(&reply, cx).3, "default", "the account is not taken");
    assert_eq!(
        pick_of(&s, &thread, cx),
        (None, false),
        "the Mono's own values are no pick"
    );
}

#[gpui::test]
fn a_shown_replys_pick_and_composer_ignore_the_monos_changes(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    let thread = report(&s, &mono, "Habit \u{b7} A", cx);
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    let reply = pick_access(&s, &mono, &thread, cx);
    let picked = own(&reply, cx);
    let stored = pick_of(&s, &thread, cx);
    assert!(stored.0.is_some());
    // The Mono changes in Settings and in its channel composer while A is still shown.
    set_mono(
        &s,
        &mono,
        values("model-b", "high", AccessMode::ReadOnly, &b),
        cx,
    );
    channel.update(cx, |v, cx| v.choose_menu_for_test("effort:medium", cx));
    cx.run_until_parked();
    assert_eq!(own(&reply, cx), picked, "A's composer is unchanged");
    assert_eq!(pick_of(&s, &thread, cx), stored, "A's pick is unchanged");
}

// ---- a thread resolves its account as a Single Mono's chat does ----

/// The channel composer of the Mono, as the user sees it, sent as a message.
fn send_from_channel(s: &Setup, mono: &str, text: &str, cx: &mut TestAppContext) {
    let channel = draft(s, mono, Slot::MainChannel, cx);
    let submitted = channel.read_with(cx, |v, _| MonoDraftSubmitted {
        text: text.into(),
        attachments: Vec::new(),
        harness: v.summary.provider.clone(),
        model: v.mono_model(),
        effort: v.settings.effort.clone(),
        access: v.settings.access,
        account: v.settings.account.id.clone(),
    });
    s.manager
        .update(cx, |m, cx| m.submit_draft(mono, submitted, cx));
    cx.run_until_parked();
}

/// Makes `label` the Codex account chosen for the folder new sessions start in.
fn select_for_home(s: &Setup, label: &'static str, cx: &mut TestAppContext) -> String {
    let id = add_codex(s, label, cx);
    s.window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().update(cx, |center, _| {
                center
                    .book
                    .select(Kind::Codex, &crate::monos::chief::home_dir(), &id)
                    .unwrap()
            })
        })
        .unwrap();
    id
}

#[gpui::test]
fn a_thread_started_from_the_channel_gets_the_account_a_single_chat_would_when_none_is_named(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    // The channel composer was made (and showed the default account) before the account was
    // chosen for the folder, as when it is made before the accounts are read.
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    assert_eq!(account_of(&channel, cx), "default");
    let chosen = select_for_home(&s, "Home pick", cx);
    assert!(defaults_of(&s, &mono, cx).and_then(|d| d.account).is_none());
    send_from_channel(&s, &mono, "hello", cx);
    let (_, thread) = nth(&s, &mono, 0, cx);
    assert_eq!(
        account_of(&thread, cx),
        chosen,
        "the stale composer account is not carried into the thread"
    );
}

#[gpui::test]
fn the_channel_composer_follows_the_account_a_mono_that_names_none_resolves_to(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    let chosen = select_for_home(&s, "Home pick", cx);
    // Any change of the Mono's values moves its composer to them.
    s.manager.update(cx, |m, cx| {
        m.set_threads_defaults(&mono, |d| d.access = Some(AccessMode::ReadOnly), cx)
    });
    cx.run_until_parked();
    assert_eq!(account_of(&channel, cx), chosen);
    assert!(
        defaults_of(&s, &mono, cx).and_then(|d| d.account).is_none(),
        "following is not a choice: the Mono still names no account"
    );
}

#[gpui::test]
fn an_account_picked_in_the_channel_composer_is_the_monos_and_its_threads(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let other = add_codex(&s, "Other", cx);
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    channel.update(cx, |v, cx| {
        v.mono_pick_account(
            crate::accounts::get(cx).unwrap().read(cx).profile(&other),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(
        defaults_of(&s, &mono, cx)
            .and_then(|d| d.account)
            .as_deref(),
        Some(other.as_str())
    );
    send_from_channel(&s, &mono, "hello", cx);
    let (_, thread) = nth(&s, &mono, 0, cx);
    assert_eq!(account_of(&thread, cx), other);
}

#[gpui::test]
fn a_model_picked_in_the_channel_composer_does_not_pin_a_stale_default_account(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    assert_eq!(account_of(&channel, cx), "default");
    // The folder's choice changes without the composer being told (it shows `default`).
    let chosen = select_for_home(&s, "Home pick", cx);
    assert!(defaults_of(&s, &mono, cx).is_none_or(|d| d.account.is_none()));
    channel.update(cx, |v, cx| {
        v.mono_config(Kind::Codex, Some("model-x".into()), Default::default(), cx)
            .unwrap();
    });
    cx.run_until_parked();
    let defaults = defaults_of(&s, &mono, cx).unwrap();
    assert_eq!(defaults.model.as_deref(), Some("model-x"));
    assert_eq!(defaults.account, None, "the stale account is not pinned");
    send_from_channel(&s, &mono, "hello", cx);
    let (_, thread) = nth(&s, &mono, 0, cx);
    assert_eq!(account_of(&thread, cx), chosen);
}

#[gpui::test]
fn the_channel_composer_follows_a_change_of_the_folders_account(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    let other = add_codex(&s, "Other", cx);
    s.window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().update(cx, |center, cx| {
                center
                    .book
                    .select(Kind::Codex, &crate::monos::chief::home_dir(), &other)
                    .unwrap();
                cx.notify();
            })
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(account_of(&channel, cx), other);
    assert!(defaults_of(&s, &mono, cx).is_none_or(|d| d.account.is_none()));
}

/// A Codex catalog without the stored `gpt-6.2-sol`; `with_default` names one explicit default.
fn seed_withdrawn_catalog(account: &str, with_default: bool, cx: &mut TestAppContext) {
    cx.update(|cx| {
        let profile = crate::accounts::get(cx).unwrap().read(cx).profile(account);
        let model = |id: &str, default: bool| monocode_core::catalog::Model {
            id: id.into(),
            name: id.into(),
            alias_target: None,
            efforts: vec!["low".into(), "medium".into()],
            default_effort: Some("medium".into()),
            fast: false,
            thinking: false,
            default,
            tiers: Vec::new(),
            controls: Vec::new(),
        };
        monocode_core::catalog::seed_cached(
            Kind::Codex,
            &profile,
            vec![
                model("gpt-6-luna", with_default),
                model("gpt-5.6-luna", false),
            ],
        );
    });
}

/// What a Threads Mono with the stored `gpt-6.2-sol` shows and starts: (settings label, notice,
/// stored model, channel composer model, new thread's model and effort).
type Shown = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    (Option<String>, Option<String>),
);

fn run_with_stored_sol(s: &Setup, mono: &str, cx: &mut TestAppContext) -> Shown {
    let channel = draft(s, mono, Slot::MainChannel, cx);
    let visual = &mut open_settings(s, mono, cx);
    let label = s
        .manager
        .read_with(visual, |m, cx| m.mono_model_label(cx))
        .to_string();
    let notice = s
        .manager
        .read_with(visual, |m, cx| m.threads_model_notice(mono, cx));
    let stored = defaults_of(s, mono, visual).and_then(|d| d.model);
    // The composer follows once the catalog is seen (any change of the draft).
    s.manager.update(visual, |m, cx| {
        m.set_threads_defaults(mono, |d| d.access = Some(AccessMode::Auto), cx)
    });
    visual.run_until_parked();
    let shown = channel.read_with(visual, |v, _| v.mono_model());
    submit(s, mono, "hello", visual);
    let (_, thread) = nth(s, mono, 0, visual);
    let ran = thread.read_with(visual, |v, _| (v.mono_model(), v.settings.effort.clone()));
    (label, notice, stored, shown, ran)
}

fn set_stored_sol(s: &Setup, mono: &str, account: &str, cx: &mut TestAppContext) {
    set_mono(
        s,
        mono,
        values("gpt-6.2-sol", "high", AccessMode::Auto, account),
        cx,
    );
}

#[gpui::test]
fn a_withdrawn_stored_model_is_replaced_by_the_catalogs_explicit_default_for_new_threads(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    seed_withdrawn_catalog(&b, true, cx);
    set_stored_sol(&s, &mono, &b, cx);
    let (label, notice, stored, shown, (ran_model, ran_effort)) =
        run_with_stored_sol(&s, &mono, cx);
    assert_eq!(label, "gpt-6-luna");
    assert_eq!(
        notice.as_deref(),
        Some("GPT-6.2-Sol unavailable, using gpt-6-luna")
    );
    assert_eq!(
        stored.as_deref(),
        Some("gpt-6.2-sol"),
        "nothing is rewritten"
    );
    assert_eq!(
        shown.as_deref(),
        Some("gpt-6-luna"),
        "the composer shows it"
    );
    assert_eq!(ran_model.as_deref(), Some("gpt-6-luna"));
    // `high` is not an effort of the new model: its own default is used.
    assert_eq!(ran_effort.as_deref(), Some("medium"));
    // Still the stored one after all of it.
    assert_eq!(
        defaults_of(&s, &mono, cx).and_then(|d| d.model).as_deref(),
        Some("gpt-6.2-sol")
    );
}

#[gpui::test]
fn a_hidden_model_is_not_withdrawn(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    seed_withdrawn_catalog(&b, true, cx);
    cx.update(|cx| {
        let profile = crate::accounts::get(cx).unwrap().read(cx).profile(&b);
        monocode_core::catalog::seed_hidden(Kind::Codex, &profile, vec!["gpt-6.2-sol".into()]);
    });
    set_stored_sol(&s, &mono, &b, cx);
    let (label, notice, _, shown, (ran_model, ran_effort)) = run_with_stored_sol(&s, &mono, cx);
    assert_ne!(label, "gpt-6-luna");
    assert_eq!(notice, None);
    assert_eq!(shown.as_deref(), Some("gpt-6.2-sol"));
    assert_eq!(ran_model.as_deref(), Some("gpt-6.2-sol"));
    assert_eq!(ran_effort.as_deref(), Some("high"));
}

#[gpui::test]
fn a_catalog_without_an_explicit_default_replaces_nothing(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    seed_withdrawn_catalog(&b, false, cx);
    set_stored_sol(&s, &mono, &b, cx);
    let (label, notice, _, shown, (ran_model, _)) = run_with_stored_sol(&s, &mono, cx);
    assert_ne!(label, "gpt-6-luna");
    assert_eq!(notice, None);
    assert_eq!(shown.as_deref(), Some("gpt-6.2-sol"));
    assert_eq!(ran_model.as_deref(), Some("gpt-6.2-sol"));
}

#[gpui::test]
fn an_account_without_a_loaded_catalog_replaces_nothing(cx: &mut TestAppContext) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let b = add_codex(&s, "B", cx);
    set_stored_sol(&s, &mono, &b, cx);
    let (_, notice, _, shown, (ran_model, _)) = run_with_stored_sol(&s, &mono, cx);
    assert_eq!(notice, None);
    assert_eq!(shown.as_deref(), Some("gpt-6.2-sol"));
    assert_eq!(ran_model.as_deref(), Some("gpt-6.2-sol"));
}

#[gpui::test]
fn the_channel_composer_ignores_a_notify_that_changes_no_account_and_follows_one_that_does(
    cx: &mut TestAppContext,
) {
    let (s, mono) = make(cx, ChatType::Threads);
    settled(&s, cx);
    let channel = draft(&s, &mono, Slot::MainChannel, cx);
    let other = add_codex(&s, "Other", cx);
    let notify = |s: &Setup, cx: &mut TestAppContext| {
        s.window
            .update(cx, |_, _, cx| {
                crate::accounts::get(cx)
                    .unwrap()
                    .update(cx, |_, cx| cx.notify())
            })
            .unwrap();
        cx.run_until_parked();
    };
    // A first look settles the draft on the account the Mono resolves to.
    notify(&s, cx);
    channel.update(cx, |v, _| v.settings.effort = Some("high".into()));
    // Another notification (a usage refresh) does not touch the draft.
    notify(&s, cx);
    assert_eq!(
        channel
            .read_with(cx, |v, _| v.settings.effort.clone())
            .as_deref(),
        Some("high")
    );
    // The account the Mono resolves to changes: the draft takes the Mono's values again.
    s.window
        .update(cx, |_, _, cx| {
            crate::accounts::get(cx).unwrap().update(cx, |center, cx| {
                center
                    .book
                    .select(Kind::Codex, &crate::monos::chief::home_dir(), &other)
                    .unwrap();
                cx.notify();
            })
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(account_of(&channel, cx), other);
}
