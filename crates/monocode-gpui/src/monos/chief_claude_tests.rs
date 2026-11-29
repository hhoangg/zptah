//! The Chief runs on Claude Code and a Claude account, whatever else the roster or its chat
//! stored: the stale harness is corrected, the account never belongs to another provider, and
//! the header status says only what is wrong now.
use super::chief::{NO_CLAUDE_ACCOUNT, home_dir, set_claude_installed};
use super::chief_tests::{World, world};
use super::*;
use gpui::TestAppContext;
use monocode_core::agent::ProviderSwitch;

/// A settings revision newer than any the open chat saved (revisions are nanoseconds).
fn next_revision() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}

/// A named account of `kind` in the app's book; returns its id.
fn add_account(kind: Kind, label: &str, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        let center = crate::accounts::get(cx).unwrap();
        center.update(cx, |c, _| c.book.add(kind, label).unwrap().id)
    })
}

/// Makes `id` the account of `kind` selected for $HOME and the default for new sessions.
fn select_for_home(kind: Kind, id: &str, cx: &mut TestAppContext) {
    cx.update(|cx| {
        let center = crate::accounts::get(cx).unwrap();
        center.update(cx, |c, _| {
            c.book.select(kind, &home_dir(), id).unwrap();
            c.book.set_preferred(kind, id).unwrap();
        });
    });
}

fn chief_account_id(w: &World, cx: &mut TestAppContext) -> Result<String, String> {
    cx.update(|cx| w.manager.read(cx).chief_account(cx).map(|p| p.id))
}

fn chat_account(w: &World, cx: &mut TestAppContext) -> String {
    cx.update(|cx| {
        let m = w.manager.read(cx);
        m.chief_chat().unwrap().read(cx).settings.account.id.clone()
    })
}

#[gpui::test]
fn a_codex_selection_for_home_never_becomes_the_chiefs_account(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let codex = add_account(Kind::Codex, "Codex work", cx);
    select_for_home(Kind::Codex, &codex, cx);
    w.manager.update(cx, |m, cx| m.chief_changed(cx));
    cx.run_until_parked();
    // The Chief's chat is on Claude, on a Claude account.
    assert_eq!(chief_account_id(&w, cx).unwrap(), "default");
    assert_eq!(chat_account(&w, cx), "default");
    // The page's profile and the catalog lookups read the same helper.
    cx.update(|cx| {
        let m = w.manager.read(cx);
        assert_eq!(m.chief_account(cx).unwrap().id, "default");
        let m = w.manager.read(cx);
        assert_eq!(m.chief_chat().unwrap().read(cx).summary.provider, "claude");
        assert!(m.chief_status.is_none());
    });
}

#[gpui::test]
fn the_chiefs_account_follows_its_own_pick_then_the_chat_then_home(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let first = add_account(Kind::Claude, "First", cx);
    let second = add_account(Kind::Claude, "Second", cx);
    let codex = add_account(Kind::Codex, "Codex", cx);
    // Nothing named: the Claude account selected for $HOME.
    select_for_home(Kind::Claude, &first, cx);
    select_for_home(Kind::Codex, &codex, cx);
    w.manager.update(cx, |m, cx| {
        m.chief_chat = None;
        m.update_chief(|c| c.account = None, cx)
    });
    assert_eq!(chief_account_id(&w, cx).unwrap(), first);
    // Its own pick wins, when it is a Claude account.
    w.manager.update(cx, |m, cx| {
        m.update_chief(|c| c.account = Some(second.clone()), cx)
    });
    assert_eq!(chief_account_id(&w, cx).unwrap(), second);
    // An account of another provider, or one that is gone, is not used.
    for stale in [codex.clone(), "gone".to_owned()] {
        w.manager.update(cx, |m, cx| {
            m.update_chief(|c| c.account = Some(stale.clone()), cx)
        });
        assert_eq!(chief_account_id(&w, cx).unwrap(), first, "{stale}");
    }
    cx.run_until_parked();
    // With no pick, the chat's own Claude account stays.
    w.manager
        .update(cx, |m, cx| m.update_chief(|c| c.account = None, cx));
    cx.run_until_parked();
    let chat = cx.update(|cx| w.manager.read(cx).chief_chat().unwrap().clone());
    chat.update(cx, |view, _| {
        view.settings.account = monocode_core::accounts::Profile::default()
    });
    assert_eq!(chief_account_id(&w, cx).unwrap(), "default");
}

#[gpui::test]
fn a_chat_stored_on_another_harness_is_corrected_and_the_header_error_clears(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "antigravity");
    cx.update(|cx| {
        let m = w.manager.read(cx);
        assert_eq!(m.roster.chief.as_ref().unwrap().harness, None);
        assert_eq!(m.roster.chief.as_ref().unwrap().model, None);
    });
    // The state of the report, in the database: the session on Antigravity with its model, a
    // switch pending from it; the chat is closed and the header shows the old refusal.
    {
        let db = locked(&w.store).unwrap();
        let settings = monocode_core::agent::Settings {
            // Above what the open chat saved, or the store keeps the newer row.
            revision: next_revision(),
            model: Some("claude-opus-5-5".into()),
            pending_provider_switch: Some(ProviderSwitch {
                from: "antigravity".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        db.configure_agent(w.chief_chat, "antigravity", &settings)
            .unwrap();
        assert_eq!(
            db.mono_session(w.chief_chat).unwrap().unwrap().provider,
            "antigravity"
        );
    }
    w.manager.update(cx, |m, cx| {
        m.chief_chat = None;
        m.chief_status = Some(monocode_core::provider::CHIEF_HARNESS_REFUSAL.into());
        m.ensure_chief_chat(cx);
        m.chief_changed(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let m = w.manager.read(cx);
        assert!(m.chief_status.is_none(), "{:?}", m.chief_status);
        let view = m.chief_chat().expect("the saved chat opened").read(cx);
        assert_eq!(view.summary.provider, "claude");
        assert!(view.settings.pending_provider_switch.is_none());
        assert!(view.settings.handoff.is_none());
        // The store changed too, so a restart opens it on Claude.
        let db = locked(&m.store).unwrap();
        assert_eq!(
            db.mono_session(w.chief_chat).unwrap().unwrap().provider,
            "claude"
        );
        let saved = db.agent_settings(w.chief_chat).unwrap().unwrap();
        assert!(saved.pending_provider_switch.is_none());
        assert_ne!(saved.model.as_deref(), Some("claude-opus-5-5"));
    });
    // The turn would run on Claude: the chat sends as it is on Claude.
    let sent = w.manager.update(cx, |m, cx| m.chief_send("hi".into(), cx));
    assert!(sent.is_ok(), "{sent:?}");
    cx.update(|cx| {
        let view = w.manager.read(cx).chief_chat().unwrap().read(cx);
        assert_eq!(view.summary.provider, "claude");
    });
}

#[gpui::test]
fn switching_back_to_claude_keeps_the_old_thread_with_its_account(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let a = add_account(Kind::Claude, "A", cx);
    let b = add_account(Kind::Claude, "B", cx);
    select_for_home(Kind::Claude, &b, cx);
    // Created on Claude with account A and a thread, switched to Antigravity, never switched
    // back: the pending switch remembers the Claude side.
    {
        let center = cx.update(|cx| crate::accounts::get(cx).unwrap());
        let account_a = cx.update(|cx| center.read(cx).profile(&a));
        let db = locked(&w.store).unwrap();
        let settings = monocode_core::agent::Settings {
            revision: next_revision(),
            pending_provider_switch: Some(ProviderSwitch {
                from: "claude".into(),
                account: account_a,
                provider_id: Some("thread-a".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        db.configure_agent(w.chief_chat, "antigravity", &settings)
            .unwrap();
    }
    w.manager.update(cx, |m, cx| {
        m.chief_chat = None;
        m.ensure_chief_chat(cx);
    });
    cx.run_until_parked();
    // The chat is back on Claude with the account that owns its thread: nothing moved the
    // thread to B's config dir without a transfer.
    cx.update(|cx| {
        let view = w.manager.read(cx).chief_chat().unwrap().read(cx);
        assert_eq!(view.summary.provider, "claude");
        assert_eq!(view.settings.account.id, a);
        assert_eq!(view.summary.provider_id.as_deref(), Some("thread-a"));
        assert!(view.settings.pending_provider_switch.is_none());
        let m = w.manager.read(cx);
        assert_eq!(m.chief_account(cx).unwrap().id, a);
    });
}

#[gpui::test]
fn a_chat_that_is_fine_is_left_as_the_owner_set_it_on_open(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    {
        let db = locked(&w.store).unwrap();
        let settings = monocode_core::agent::Settings {
            revision: next_revision(),
            model: Some("opus".into()),
            effort: Some("max".into()),
            ..Default::default()
        };
        db.configure_agent(w.chief_chat, "claude", &settings)
            .unwrap();
    }
    w.manager.update(cx, |m, cx| {
        m.chief_chat = None;
        m.ensure_chief_chat(cx);
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = w.manager.read(cx).chief_chat().unwrap().read(cx);
        assert_eq!(view.summary.provider, "claude");
        assert_eq!(view.settings.effort.as_deref(), Some("max"));
        let saved = locked(&w.manager.read(cx).store)
            .unwrap()
            .agent_settings(w.chief_chat)
            .unwrap()
            .unwrap();
        assert_eq!(saved.model.as_deref(), Some("opus"));
    });
}

#[gpui::test]
fn the_chiefs_chat_never_switches_to_another_harness(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let chat = cx.update(|cx| w.manager.read(cx).chief_chat().unwrap().clone());
    assert!(chat.read_with(cx, |view, _| view.is_chief_chat()));
    let refused = chat.update(cx, |view, cx| {
        view.mono_config(Kind::Antigravity, None, Default::default(), cx)
    });
    assert!(refused.is_err());
    cx.update(|cx| assert_eq!(chat.read(cx).summary.provider, "claude"));
    let kept = chat.update(cx, |view, cx| {
        view.mono_config(Kind::Claude, Some("opus".into()), Default::default(), cx)
    });
    assert!(kept.is_ok());
}

#[gpui::test]
fn without_claude_code_the_chief_says_what_to_do_and_recovers(cx: &mut TestAppContext) {
    set_claude_installed(false);
    let w = world(cx, "claude");
    cx.update(|cx| {
        let m = w.manager.read(cx);
        assert_eq!(m.chief_status.as_deref(), Some(NO_CLAUDE_ACCOUNT));
        assert_eq!(m.chief_account(cx), Err(NO_CLAUDE_ACCOUNT.to_owned()));
    });
    assert!(NO_CLAUDE_ACCOUNT.contains("Settings > Accounts"));
    let error = w
        .manager
        .update(cx, |m, cx| m.chief_send("hi".into(), cx))
        .unwrap_err();
    assert_eq!(error, NO_CLAUDE_ACCOUNT);
    // The failed send started a probe; let it end before the answer changes.
    cx.run_until_parked();
    cx.update(|cx| {
        let profile = w.manager.read(cx).chief_web_profile(cx);
        assert_eq!(profile["harness"]["ok"], false);
        assert_eq!(profile["harness"]["line"], NO_CLAUDE_ACCOUNT);
    });
    // A named Claude account does not help: every Claude account needs Claude Code.
    add_account(Kind::Claude, "Token", cx);
    cx.update(|cx| assert!(w.manager.read(cx).chief_account(cx).is_err()));
    // Claude Code appears: the next probe (any chief change) clears the status by itself.
    set_claude_installed(true);
    w.manager.update(cx, |m, cx| m.chief_changed(cx));
    cx.run_until_parked();
    cx.update(|cx| {
        let m = w.manager.read(cx);
        assert!(m.chief_status.is_none(), "{:?}", m.chief_status);
        assert!(m.chief_chat().is_some());
        assert!(m.chief_account(cx).is_ok());
    });
}

#[gpui::test]
fn the_status_clears_on_send_once_claude_code_is_found(cx: &mut TestAppContext) {
    set_claude_installed(false);
    let w = world(cx, "claude");
    cx.update(|cx| assert!(w.manager.read(cx).chief_status.is_some()));
    set_claude_installed(true);
    // The send itself still fails, and starts the probe that finds Claude Code; the owner's
    // text goes back to the composer (`chief_attach`), and the Chief is usable right after.
    let first = w.manager.update(cx, |m, cx| m.chief_send("hi".into(), cx));
    assert!(first.is_err());
    cx.run_until_parked();
    cx.update(|cx| {
        let m = w.manager.read(cx);
        assert!(m.chief_status.is_none(), "{:?}", m.chief_status);
        assert!(m.chief_chat().is_some());
    });
    let second = w.manager.update(cx, |m, cx| m.chief_send("hi".into(), cx));
    assert!(second.is_ok(), "{second:?}");
}

#[gpui::test]
fn a_correction_that_could_not_run_is_retried_when_the_chat_changes(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let chat = cx.update(|cx| w.manager.read(cx).chief_chat().unwrap().clone());
    chat.update(cx, |view, _| {
        view.settings.pending_provider_switch = Some(ProviderSwitch {
            from: "antigravity".into(),
            ..Default::default()
        });
        assert!(view.chief_needs_correction());
    });
    w.manager.update(cx, |m, cx| m.chief_chat_changed(cx));
    cx.update(|cx| assert!(!chat.read(cx).chief_needs_correction()));
}
