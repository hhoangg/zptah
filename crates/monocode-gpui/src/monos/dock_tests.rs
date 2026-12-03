//! The Agent Dock controller against a real `Monos`: the failed seeding and the
//! window lifecycle. No sleeps: everything advances through `run_until_parked`.
use super::chief_tests::{World, world};
use super::*;
use crate::agent_dock::AgentDock;
use crate::agent_dock::model::SeatId;
use crate::agent_dock::settings::DockPrefs;
use crate::agent_dock::status::{Badge, DockState};
use gpui::TestAppContext;

fn on() -> DockPrefs {
    DockPrefs {
        agent_dock: true,
        ..DockPrefs::default()
    }
}

fn start(w: &World, prefs: DockPrefs, cx: &mut TestAppContext) -> Entity<AgentDock> {
    w.manager.update(cx, |m, _| m.prefs.dock = prefs);
    let monos = w.manager.clone();
    let dock = cx.update(|cx| cx.new(|cx| AgentDock::new(&monos, cx)));
    // The preference stores it too; opening a panel clears the failed dot through it.
    w.manager.update(cx, |m, _| m.dock = Some(dock.clone()));
    cx.run_until_parked();
    dock
}

fn mono_seat(dock: &Entity<AgentDock>, id: &str, cx: &mut TestAppContext) -> (DockState, Badge) {
    cx.update(|cx| {
        let seat = dock
            .read(cx)
            .presentation()
            .seats
            .iter()
            .find(|s| s.id == SeatId::Mono(id.into()))
            .cloned()
            .expect("the seat exists");
        (seat.state, seat.badge)
    })
}

#[gpui::test]
fn a_report_that_failed_before_the_dock_started_shows_the_red_dot(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let id = w.mono.clone();
    w.manager
        .update(cx, |m, _| m.failed_reports.insert(id.clone()));
    let dock = start(&w, on(), cx);
    assert_eq!(
        mono_seat(&dock, &id, cx),
        (DockState::Failed, Badge::RedDot),
        "the controller seeded the report counter to 1"
    );
}

#[gpui::test]
fn opening_the_seat_clears_the_dot_and_a_new_failure_brings_it_back(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let id = w.mono.clone();
    w.manager
        .update(cx, |m, _| m.failed_reports.insert(id.clone()));
    let dock = start(&w, on(), cx);
    dock.update(cx, |d, cx| {
        d.act(
            crate::agent_dock::view::DockAction::OpenPanel(SeatId::Mono(id.clone())),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(mono_seat(&dock, &id, cx).0, DockState::Idle);
    // The report posts, then another one fails.
    w.manager.update(cx, |m, cx| {
        m.failed_reports.clear();
        cx.notify();
    });
    cx.run_until_parked();
    w.manager.update(cx, |m, cx| {
        m.failed_reports.insert(id.clone());
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(
        mono_seat(&dock, &id, cx),
        (DockState::Failed, Badge::RedDot)
    );
}

#[gpui::test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the dock window layer exists on macOS only"
)]
fn the_dock_window_follows_the_preference_and_leaves_the_pulse_exclusion(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let dock = start(&w, on(), cx);
    let handle = dock.read_with(cx, |d, _| d.window()).expect("a window");
    let id = handle.window_id();
    assert!(cx.update(|cx| crate::pulse::is_excluded(id, cx)));
    // Chief and the Mono: two seats.
    assert_eq!(dock.read_with(cx, |d, _| d.presentation().seats.len()), 2);
    w.manager.update(cx, |m, cx| {
        m.prefs.dock = DockPrefs::default();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(dock.read_with(cx, |d, _| d.window()).is_none());
    assert!(!cx.update(|cx| crate::pulse::is_excluded(id, cx)));
}

#[gpui::test]
fn no_seats_and_no_dock_when_the_monos_are_off(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let dock = start(&w, on(), cx);
    w.manager.update(cx, |m, cx| {
        m.prefs.monos = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(dock.read_with(cx, |d, _| d.presentation().is_empty()));
    assert!(dock.read_with(cx, |d, _| d.window()).is_none());
}

#[gpui::test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the dock window layer exists on macOS only"
)]
fn clicking_a_seat_keeps_the_one_dock_window(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let dock = start(&w, on(), cx);
    let handle = dock.read_with(cx, |d, _| d.window()).expect("a window");
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), cx);
    visual.run_until_parked();
    let selector: &'static str = Box::leak(format!("dock-seat-{}", w.mono).into_boxed_str());
    let seat = visual.debug_bounds(selector).expect("the seat is drawn");
    visual.simulate_click(seat.center(), Default::default());
    visual.run_until_parked();
    let after = dock.read_with(cx, |d, _| d.window()).expect("a window");
    assert_eq!(after.window_id(), handle.window_id(), "no second window");
    assert!(cx.update(|cx| crate::pulse::is_excluded(handle.window_id(), cx)));
}

#[gpui::test]
fn the_acknowledgment_works_while_no_window_is_open(cx: &mut TestAppContext) {
    // With the dock off no window exists on any platform; closing it must not
    // forget the snapshot the acknowledgment reads.
    let w = world(cx, "codex");
    let id = w.mono.clone();
    w.manager
        .update(cx, |m, _| m.failed_reports.insert(id.clone()));
    let dock = start(&w, DockPrefs::default(), cx);
    assert_eq!(mono_seat(&dock, &id, cx).0, DockState::Failed);
    dock.update(cx, |d, cx| {
        d.act(
            crate::agent_dock::view::DockAction::OpenPanel(SeatId::Mono(id.clone())),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(mono_seat(&dock, &id, cx).0, DockState::Idle);
}

#[gpui::test]
fn a_dock_started_by_the_preference_follows_the_main_window_display(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let main = gpui::DisplayId::new(7);
    // Inside one update, so no render can bind the window and set it again.
    let seen = w.manager.update(cx, |m, cx| {
        m.set_dock_main_display_for_test(Some(main));
        let mut prefs = m.prefs.clone();
        prefs.dock.agent_dock = true;
        m.set_preferences(prefs, cx);
        let dock = m
            .dock
            .clone()
            .expect("the preference started the controller");
        dock.read(cx).main_display()
    });
    assert_eq!(seen, Some(main));
}
