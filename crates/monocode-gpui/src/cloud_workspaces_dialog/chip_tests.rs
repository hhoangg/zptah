//! The cloud status chip's tests. They sit with the Cloud workspaces dialog because they use its
//! fake `gh` and `sbx` fixtures (a higher layer), and are declared from `usage_footer::cloud_chip`
//! with `#[path]` so the test names stay `usage_footer::cloud_chip::tests::...`.
use super::*;
use crate::cloud_workspaces_dialog::tests::{self as fixtures, World};
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use monocode_core::cloud_sessions::{
    CloudBackendKind,
    footer_status::{Concern, FooterEntry},
    workspaces::WorkspaceState,
};
use serde_json::json;
use std::sync::{Arc, Mutex};

// --------------------------------------------------------------- pure text

fn entry(name: &str, state: WorkspaceState, concern: Option<Concern>) -> FooterEntry {
    FooterEntry {
        name: name.into(),
        backend: CloudBackendKind::Codespaces,
        state,
        concern,
    }
}

#[test]
fn the_label_counts_and_the_tooltip_names_each_workspace_with_the_worrying_ones_first() {
    let status = FooterStatus {
        running: 2,
        entries: vec![
            entry("fake-fine", WorkspaceState::Running, None),
            entry("fake-lost", WorkspaceState::Running, Some(Concern::Orphan)),
        ],
        ..FooterStatus::default()
    };
    assert_eq!(label(&status), "2 running");
    let tip = tip_text(&status);
    let lines: Vec<_> = tip.lines().collect();
    assert_eq!(lines[0], "Cloud workspaces: 2 running");
    assert_eq!(
        lines[1],
        "Codespace \u{b7} fake-lost \u{b7} Running \u{2014} no session uses it"
    );
    assert_eq!(lines[2], "Codespace \u{b7} fake-fine \u{b7} Running");
    assert_eq!(lines[3], "Click to manage");
}

#[test]
fn a_long_list_is_cut_after_a_few_names() {
    let entries: Vec<_> = (0..8)
        .map(|i| entry(&format!("fake-{i}"), WorkspaceState::Running, None))
        .collect();
    let status = FooterStatus {
        running: 8,
        entries,
        ..FooterStatus::default()
    };
    let tip = tip_text(&status);
    assert_eq!(tip.lines().count(), 1 + TIP_ENTRIES + 1 + 1, "{tip}");
    assert!(tip.contains("and 3 more"), "{tip}");
    assert!(!tip.contains("fake-7"));
}

// ------------------------------------------------------------ with a window

/// Everything of the fixture world that is up has a session and is young: nothing to warn
/// about (the world's hibernating, unused sandbox is removed).
fn quiet(w: &World) {
    w.sbx.boxes.lock().unwrap().retain(|b| b.id == "sbx_001a");
}

fn chip_env(w: &World) -> Env {
    Env {
        api: Some(w.api.clone()),
        store: w.store.clone(),
    }
}

fn open_chip(w: &World, cx: &mut TestAppContext, active: bool) -> WindowHandle<CloudChip> {
    cx.update(super::super::bind);
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| cx.new(CloudChip::new))
            .unwrap()
    });
    let (env, project) = (chip_env(w), w.checkout.path());
    window
        .update(cx, |chip, _, cx| {
            chip.set_env(env, cx);
            chip.set_project(project, cx);
            chip.set_window_active(active, cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
}

/// Asks again as the stop and delete paths do: the service forgets its cached overview.
fn reread(window: &WindowHandle<CloudChip>, w: &World, cx: &mut TestAppContext) {
    w.api.cloud().forget_workspace_views();
    window.update(cx, |chip, _, cx| chip.changed(cx)).unwrap();
    cx.run_until_parked();
}

fn status_of(window: &WindowHandle<CloudChip>, cx: &mut TestAppContext) -> FooterStatus {
    window
        .read_with(cx, |chip, _| chip.status().clone())
        .unwrap()
}

fn set_codespaces(w: &World, list: serde_json::Value) {
    *w.gh.list.lock().unwrap() = list.to_string();
}

fn codespace(state: &str, hours: f64) -> serde_json::Value {
    fixtures::codespace(
        fixtures::USED,
        "basicLinux32gb",
        state,
        fixtures::hours_ago(hours),
    )
}

fn listed(w: &World) -> usize {
    w.gh.count("codespace list")
}

#[gpui::test]
fn it_counts_what_runs_and_keeps_what_has_stopped(cx: &mut TestAppContext) {
    let w = fixtures::world();
    quiet(&w);
    let window = open_chip(&w, cx, true);
    let status = status_of(&window, cx);
    assert_eq!(status.running, 2, "{status:?}");
    assert_eq!(label(&status), "2 running, 1 stopped");
    window
        .read_with(cx, |chip, _| assert!(chip.visible() && !chip.warns()))
        .unwrap();

    // Everything stops: what is left is listed as stopped and the chip stays.
    set_codespaces(&w, json!([codespace("Shutdown", 3.)]));
    w.sbx.boxes.lock().unwrap().clear();
    reread(&window, &w, cx);
    let status = status_of(&window, cx);
    assert_eq!((status.running, status.stopped), (0, 1), "{status:?}");
    assert_eq!(label(&status), "1 stopped");
    window
        .read_with(cx, |chip, _| assert!(chip.visible() && !chip.warns()))
        .unwrap();

    // A starting workspace counts as running.
    set_codespaces(&w, json!([codespace("Starting", 0.1)]));
    reread(&window, &w, cx);
    assert_eq!(status_of(&window, cx).running, 1);
}

#[gpui::test]
fn it_warns_for_an_orphan_a_failure_and_a_workspace_up_for_hours(cx: &mut TestAppContext) {
    // The world's unused sandbox belongs to this app and no session uses it. It is on its way
    // down (hibernating): that is neutral, so nothing warns yet.
    let w = fixtures::world();
    let window = open_chip(&w, cx, true);
    let status = status_of(&window, cx);
    assert!(status.visible() && !status.warns(), "{status:?}");
    assert_eq!(status.stopping, 1);
    // Once it is running again, with nobody using it, it is the orphan the chip warns about.
    w.sbx.boxes.lock().unwrap()[1].state = "running".into();
    reread(&window, &w, cx);
    let status = status_of(&window, cx);
    assert!(status.visible() && status.warns(), "{status:?}");
    assert_eq!(
        status.entries.iter().find_map(|e| e.concern),
        Some(Concern::Orphan)
    );
    assert!(tip_text(&status).contains("no session uses it"));

    // Without it nothing is abnormal.
    quiet(&w);
    reread(&window, &w, cx);
    window
        .read_with(cx, |chip, _| assert!(!chip.warns()))
        .unwrap();

    // A failed workspace next to running ones.
    let failed = fixtures::codespace(
        fixtures::LOST,
        "basicLinux32gb",
        "Failed",
        fixtures::hours_ago(1.),
    );
    set_codespaces(&w, json!([codespace("Available", 1.), failed]));
    reread(&window, &w, cx);
    let status = status_of(&window, cx);
    assert!(status.warns() && status.running == 2, "{status:?}");
    assert!(
        status
            .entries
            .iter()
            .any(|e| e.concern == Some(Concern::Failed))
    );

    // Up for longer than the threshold with no session working on it.
    set_codespaces(&w, json!([codespace("Available", 7.)]));
    w.sbx.boxes.lock().unwrap().clear();
    reread(&window, &w, cx);
    let status = status_of(&window, cx);
    assert_eq!(status.entries[0].concern, Some(Concern::LongRunning));

    // Younger than the threshold: no warning.
    set_codespaces(&w, json!([codespace("Available", 5.)]));
    reread(&window, &w, cx);
    let status = status_of(&window, cx);
    assert!(status.visible() && !status.warns(), "{status:?}");
}

/// The chip shows while the project has a workspace in any state, and only then.
#[gpui::test]
fn the_chip_shows_for_any_workspace_and_hides_when_there_is_none(cx: &mut TestAppContext) {
    let w = fixtures::world();
    quiet(&w);
    let window = open_chip(&w, cx, true);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.refresh().unwrap();
    visual.run_until_parked();
    let at = visual.debug_bounds("cloud-status-chip").expect("the chip");
    assert!(at.size.width > gpui::px(20.), "{at:?}");
    assert_eq!(label(&status_of(&window, cx)), "2 running, 1 stopped");

    // Only a stopped workspace: the chip stays, in its normal style, and opens the drawer.
    w.sbx.boxes.lock().unwrap().clear();
    set_codespaces(&w, json!([codespace("Shutdown", 3.)]));
    reread(&window, &w, cx);
    visual.refresh().unwrap();
    let status = status_of(&window, cx);
    assert!(status.visible() && !status.warns(), "{status:?}");
    assert_eq!(label(&status), "1 stopped");
    assert!(tip_text(&status).starts_with("Cloud workspaces: 1 stopped\n"));
    assert!(
        tip_text(&status).contains("Stopped"),
        "{}",
        tip_text(&status)
    );
    window
        .read_with(&visual, |chip, _| assert!(chip.visible() && !chip.warns()))
        .unwrap();
    assert!(visual.debug_bounds("cloud-status-chip").is_some());
    let seen = Arc::new(Mutex::new(0usize));
    let log = seen.clone();
    let entity = window.entity(&visual).unwrap();
    visual.update(|_, cx| {
        cx.subscribe(&entity, move |_, _: &Event, _| *log.lock().unwrap() += 1)
            .detach();
    });
    let center = visual.debug_bounds("cloud-status-chip").unwrap().center();
    visual.simulate_click(center, Default::default());
    visual.run_until_parked();
    assert_eq!(
        *seen.lock().unwrap(),
        1,
        "the stopped chip opens the drawer"
    );

    // A failed workspace shows too, and warns.
    let failed = fixtures::codespace(
        fixtures::LOST,
        "basicLinux32gb",
        "Failed",
        fixtures::hours_ago(1.),
    );
    set_codespaces(&w, json!([failed]));
    reread(&window, &w, cx);
    visual.refresh().unwrap();
    let status = status_of(&window, cx);
    assert_eq!(label(&status), "1 failed");
    assert!(status.warns());
    assert!(visual.debug_bounds("cloud-status-chip").is_some());

    // No workspace at all: the chip is gone and takes no room.
    set_codespaces(&w, json!([]));
    reread(&window, &w, cx);
    visual.refresh().unwrap();
    assert!(!status_of(&window, cx).visible());
    window
        .read_with(&visual, |chip, _| assert!(!chip.visible()))
        .unwrap();
    assert!(visual.debug_bounds("cloud-status-chip").is_none());
}

/// A remote folder never has the chip, whatever the store says.
#[gpui::test]
fn a_remote_project_has_no_chip(cx: &mut TestAppContext) {
    let w = fixtures::world();
    let window = open_chip(&w, cx, true);
    assert!(window.read_with(cx, |chip, _| chip.visible()).unwrap());
    window
        .update(cx, |chip, _, cx| {
            chip.set_project("remote://host/work/monocode".into(), cx)
        })
        .unwrap();
    cx.run_until_parked();
    assert!(!window.read_with(cx, |chip, _| chip.visible()).unwrap());
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("cloud-status-chip").is_none());
}

#[gpui::test]
fn a_click_or_enter_or_space_opens_the_drawer_of_the_project(cx: &mut TestAppContext) {
    let w = fixtures::world();
    quiet(&w);
    let window = open_chip(&w, cx, true);
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    let chip = window.entity(cx).unwrap();
    cx.update(|cx| {
        cx.subscribe(&chip, move |_, event: &Event, _| match event {
            Event::Open { project, .. } => log.lock().unwrap().push(project.clone()),
        })
        .detach();
    });
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.refresh().unwrap();
    visual.run_until_parked();
    let at = visual
        .debug_bounds("cloud-status-chip")
        .expect("the chip")
        .center();
    visual.simulate_click(at, Default::default());
    visual.run_until_parked();
    assert_eq!(*seen.lock().unwrap(), [w.checkout.path()]);

    // Keyboard: the chip takes focus like the usage chip and both keys activate it.
    window
        .update(&mut visual, |chip, window, cx| {
            window.focus(chip.focus(), cx)
        })
        .unwrap();
    visual.simulate_keystrokes("enter");
    visual.simulate_keystrokes("space");
    visual.run_until_parked();
    assert_eq!(seen.lock().unwrap().len(), 3, "{:?}", seen.lock().unwrap());
}

#[gpui::test]
fn nothing_is_asked_while_the_window_is_not_active(cx: &mut TestAppContext) {
    let w = fixtures::world();
    quiet(&w);
    let window = open_chip(&w, cx, false);
    // Minutes pass in the background: the timer ticks, nobody calls gh or sbx.
    cx.executor().advance_clock(REFRESH_EVERY * 5);
    cx.run_until_parked();
    assert_eq!(listed(&w), 0);
    assert!(w.sbx.verbs().is_empty());
    assert!(!status_of(&window, cx).visible());

    // The window comes back: it reads once, at once.
    window
        .update(cx, |chip, _, cx| chip.set_window_active(true, cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(listed(&w), 1);
    assert!(status_of(&window, cx).visible());

    // Losing and regaining focus within the minute does not ask again.
    for active in [false, true] {
        w.api.cloud().forget_workspace_views();
        window
            .update(cx, |chip, _, cx| chip.set_window_active(active, cx))
            .unwrap();
        cx.run_until_parked();
    }
    assert_eq!(listed(&w), 1, "at most one ask per minute");

    // The next minute asks again (the cache is forgotten, so it is a real read)...
    w.api.cloud().forget_workspace_views();
    cx.executor().advance_clock(REFRESH_EVERY);
    cx.run_until_parked();
    assert_eq!(listed(&w), 2);

    // ...but not while unfocused.
    window
        .update(cx, |chip, _, cx| chip.set_window_active(false, cx))
        .unwrap();
    w.api.cloud().forget_workspace_views();
    cx.executor().advance_clock(REFRESH_EVERY * 3);
    cx.run_until_parked();
    assert_eq!(listed(&w), 2);
}

#[gpui::test]
fn a_failing_gh_and_sbx_hide_the_chip_and_say_nothing(cx: &mut TestAppContext) {
    let w = fixtures::world();
    *w.gh.auth.lock().unwrap() = Err("gh is not installed".into());
    *w.sbx.ls_reply.lock().unwrap() = Some(Err("sbx is not installed".into()));
    let window = open_chip(&w, cx, true);
    let status = status_of(&window, cx);
    assert!(!status.visible() && !status.warns(), "{status:?}");
    assert!(status.entries.is_empty());
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.refresh().unwrap();
    // Nothing could be listed: no chip, and no error text.
    assert!(visual.debug_bounds("cloud-status-chip").is_none());
    assert_eq!(label(&status), "");
}

#[gpui::test]
fn a_project_that_does_not_use_cloud_never_starts_gh_or_sbx(cx: &mut TestAppContext) {
    // A checkout with a GitHub origin, but no cloud session and no saved cloud settings.
    let store = fixtures::memory_store();
    let plain = fixtures::Checkout::new();
    let gh = fixtures::Gh::new(json!([]));
    let sbx = fixtures::Sbx::new(vec![]);
    let api = fixtures::api(&store, &gh, &sbx);
    cx.update(super::super::bind);
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| cx.new(CloudChip::new))
            .unwrap()
    });
    let env = Env {
        api: Some(api),
        store: store.clone(),
    };
    let project = plain.path();
    window
        .update(cx, |chip, _, cx| {
            chip.set_env(env, cx);
            chip.set_project(project, cx);
            chip.set_window_active(true, cx);
        })
        .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(REFRESH_EVERY * 3);
    cx.run_until_parked();
    assert!(gh.calls.lock().unwrap().is_empty());
    assert!(sbx.calls.lock().unwrap().is_empty());
    assert!(!status_of(&window, cx).visible());
}

#[gpui::test]
fn without_a_service_in_a_test_the_chip_asks_nobody(cx: &mut TestAppContext) {
    let store = fixtures::memory_store();
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| cx.new(CloudChip::new))
            .unwrap()
    });
    window
        .update(cx, |chip, _, cx| {
            chip.set_env(Env::system(store), cx);
            chip.set_project("/work/fake".into(), cx);
            chip.set_window_active(true, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert!(!status_of(&window, cx).visible());
}
// ------------------------------------------------------------------ stopping

#[test]
fn the_label_counts_what_stops_alone_or_next_to_what_runs() {
    let stopping = |running, stopping| FooterStatus {
        running,
        stopping,
        entries: vec![],
        ..FooterStatus::default()
    };
    assert_eq!(label(&stopping(2, 0)), "2 running");
    assert_eq!(label(&stopping(0, 1)), "1 stopping");
    assert_eq!(label(&stopping(2, 1)), "2 running, 1 stopping");
    let at_rest = FooterStatus {
        stopped: 1,
        failed: 2,
        ..stopping(0, 0)
    };
    assert_eq!(label(&at_rest), "1 stopped, 2 failed");
    let going = FooterStatus {
        deleting: 1,
        unknown: 1,
        ..stopping(1, 0)
    };
    assert_eq!(label(&going), "1 running, 1 deleting, 1 unknown");
    assert_eq!(label(&FooterStatus::default()), "");
}

#[gpui::test]
fn it_stays_while_a_sandbox_stops_neutral_and_after_it_has_stopped(cx: &mut TestAppContext) {
    let w = fixtures::world();
    quiet(&w);
    set_codespaces(&w, json!([]));
    let window = open_chip(&w, cx, true);
    assert_eq!(label(&status_of(&window, cx)), "1 running");

    // The user presses Stop on the sandbox. The listing says stopping: the chip stays.
    w.api
        .stop_instance(
            &fixtures::target(monocode_core::cloud_sessions::CloudRef::sandbox(
                fixtures::SBX_USED,
            )),
            &|_: &monocode_core::cloud_sessions::CloudRef| false,
        )
        .unwrap();
    reread(&window, &w, cx);
    let status = status_of(&window, cx);
    assert_eq!((status.running, status.stopping), (0, 1), "{status:?}");
    assert_eq!(label(&status), "1 stopping");
    window
        .read_with(cx, |chip, _| assert!(chip.visible() && !chip.warns()))
        .unwrap();
    assert!(
        tip_text(&status).contains("Stopping"),
        "{}",
        tip_text(&status)
    );
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("cloud-status-chip").is_some());

    // Once it has stopped it shows as stopped; the chip stays.
    w.sbx.boxes.lock().unwrap()[0].state = "stopped".into();
    reread(&window, &w, cx);
    assert_eq!(label(&status_of(&window, cx)), "1 stopped");
    window
        .read_with(cx, |chip, _| assert!(chip.visible() && !chip.warns()))
        .unwrap();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("cloud-status-chip").is_some());
}

#[gpui::test]
fn a_stop_that_has_taken_more_than_fifteen_minutes_turns_the_chip_to_the_warning(
    cx: &mut TestAppContext,
) {
    let w = fixtures::world();
    let window = open_chip(&w, cx, true);
    let stuck = FooterStatus {
        running: 0,
        stopping: 1,
        entries: vec![entry(
            "fake-box",
            WorkspaceState::Stopping,
            Some(Concern::StuckStopping),
        )],
        ..FooterStatus::default()
    };
    let calm = FooterStatus {
        entries: vec![entry("fake-box", WorkspaceState::Stopping, None)],
        ..stuck.clone()
    };
    window
        .update(cx, |chip, _, cx| {
            chip.status = calm.clone();
            cx.notify();
        })
        .unwrap();
    window
        .read_with(cx, |chip, _| assert!(chip.visible() && !chip.warns()))
        .unwrap();
    window
        .update(cx, |chip, _, cx| {
            chip.status = stuck.clone();
            cx.notify();
        })
        .unwrap();
    window
        .read_with(cx, |chip, _| assert!(chip.visible() && chip.warns()))
        .unwrap();
    let tip = tip_text(&stuck);
    assert!(
        tip.contains("Stopping") && tip.contains("still stopping after more than 15 minutes"),
        "{tip}"
    );
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("cloud-status-chip").is_some());
}
