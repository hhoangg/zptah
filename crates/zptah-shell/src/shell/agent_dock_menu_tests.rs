//! What the dock's right-click menu does in the app (spec 10.6, D3): each item
//! reaches the shell, which owns the preference, Settings and the main window.
use crate::agent_dock::AgentDock;
use crate::agent_dock::model::SeatId;
use crate::agent_dock::view::DockAction;
use crate::monos::tests::{Setup, setup};
use crate::settings::Section;
use gpui::{Entity, TestAppContext};

fn dock_preference(s: &Setup, cx: &mut TestAppContext) -> bool {
    s.window
        .update(cx, |shell, _, _| {
            shell.workspace.preferences.dock.agent_dock
        })
        .unwrap()
}

/// Turns the dock on the way the tray does, and returns its controller.
fn start_dock(s: &Setup, cx: &mut TestAppContext) -> Entity<AgentDock> {
    s.manager.update(cx, |m, cx| m.toggle_agent_dock(cx));
    cx.run_until_parked();
    assert!(dock_preference(s, cx), "the tray turned the dock on");
    s.manager
        .read_with(cx, |m, _| m.dock_for_test())
        .expect("the preference started the dock")
}

fn act(dock: &Entity<AgentDock>, action: DockAction, cx: &mut TestAppContext) {
    dock.update(cx, |dock, cx| dock.act(action, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn hide_dock_turns_the_preference_off_and_stops_the_dock(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let s = setup(cx);
    let dock = start_dock(&s, cx);
    act(&dock, DockAction::HideDock, cx);
    assert!(
        !dock_preference(&s, cx),
        "the preference is stored off, so it stays hidden after a relaunch"
    );
    assert!(s.manager.read_with(cx, |m, _| m.dock_for_test()).is_none());
    assert!(!s.manager.read_with(cx, |m, _| m.dock_prefs().agent_dock));
}

#[gpui::test]
fn dock_settings_opens_settings_at_the_dock_page(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let s = setup(cx);
    let dock = start_dock(&s, cx);
    s.window
        .update(cx, |shell, w, cx| {
            shell.open_settings(Section::General, w, cx)
        })
        .unwrap();
    cx.run_until_parked();
    act(&dock, DockAction::OpenDockSettings, cx);
    let section = s
        .window
        .update(cx, |shell, _, cx| {
            shell.settings.as_ref().map(|view| view.read(cx).section)
        })
        .unwrap();
    assert_eq!(section, Some(Section::AgentDock));
    assert!(
        dock_preference(&s, cx),
        "opening Settings keeps the dock on"
    );
}

#[gpui::test]
fn dock_settings_opens_settings_when_they_were_closed(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let s = setup(cx);
    let dock = start_dock(&s, cx);
    act(&dock, DockAction::OpenDockSettings, cx);
    let section = s
        .window
        .update(cx, |shell, _, cx| {
            shell.settings.as_ref().map(|view| view.read(cx).section)
        })
        .unwrap();
    assert_eq!(section, Some(Section::AgentDock));
}

#[gpui::test]
fn open_in_main_window_shows_that_mono_there_and_closes_its_dock_panel(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let s = setup(cx);
    let dock = start_dock(&s, cx);
    s.manager.update(cx, |m, cx| m.close(cx));
    cx.run_until_parked();
    assert_eq!(s.manager.read_with(cx, |m, _| m.active.clone()), None);
    // The panel of the seat is open (no place yet, so it opens at the top right).
    act(&dock, DockAction::OpenPanel(SeatId::Mono(s.id.clone())), cx);
    assert_eq!(
        s.manager.read_with(cx, |m, cx| m.dock_panel_shown(cx)),
        Some(s.id.clone())
    );
    act(
        &dock,
        DockAction::OpenMainWindow(Some(SeatId::Mono(s.id.clone()))),
        cx,
    );
    assert_eq!(
        s.manager.read_with(cx, |m, _| m.active.clone()),
        Some(s.id.clone()),
        "the main window shows the Mono"
    );
    assert_eq!(
        s.manager.read_with(cx, |m, cx| m.dock_panel_shown(cx)),
        None,
        "a chat is shown in one place at a time"
    );
}

#[gpui::test]
fn open_in_main_window_without_a_seat_changes_nothing_else(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let s = setup(cx);
    let dock = start_dock(&s, cx);
    s.manager.update(cx, |m, cx| m.close(cx));
    cx.run_until_parked();
    act(&dock, DockAction::OpenMainWindow(None), cx);
    assert_eq!(s.manager.read_with(cx, |m, _| m.active.clone()), None);
    assert!(dock_preference(&s, cx));
}
