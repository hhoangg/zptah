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
            shell.open_settings(Section::AgentDock, w, cx)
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
