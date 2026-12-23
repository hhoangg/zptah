//! The tray item and the Settings switch are one preference: the tray only
//! asks for the flipped value, and the shell stores it where Settings reads it.
use super::*;
use crate::settings::Section;
use gpui::{TestAppContext, VisualTestContext};

fn dock_on(window: gpui::WindowHandle<Shell>, cx: &mut VisualTestContext) -> (bool, bool, bool) {
    window
        .update(cx, |shell, _, cx| {
            let settings = shell
                .settings
                .as_ref()
                .unwrap()
                .read(cx)
                .preferences()
                .dock
                .agent_dock;
            let monos = shell.mono_manager().read(cx).dock_prefs().agent_dock;
            (shell.workspace.preferences.dock.agent_dock, settings, monos)
        })
        .unwrap()
}

#[gpui::test]
fn the_tray_toggle_updates_the_preference_settings_reads(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (window, _, _) = super::tests::window(cx);
    window
        .update(cx, |shell, w, cx| {
            shell.open_settings(Section::Monos, w, cx)
        })
        .unwrap();
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    assert_eq!(dock_on(window, visual), (false, false, false));

    let tray = |visual: &mut VisualTestContext| {
        window
            .update(visual, |shell, _, cx| {
                shell
                    .mono_manager()
                    .update(cx, |m, cx| m.toggle_agent_dock(cx));
            })
            .unwrap();
        visual.run_until_parked();
    };
    tray(visual);
    assert_eq!(
        dock_on(window, visual),
        (true, true, true),
        "the tray turned the dock on for the workspace, Settings and Monos"
    );
    tray(visual);
    assert_eq!(dock_on(window, visual), (false, false, false));
}

#[gpui::test]
fn reset_position_clears_the_offset_of_the_display_the_dock_is_on(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (window, _, _) = super::tests::window(cx);
    window
        .update(cx, |shell, w, cx| {
            shell.open_settings(Section::Monos, w, cx)
        })
        .unwrap();
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    // The Agent Dock card closes the Monos page: a tall window shows it without scrolling.
    visual.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(4000.)));
    visual.run_until_parked();
    let (_, displays) = visual.update(|_, cx| crate::agent_dock::display_infos(cx));
    assert!(!displays.is_empty(), "the test platform has a display");
    window
        .update(visual, |shell, _, _| {
            shell
                .workspace
                .preferences
                .dock
                .save_offset(&displays, &displays[0], 0.2);
            assert_eq!(
                shell
                    .workspace
                    .preferences
                    .dock
                    .offset_for(&displays, &displays[0]),
                0.2
            );
        })
        .unwrap();
    let button = visual.debug_bounds("settings-agent-dock-reset").unwrap();
    visual.simulate_click(button.center(), Default::default());
    visual.run_until_parked();
    window
        .update(visual, |shell, _, _| {
            assert_eq!(
                shell
                    .workspace
                    .preferences
                    .dock
                    .offset_for(&displays, &displays[0]),
                0.5
            );
        })
        .unwrap();
}
