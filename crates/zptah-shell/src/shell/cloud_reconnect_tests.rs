//! Cloud auto reconnect in the shell: one reconnect per instance, no wake of a stopped one, the
//! neutral status. No timers: the tests give their own `now` and a fake network, and `gh` and
//! the Host are the fakes of `cloud_wake`.
use super::cloud::CloudMark;
use super::*;
use crate::cloud_wake::fakes::{AUTH_OK, FakeHost, Gh, install, serial};
use crate::conversation::AutoReconnect;
use crate::network_monitor::NetworkMonitor;
use gpui::TestAppContext;
use monocode_core::cloud_sessions::{
    CloudBackendKind, CloudRef, CloudState, auto_reconnect::InstanceState,
};
use serde_json::json;
use std::sync::Arc;

const NAME: &str = "octo-run";

fn add_session(shell: &mut Shell, cx: &mut Context<Shell>) -> i64 {
    let id = {
        let store = shell.store.lock().unwrap();
        let project = store
            .remember_cloud_project(
                &format!("env-{NAME}"),
                &json!({"id":"p","cwd":"/workspaces/widgets"}),
                "/work/monocode",
                NAME,
            )
            .unwrap();
        store.create("claude", &project.key).unwrap().id
    };
    let summary = locked(&shell.store)
        .unwrap()
        .sessions()
        .unwrap()
        .into_iter()
        .find(|s| s.id == id)
        .unwrap();
    shell.session_summaries.insert(id, summary);
    shell.order.push(id);
    shell.cloud_marks.insert(
        id,
        CloudMark {
            local_project: "/work/monocode".into(),
            codespace: NAME.into(),
            kind: CloudBackendKind::Codespaces,
        },
    );
    shell.ensure_session(id, cx).expect("conversation");
    id
}

/// A window with `sessions` cloud sessions on one codespace whose `gh` says `gh_state`, and the
/// network `network`.
fn world(
    cx: &mut TestAppContext,
    gh_state: &'static str,
    sessions: usize,
    network: &NetworkMonitor,
    refresh: Result<(), String>,
) -> (gpui::WindowHandle<Shell>, Vec<i64>, Arc<Gh>, Arc<FakeHost>) {
    let (window, _, _) = crate::shell::tests::window(cx);
    let (gh, host, ids) = window
        .update(cx, |shell, _, cx| {
            let (gh, host) = install(shell.store.clone(), AUTH_OK, gh_state);
            shell.cloud = monocode_core::mono::cloud_api::CloudApi::shared(&shell.store)
                .unwrap()
                .cloud()
                .clone();
            shell.auto_reconnect = cloud_reconnect::State::with_network(network.clone());
            // The Host answers the reload that follows a reconnect.
            shell.remote_refresh_stub = Some(refresh);
            let ids = (0..sessions).map(|_| add_session(shell, cx)).collect();
            shell
                .cloud_states
                .insert(NAME.into(), CloudState::Available);
            (gh, host, ids)
        })
        .unwrap();
    host.0.lock().unwrap().clear();
    (window, ids, gh, host)
}

fn ensures(host: &FakeHost) -> usize {
    host.0
        .lock()
        .unwrap()
        .iter()
        .filter(|call| call.starts_with("ensure"))
        .count()
}

/// Every open session of the instance loses its link, as its poll would report.
fn lose_links(window: gpui::WindowHandle<Shell>, ids: &[i64], cx: &mut TestAppContext) {
    window
        .update(cx, |shell, _, cx| {
            for id in ids {
                shell.sessions[id].update(cx, |view, cx| {
                    view.remote_connection_error("connection reset by peer", cx)
                });
            }
        })
        .unwrap();
    // What the one-second clock does next (the events were delivered after the update).
    window
        .update(cx, |shell, _, cx| shell.auto_reconnect_tick(cx))
        .unwrap();
    cx.run_until_parked();
}

#[gpui::test]
fn several_sessions_on_one_instance_share_one_reconnect(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, ids, _gh, host) = world(cx, "Available", 3, &network, Ok(()));
    lose_links(window, &ids, cx);
    assert_eq!(ensures(&host), 1, "{:?}", host.0.lock().unwrap());
    // The reconnect succeeded: the entry is gone and nobody shows a status.
    window
        .update(cx, |shell, _, cx| {
            assert!(shell.auto_reconnect.entries_for_test().is_empty());
            for id in &ids {
                assert_eq!(shell.sessions[id].read(cx).auto_reconnect_for_test(), None);
            }
        })
        .unwrap();
}

#[gpui::test]
fn offline_shows_a_neutral_status_and_the_network_returning_reconnects(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(false);
    let (window, ids, _gh, host) = world(cx, "Available", 2, &network, Ok(()));
    lose_links(window, &ids, cx);
    // No network path: nothing is looked at or started, however much time passes.
    for now in [10, 600, 24 * 3600] {
        window
            .update(cx, |shell, _, cx| {
                let due = shell.auto_reconnect_step(now, false, false, cx);
                assert!(due.is_empty());
            })
            .unwrap();
    }
    assert_eq!(ensures(&host), 0);
    window
        .update(cx, |shell, _, cx| {
            for id in &ids {
                let view = shell.sessions[id].read(cx);
                assert_eq!(view.auto_reconnect_for_test(), Some(AutoReconnect::Offline));
                assert_eq!(view.status_for_test(), "Offline, waiting for network");
            }
        })
        .unwrap();
    // The network returns: due at once, one look, one reconnect.
    network.set(true);
    window
        .update(cx, |shell, _, cx| {
            let due = shell.auto_reconnect_step(24 * 3600 + 5, true, true, cx);
            assert_eq!(due, vec![CloudRef::codespace(NAME)]);
            shell.auto_reconnect_apply(
                &CloudRef::codespace(NAME),
                InstanceState::Running,
                false,
                24 * 3600 + 5,
                cx,
            );
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(ensures(&host), 1, "{:?}", host.0.lock().unwrap());
}

#[gpui::test]
fn a_running_instance_that_fails_to_look_up_backs_off_and_shows_the_attempt(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, ids, _gh, host) = world(cx, "Available", 1, &network, Ok(()));
    window
        .update(cx, |shell, _, cx| {
            // Lost at 0, looked at once, answer unknown: the next look is 2 s later.
            shell.auto_reconnect_lost(ids[0], "timed out", cx);
            let key = CloudRef::codespace(NAME);
            assert_eq!(
                shell.auto_reconnect_step(0, true, false, cx),
                vec![key.clone()]
            );
            shell.auto_reconnect_apply(&key, InstanceState::Unknown, false, 0, cx);
            assert!(shell.auto_reconnect_step(1, true, false, cx).is_empty());
            assert_eq!(
                shell.sessions[&ids[0]].read(cx).auto_reconnect_for_test(),
                Some(AutoReconnect::Waiting { attempt: 2 })
            );
            assert_eq!(shell.auto_reconnect_step(2, true, false, cx), vec![key]);
        })
        .unwrap();
    assert_eq!(ensures(&host), 0);
}

#[gpui::test]
fn a_user_stopped_instance_is_never_reconnected(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    // Even though gh says it is running (another tool woke it), the user's stop wins.
    let (window, ids, _gh, host) = world(cx, "Available", 2, &network, Ok(()));
    window
        .update(cx, |shell, _, _| {
            let store = shell.store.lock().unwrap();
            monocode_core::cloud_sessions::auto_reconnect::set_user_stopped(
                &store,
                &CloudRef::codespace(NAME),
            )
            .unwrap();
        })
        .unwrap();
    lose_links(window, &ids, cx);
    assert_eq!(ensures(&host), 0);
    window
        .update(cx, |shell, _, cx| {
            for id in &ids {
                let view = shell.sessions[id].read(cx);
                assert_eq!(view.auto_reconnect_for_test(), None);
                assert!(view.remote_connection_failed(), "the error stays");
            }
        })
        .unwrap();
}

#[gpui::test]
fn an_externally_stopped_instance_shows_the_stopped_banner_and_never_wakes(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, ids, gh, host) = world(cx, "Shutdown", 2, &network, Ok(()));
    lose_links(window, &ids, cx);
    assert_eq!(ensures(&host), 0);
    assert!(
        gh.calls
            .lock()
            .unwrap()
            .iter()
            .all(|call| !call.contains("codespace ssh") && !call.contains("codespace start")),
        "{:?}",
        gh.calls.lock().unwrap()
    );
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(shell.cloud_states[NAME], CloudState::Stopped);
            for id in &ids {
                let view = shell.sessions[id].read(cx);
                assert!(view.cloud_stopped_for_test());
                assert!(!view.remote_connection_failed());
                assert_eq!(view.auto_reconnect_for_test(), None);
            }
        })
        .unwrap();
}

#[gpui::test]
fn an_archived_session_is_never_reconnected(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, ids, _gh, host) = world(cx, "Available", 1, &network, Ok(()));
    window
        .update(cx, |shell, _, _| {
            shell.session_summaries.get_mut(&ids[0]).unwrap().archived = true;
        })
        .unwrap();
    lose_links(window, &ids, cx);
    assert_eq!(ensures(&host), 0);
    window
        .update(cx, |shell, _, _| {
            assert!(shell.auto_reconnect.entries_for_test().is_empty());
        })
        .unwrap();
}

#[gpui::test]
fn after_thirty_minutes_online_it_gives_up_and_the_error_stays(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, ids, _gh, host) = world(cx, "Available", 1, &network, Ok(()));
    window
        .update(cx, |shell, _, cx| {
            shell.auto_reconnect_lost(ids[0], "timed out", cx);
            let key = CloudRef::codespace(NAME);
            // The instance never answers: 30 minutes later the schedule is long over.
            let late = monocode_core::cloud_sessions::auto_reconnect::GIVE_UP_ONLINE_SECS;
            assert_eq!(
                shell.auto_reconnect_step(late, true, false, cx),
                vec![key.clone()]
            );
            shell.auto_reconnect_apply(&key, InstanceState::Unknown, false, late, cx);
            assert_eq!(
                shell.sessions[&ids[0]].read(cx).auto_reconnect_for_test(),
                None
            );
            // And it stays given up, whatever the network does.
            assert!(
                shell
                    .auto_reconnect_step(late + 5000, true, true, cx)
                    .is_empty()
            );
        })
        .unwrap();
    assert_eq!(ensures(&host), 0);
}

fn key() -> CloudRef {
    CloudRef::codespace(NAME)
}

#[gpui::test]
fn a_failed_reload_after_a_reconnect_keeps_the_backoff_and_the_cap(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    // The reconnect works but the reload right after it fails, every time.
    let (window, ids, _gh, host) = world(cx, "Available", 1, &network, Err("host down".into()));
    lose_links(window, &ids, cx);
    assert_eq!(ensures(&host), 1);
    // More ticks right away: the entry kept its schedule (next look in 2 s), so no new try.
    for _ in 0..3 {
        window
            .update(cx, |shell, _, cx| shell.auto_reconnect_tick(cx))
            .unwrap();
        cx.run_until_parked();
    }
    assert_eq!(ensures(&host), 1, "{:?}", host.0.lock().unwrap());
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(shell.auto_reconnect.entries_for_test().len(), 1);
            // Not due at 1 s, due at 2 s (the first backoff), not a fresh tracker.
            assert!(shell.auto_reconnect_step(1, true, false, cx).is_empty());
            assert_eq!(shell.auto_reconnect_step(2, true, false, cx), vec![key()]);
            shell.auto_reconnect_apply(&key(), InstanceState::Running, false, 2, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(ensures(&host), 2);
    // The cap measures from the first loss, not from the last resume.
    window
        .update(cx, |shell, _, cx| {
            let late = monocode_core::cloud_sessions::auto_reconnect::GIVE_UP_ONLINE_SECS;
            assert_eq!(
                shell.auto_reconnect_step(late, true, false, cx),
                vec![key()]
            );
            shell.auto_reconnect_apply(&key(), InstanceState::Running, false, late, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(ensures(&host), 2, "given up, no third try");
}

#[gpui::test]
fn an_instance_that_answers_again_ends_the_entry_even_a_given_up_one(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, ids, _gh, _host) = world(cx, "Available", 1, &network, Ok(()));
    window
        .update(cx, |shell, _, cx| {
            shell.auto_reconnect_lost(ids[0], "timed out", cx);
            let late = monocode_core::cloud_sessions::auto_reconnect::GIVE_UP_ONLINE_SECS;
            shell.auto_reconnect_step(0, true, false, cx);
            shell.auto_reconnect_apply(&key(), InstanceState::Unknown, false, late, cx);
            assert_eq!(shell.auto_reconnect.entries_for_test().len(), 1);
            // A successful refresh of the instance (the view's event) clears even GaveUp.
            shell.auto_reconnect_online(ids[0], cx);
            assert!(shell.auto_reconnect.entries_for_test().is_empty());
        })
        .unwrap();
}

#[gpui::test]
fn an_instance_the_app_is_stopping_deleting_or_archiving_is_never_reconnected(
    cx: &mut TestAppContext,
) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, ids, _gh, host) = world(cx, "Available", 1, &network, Ok(()));
    // The race: the look said Running, then the stop started before its answer was applied.
    window
        .update(cx, |shell, _, cx| {
            shell.auto_reconnect_lost(ids[0], "timed out", cx);
            assert_eq!(shell.auto_reconnect_step(0, true, false, cx), vec![key()]);
            shell.cloud_workspaces_busy.insert(NAME.to_owned());
            shell.auto_reconnect_apply(&key(), InstanceState::Running, false, 0, cx);
            assert!(shell.auto_reconnect.entries_for_test().is_empty());
            // A new loss while it is busy starts nothing, and nothing is shown.
            shell.auto_reconnect_lost(ids[0], "timed out", cx);
            assert!(shell.auto_reconnect.entries_for_test().is_empty());
            shell.cloud_workspaces_busy.remove(NAME);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(ensures(&host), 0);
    // The stop starts while an entry waits: the step drops it.
    window
        .update(cx, |shell, _, cx| {
            shell.auto_reconnect_lost(ids[0], "timed out", cx);
            assert_eq!(shell.auto_reconnect.entries_for_test().len(), 1);
            shell.auto_stop_running.insert(NAME.to_owned());
            assert!(shell.auto_reconnect_step(5, true, false, cx).is_empty());
            assert!(shell.auto_reconnect.entries_for_test().is_empty());
            shell.auto_stop_running.remove(NAME);
            shell.auto_reconnect_lost(ids[0], "timed out", cx);
            shell.archiving.insert(ids[0]);
            assert!(shell.auto_reconnect_step(5, true, false, cx).is_empty());
            assert!(shell.auto_reconnect.entries_for_test().is_empty());
        })
        .unwrap();
    assert_eq!(ensures(&host), 0);
}

#[gpui::test]
fn cancel_stops_the_auto_reconnect_of_that_instance(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, ids, _gh, host) = world(cx, "Available", 1, &network, Ok(()));
    window
        .update(cx, |shell, _, cx| {
            shell.auto_reconnect_lost(ids[0], "timed out", cx);
            shell.auto_reconnect_cancelled(ids[0], cx);
            assert_eq!(
                shell.sessions[&ids[0]].read(cx).auto_reconnect_for_test(),
                None
            );
            // However long it takes and whatever the network does, nothing is looked at.
            assert!(shell.auto_reconnect_step(100, true, true, cx).is_empty());
        })
        .unwrap();
    assert_eq!(ensures(&host), 0);
}

#[gpui::test]
fn the_status_line_goes_back_to_the_error_when_the_auto_reconnect_ends(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(false);
    let (window, ids, _gh, _host) = world(cx, "Available", 1, &network, Ok(()));
    lose_links(window, &ids, cx);
    window
        .update(cx, |shell, _, cx| {
            shell.auto_reconnect_lost(ids[0], "timed out", cx);
            let view = shell.sessions[&ids[0]].clone();
            view.update(cx, |view, cx| {
                view.set_auto_reconnect(Some(AutoReconnect::Waiting { attempt: 3 }), cx);
                assert_eq!(
                    view.status_for_test(),
                    "Reconnecting the codespace (attempt 3)"
                );
                view.set_auto_reconnect(None, cx);
                assert_eq!(view.status_for_test(), "connection reset by peer");
            });
        })
        .unwrap();
}

#[gpui::test]
fn a_reconnect_clears_the_user_stop_and_reloads_the_sibling_sessions(cx: &mut TestAppContext) {
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, ids, _gh, _host) = world(cx, "Available", 2, &network, Ok(()));
    window
        .update(cx, |shell, _, cx| {
            monocode_core::cloud_sessions::auto_reconnect::set_user_stopped(
                &shell.store.lock().unwrap(),
                &key(),
            )
            .unwrap();
            assert!(
                !shell.sessions[&ids[1]]
                    .read(cx)
                    .remote_debug()
                    .contains("online=true")
            );
            // The user's Resume of the first session connected the instance.
            shell.cloud_resumed(ids[0], cx);
            shell.auto_reconnect_resumed(ids[0], cx);
            assert!(
                !monocode_core::cloud_sessions::auto_reconnect::is_user_stopped(
                    &shell.store.lock().unwrap(),
                    &key()
                )
            );
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |shell, _, cx| {
            assert!(
                shell.sessions[&ids[1]]
                    .read(cx)
                    .remote_debug()
                    .contains("online=true")
            );
        })
        .unwrap();
}

#[gpui::test]
fn a_sandbox_that_stopped_after_the_look_is_shown_stopped_and_never_started(
    cx: &mut TestAppContext,
) {
    use crate::cloud_wake::fakes::{SANDBOX, install_with_sandbox, sandbox_session};
    let _serial = serial();
    let network = NetworkMonitor::fixed(true);
    let (window, _, _) = crate::shell::tests::window(cx);
    let (_gh, _host, sbx, ssh) = window
        .update(cx, |shell, _, _| {
            install_with_sandbox(shell.store.clone(), AUTH_OK, "Available", "stopped")
        })
        .unwrap();
    let id = window
        .update(cx, |shell, _, cx| {
            shell.cloud = monocode_core::mono::cloud_api::CloudApi::shared(&shell.store)
                .unwrap()
                .cloud()
                .clone();
            shell.auto_reconnect = cloud_reconnect::State::with_network(network.clone());
            shell.remote_refresh_stub = Some(Ok(()));
            let mut summary = sandbox_session(&shell.store, "/work/monocode");
            summary.has_messages = true;
            let id = summary.id;
            shell.session_summaries.insert(id, summary);
            shell.order.push(id);
            shell.cloud_marks.insert(
                id,
                CloudMark {
                    local_project: "/work/monocode".into(),
                    codespace: SANDBOX.into(),
                    kind: CloudBackendKind::DockerSandbox,
                },
            );
            shell.ensure_session(id, cx).expect("conversation");
            id
        })
        .unwrap();
    sbx.calls.lock().unwrap().clear();
    let cloud = CloudRef::sandbox(SANDBOX);
    window
        .update(cx, |shell, _, cx| {
            shell.sessions[&id].update(cx, |view, cx| {
                view.remote_connection_error("tunnel closed", cx)
            });
        })
        .unwrap();
    // The look says Running (it was, a moment ago); the connect-only attempt finds it stopped.
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(
                shell.auto_reconnect_step(0, true, false, cx),
                vec![cloud.clone()]
            );
            shell.auto_reconnect_apply(&cloud, InstanceState::Running, false, 0, cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
        .update(cx, |shell, _, cx| {
            let view = shell.sessions[&id].read(cx);
            assert!(view.cloud_stopped_for_test());
            assert!(!view.remote_connection_failed());
            assert_eq!(shell.cloud_states[&cloud.key()], CloudState::Stopped);
        })
        .unwrap();
    // Read-only sbx verbs only, and no ssh into it.
    let calls = sbx.calls.lock().unwrap().clone();
    assert!(
        calls.iter().all(|call| !call.contains("run")
            && !call.contains("start")
            && !call.contains("resume")),
        "{calls:?}"
    );
    assert_eq!(*ssh.0.lock().unwrap(), 0);
}
