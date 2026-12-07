//! Fixtures shared by the tests of the paths that start chats, and the Settings model-catalog
//! discovery tests that live beside them.
use super::*;
use gpui::{TestAppContext, WindowHandle};
use monocode_core::test_support::NoClis;

const PROJECT: &str = "/work/monocode";

pub(crate) fn known(shell: &Shell) -> HashSet<i64> {
    shell.session_summaries.keys().copied().collect()
}

/// The sessions that appeared since `before`.
pub(crate) fn since(shell: &Shell, before: &HashSet<i64>) -> Vec<i64> {
    let mut ids: Vec<_> = known(shell).difference(before).copied().collect();
    ids.sort();
    ids
}

/// A conversation in the shell, and a chat in the store.
pub(crate) fn assert_chat(shell: &Shell, id: i64) {
    assert!(shell.sessions.contains_key(&id), "{id} has a conversation");
}

fn window(cx: &mut TestAppContext) -> (WindowHandle<Shell>, i64, i64) {
    crate::shell::tests::window(cx)
}

#[gpui::test]
fn a_handoff_or_second_opinion_is_a_chat(cx: &mut TestAppContext) {
    use crate::response_actions::Transfer;
    use monocode_core::response::{Target, TransferKind};
    let _clis = NoClis::new();
    let (window, _, _) = window(cx);
    let before = window
        .update(cx, |shell, _, cx| {
            let before = known(shell);
            shell.transfer_response(
                Transfer {
                    kind: TransferKind::Handoff,
                    target: Target {
                        provider: "claude".into(),
                        model: None,
                        effort: None,
                        settings: Default::default(),
                    },
                    from: "codex".into(),
                    turn: Vec::new(),
                    through: Vec::new(),
                    cwd: PROJECT.into(),
                    title: "Handoff".into(),
                    settings: Default::default(),
                },
                cx,
            );
            before
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |shell, _, _| {
            let ids = since(shell, &before);
            assert_eq!(ids.len(), 1);
            assert_chat(shell, ids[0]);
            assert_eq!(shell.session_summaries[&ids[0]].provider, "claude");
        })
        .unwrap();
}

/// A session the removed terminal mode made: its stored agent settings say `"surface":"tui"` and
/// it has the provider's thread id. It opens as a chat, and the next send resumes that thread.
#[cfg(unix)]
#[gpui::test]
fn a_legacy_terminal_session_opens_as_a_chat_and_resumes_its_thread(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let s = crate::monos::tests::setup(cx);
    let args = std::env::temp_dir().join(format!("legacy-resume-{}.args", s.session));
    let script = std::env::temp_dir().join(format!("legacy-resume-{}.sh", s.session));
    std::fs::write(
        &script,
        format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n", args.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    // SAFETY: each test runs alone (see `NoClis`), so no other thread uses the environment.
    unsafe { std::env::set_var("MONOCODE_CLAUDE_BINARY", &script) };
    let id = s
        .window
        .update(cx, |shell, _, cx| {
            let store = crate::runtime::locked(&shell.store).unwrap();
            let created = store.create("claude", &s.project).unwrap();
            store
                .save_setting(&format!("agent:{}", created.id), r#"{"surface":"tui"}"#)
                .unwrap();
            store.provider_id(created.id, "legacy-thread").unwrap();
            let summary = store
                .sessions()
                .unwrap()
                .into_iter()
                .find(|row| row.id == created.id)
                .unwrap();
            drop(store);
            assert!(summary.has_messages, "the terminal session is still listed");
            shell.add(summary, cx);
            created.id
        })
        .unwrap();
    cx.run_until_parked();
    let view = s
        .window
        .update(cx, |shell, _, _| {
            assert_chat(shell, id);
            shell.sessions[&id].clone()
        })
        .unwrap();
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).summary.provider_id.as_deref(),
            Some("legacy-thread")
        )
    });
    view.update(cx, |view, cx| view.desktop_send_for_test("continue", cx));
    for _ in 0..100 {
        cx.run_until_parked();
        if args.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let seen = std::fs::read_to_string(&args).unwrap_or_default();
    // SAFETY: as above.
    unsafe { std::env::remove_var("MONOCODE_CLAUDE_BINARY") };
    let _ = std::fs::remove_file(&script);
    let _ = std::fs::remove_file(&args);
    let lines: Vec<&str> = seen.lines().collect();
    let at = lines.iter().position(|arg| *arg == "--resume");
    assert_eq!(
        at.and_then(|at| lines.get(at + 1)).copied(),
        Some("legacy-thread"),
        "the provider was asked to resume the stored thread: {seen:?}"
    );
}

/// Settings lists an Agent CLI's models from the catalog discovered for the
/// account new sessions use, even with no open session of that provider, so a
/// setup-token default account makes Claude selectable as the default agent.
#[gpui::test]
fn settings_lists_models_discovered_for_the_default_account(cx: &mut TestAppContext) {
    let (window, _, _) = window(cx);
    window
        .update(cx, |shell, _, cx| {
            if crate::accounts::get(cx).is_none() {
                crate::accounts::install(shell.store.clone(), cx);
            }
            let center = crate::accounts::get(cx).unwrap();
            let profile = center.update(cx, |center, _| {
                let account = center.book.add(Kind::Claude, "Setup token").unwrap();
                center
                    .book
                    .set_preferred(Kind::Claude, &account.id)
                    .unwrap();
                center.selected(Kind::Claude, PROJECT)
            });
            assert_ne!(profile.id, monocode_core::accounts::DEFAULT);
            shell.workspace.project = PROJECT.into();
            let model = monocode_core::catalog::Model {
                id: "settings-catalog-test".into(),
                name: "Settings catalog test".into(),
                alias_target: None,
                efforts: Vec::new(),
                default_effort: None,
                fast: false,
                thinking: false,
                default: true,
                tiers: Vec::new(),
                controls: Vec::new(),
            };
            // The CLI login's catalog is not the one new sessions would use.
            assert!(
                !shell
                    .settings_context(cx)
                    .catalogs
                    .get("claude")
                    .is_some_and(|rows| rows.iter().any(|(id, _)| id == "settings-catalog-test"))
            );
            monocode_core::catalog::seed_cached(Kind::Claude, &profile, vec![model]);
            let rows = shell.settings_context(cx).catalogs.remove("claude");
            monocode_core::catalog::invalidate(Kind::Claude, &profile);
            assert_eq!(
                rows.unwrap()[0],
                (
                    "settings-catalog-test".to_owned(),
                    "Settings catalog test".to_owned()
                )
            );
        })
        .unwrap();
}

/// Opening Settings discovers the catalog of every provider without one,
/// including providers that have no accounts, so an installed CLI with no
/// open session is listed with models. Account events only reach providers
/// with accounts, and a rename starts no discovery at all.
#[gpui::test]
fn settings_discovers_every_missing_catalog_but_not_on_a_rename(cx: &mut TestAppContext) {
    let (window, _, _) = window(cx);
    window
        .update(cx, |shell, window, cx| {
            if crate::accounts::get(cx).is_none() {
                crate::accounts::install(shell.store.clone(), cx);
            }
            shell.workspace.project = PROJECT.into();
            shell.open_settings(crate::settings::Section::Providers, window, cx);
            let opened = shell.settings_opened_catalogs(cx);
            assert!(opened.contains(&Kind::Cursor), "{opened:?}");
            assert!(opened.contains(&Kind::Claude), "{opened:?}");

            // A discovered catalog of a provider without accounts is listed.
            let profile = monocode_core::accounts::Profile::default();
            let model = monocode_core::catalog::Model {
                id: "settings-cursor-test".into(),
                name: "Cursor test".into(),
                alias_target: None,
                efforts: Vec::new(),
                default_effort: None,
                fast: false,
                thinking: false,
                default: true,
                tiers: Vec::new(),
                controls: Vec::new(),
            };
            monocode_core::catalog::seed_cached(Kind::Cursor, &profile, vec![model]);
            let rows = shell.settings_context(cx).catalogs.remove("cursor");
            monocode_core::catalog::invalidate(Kind::Cursor, &profile);
            assert_eq!(rows.unwrap()[0].0, "settings-cursor-test");

            let center = crate::accounts::get(cx).unwrap();
            let account = center.update(cx, |center, _| {
                center.book.add(Kind::Claude, "Work").unwrap().id
            });
            // Adding an account changes no account new sessions use.
            assert!(shell.settings_accounts_changed(false, cx).is_empty());
            center.update(cx, |center, _| {
                center
                    .book
                    .rename(Kind::Claude, &account, "Renamed")
                    .unwrap()
            });
            assert!(
                shell.settings_accounts_changed(false, cx).is_empty(),
                "a rename starts no discovery"
            );
            center.update(cx, |center, _| {
                center.book.set_preferred(Kind::Claude, &account).unwrap()
            });
            let changed = shell.settings_accounts_changed(false, cx);
            assert!(changed.contains(&Kind::Claude), "{changed:?}");
            assert!(
                changed
                    .iter()
                    .all(|kind| monocode_core::accounts::supports_accounts(*kind)),
                "{changed:?}"
            );
        })
        .unwrap();
}
