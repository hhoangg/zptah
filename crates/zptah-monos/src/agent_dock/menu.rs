//! The right-click menu of the dock (spec 10.6, D3): a native `NSMenu` shown
//! by the platform layer, and what each item does.
use super::AgentDock;
use super::model::SeatId;
pub use super::platform::{DockMenuItem, platform};
use super::strings;
use super::view::DockAction;
use gpui::{Context, Pixels, Point};

pub(crate) const ID_OPEN_MAIN_WINDOW: &str = "open-main-window";
pub(crate) const ID_HIDE_DOCK: &str = "hide-dock";
pub(crate) const ID_DOCK_SETTINGS: &str = "dock-settings";

/// The menu, in order: "Open in main window", "Hide dock", "Dock settings".
pub(crate) fn menu_items() -> [DockMenuItem; 3] {
    [
        DockMenuItem {
            id: ID_OPEN_MAIN_WINDOW,
            title: strings::MENU_OPEN_MAIN_WINDOW,
        },
        DockMenuItem {
            id: ID_HIDE_DOCK,
            title: strings::MENU_HIDE_DOCK,
        },
        DockMenuItem {
            id: ID_DOCK_SETTINGS,
            title: strings::MENU_DOCK_SETTINGS,
        },
    ]
}

/// The action of a picked item. `seat` is the seat that was right-clicked.
pub(crate) fn action_for(id: &str, seat: Option<SeatId>) -> Option<DockAction> {
    match id {
        ID_OPEN_MAIN_WINDOW => Some(DockAction::OpenMainWindow(seat)),
        ID_HIDE_DOCK => Some(DockAction::HideDock),
        ID_DOCK_SETTINGS => Some(DockAction::OpenDockSettings),
        _ => None,
    }
}

impl AgentDock {
    /// Shows the menu at `at` (the dock window's coordinates). A pick comes back
    /// through `act`, from the menu's own loop, so no update is on the stack.
    pub(super) fn show_menu(
        &mut self,
        seat: Option<SeatId>,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(handle) = self.window else {
            return;
        };
        let weak = cx.weak_entity();
        let mut app = cx.to_async();
        let on_pick: Box<dyn FnOnce(&str)> = Box::new(move |id| {
            if let Some(action) = action_for(id, seat) {
                let _ = weak.update(&mut app, |dock, cx| dock.act(action, cx));
            }
        });
        let _ = handle.update(cx, |_, window, _| {
            platform().show_context_menu(window, at, &menu_items(), on_pick)
        });
    }

    /// "Open in main window": the panel of that seat closes at once, then the
    /// main window shows the Mono.
    pub(super) fn open_in_main_window(&mut self, seat: Option<SeatId>, cx: &mut Context<Self>) {
        let Some(monos) = self.monos.upgrade() else {
            return;
        };
        let key = seat.as_ref().map(super::feed::failure_key);
        let panel_here = key
            .as_deref()
            .is_some_and(|key| monos.read(cx).dock_panel_shown(cx).as_deref() == Some(key));
        if panel_here {
            self.reset_panel(cx);
        }
        cx.defer(move |cx| {
            monos.update(cx, |monos, cx| {
                if panel_here {
                    monos.hide_dock_panel(cx);
                }
                monos.open_in_main_window(key, cx);
            })
        });
    }

    /// The menu's other two items ask `Monos`, which asks the shell. Deferred:
    /// the shell reacts by stopping this controller.
    pub(super) fn ask_monos(
        &mut self,
        ask: impl FnOnce(&mut crate::monos::Monos, &mut Context<crate::monos::Monos>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(monos) = self.monos.upgrade() else {
            return;
        };
        cx.defer(move |cx| monos.update(cx, ask));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_has_the_three_items_in_order() {
        let titles: Vec<_> = menu_items().iter().map(|i| i.title).collect();
        assert_eq!(
            titles,
            ["Open in main window", "Hide dock", "Dock settings"]
        );
        let ids: std::collections::HashSet<_> = menu_items().iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), 3, "every item has its own id");
    }

    #[test]
    fn each_item_maps_to_its_action() {
        let seat = Some(SeatId::Mono("m".into()));
        assert_eq!(
            action_for(ID_OPEN_MAIN_WINDOW, seat.clone()),
            Some(DockAction::OpenMainWindow(seat))
        );
        assert_eq!(
            action_for(ID_OPEN_MAIN_WINDOW, None),
            Some(DockAction::OpenMainWindow(None))
        );
        assert_eq!(action_for(ID_HIDE_DOCK, None), Some(DockAction::HideDock));
        assert_eq!(
            action_for(ID_DOCK_SETTINGS, None),
            Some(DockAction::OpenDockSettings)
        );
        assert_eq!(action_for("bogus", None), None);
    }
}
