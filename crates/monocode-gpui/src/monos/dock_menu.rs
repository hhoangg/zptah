//! What the dock's right-click menu does in the app (spec 10.6, D3). The dock
//! controller calls these from outside any `Monos` update; each one only asks:
//! the shell owns the preference, Settings and the main window.
use super::*;

/// "Dock settings": the shell opens Settings > Agent Dock.
pub(crate) struct ShowDockSettings;
impl EventEmitter<ShowDockSettings> for Monos {}

/// Brings zptah and `window` to the front. The dock never activates the app,
/// so another app may be frontmost. Activation is not observable in Linux tests.
pub(crate) fn bring_app_forward(window: &mut Window, cx: &mut App) {
    cx.activate(true);
    window.activate_window();
}

impl Monos {
    /// "Hide dock": asks for `agent_dock = false`. The shell stores it where
    /// Settings and the tray read it, so the dock stays hidden after relaunch.
    pub(crate) fn hide_agent_dock(&mut self, cx: &mut Context<Self>) {
        cx.emit(AgentDockToggled(false));
    }

    pub(crate) fn open_dock_settings(&mut self, cx: &mut Context<Self>) {
        cx.emit(ShowDockSettings);
    }

    /// "Open in main window": brings the main window forward and, for a seat,
    /// shows that Mono (or the Chief) in it. The caller hides the dock's panel
    /// first, because a chat is shown in one place at a time.
    pub(crate) fn open_in_main_window(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        let Some(handle) = self.parent_window else {
            return;
        };
        let weak = cx.weak_entity();
        let app: &mut App = cx;
        app.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                bring_app_forward(window, cx);
                if let Some(id) = id {
                    let _ = weak.update(cx, |this, cx| this.open(&id, window, cx));
                }
            });
        });
    }

    /// The dock controller, when the preference started it.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn dock_for_test(&self) -> Option<Entity<crate::agent_dock::AgentDock>> {
        self.dock.clone()
    }
}
