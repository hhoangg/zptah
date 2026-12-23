//! The platform window layer of the Agent Dock (spec 5.1, 10). The view, the
//! model and the controller only see this trait; the one `cfg(target_os)` is
//! the choice of the implementation below.
pub use super::edge_watch::Transition;
use super::placement::Rect;
use gpui::{Bounds, Pixels, Point, Window};
use std::any::Any;
use std::sync::Arc;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod stub;

/// The window level of the dock (C7): one below the panels at level 25, so a
/// click on the dock never orders it above a panel.
pub const DOCK_LEVEL: isize = PANEL_LEVEL - 1;
/// The level of the panels and of the Quick Composer (C7).
pub(crate) const PANEL_LEVEL: isize = 25;
/// The level of the shape window (the body and the neck that join a seat to its
/// panel, 8.2): one below the dock and so below the panel. Showing it never
/// orders it above either, so the dock covers the neck's seat end and the panel
/// is never clipped by the shape.
pub const GHOST_LEVEL: isize = DOCK_LEVEL - 1;

/// What `configure` applies to a freshly opened dock window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockWindowOptions {
    pub level: isize,
    /// Hide the dock from screenshots and screen sharing (10.4).
    pub capture_hidden: bool,
}

impl DockWindowOptions {
    pub(crate) fn new(capture_hidden: bool) -> Self {
        Self {
            level: DOCK_LEVEL,
            capture_hidden,
        }
    }
}

/// One entry of the right-click menu: the id the pick reports and its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DockMenuItem {
    pub id: &'static str,
    pub title: &'static str,
}

/// The never-key rule (C9) is not a method: it is applied at creation through
/// `WindowOptions::can_become_key = false`, so no platform can forget it.
pub trait DockWindowPlatform {
    /// False on platforms without an implementation; the setting is hidden.
    fn supported(&self) -> bool;
    /// Applies the panel style: level, Spaces behavior, no shadow, no window
    /// buttons and the capture policy. Click-through is option C (10.3): the
    /// window is exactly the seat column, so there is nothing to configure.
    fn configure(&self, window: &Window, options: DockWindowOptions);
    /// Moves and resizes a window to `bounds`, relative to the top-left of
    /// `display` (GPUI's window bounds are). The display is the one the rect
    /// was planned for, not the one the window is on now: a reused window
    /// follows its dock to another display. When `display` is `None` or no
    /// longer connected, the window's own screen, then the main one, is used.
    /// Returns whether the platform window took it.
    fn set_frame(
        &self,
        window: &Window,
        display: Option<gpui::DisplayId>,
        bounds: Bounds<Pixels>,
    ) -> bool;
    /// Hides the dock from capture and sharing (10.4). Returns whether it took
    /// effect.
    fn set_capture_hidden(&self, window: &Window, hidden: bool) -> bool;
    /// Whether another application has a full-screen window on `display` (10.5). `None` when it cannot be told.
    fn other_app_fullscreen(&self, display: gpui::DisplayId) -> Option<bool>;
    /// Calls `notify` after something that can start or end another app's
    /// full screen (a Space or active app change). It carries no value: the
    /// receiver asks again. It may be called from any thread. The guard ends
    /// the observation when dropped; `None` when there is nothing to observe.
    fn observe_fullscreen(&self, notify: Box<dyn Fn() + Send + Sync>) -> Option<Box<dyn Any>>;
    /// Applies the shape window style (8.2): a never-key, mouse-transparent
    /// window at `GHOST_LEVEL` (below the dock and the panel), with no shadow
    /// and the capture policy. It is ordered out until an animation shows it.
    fn configure_ghost(&self, window: &Window, capture_hidden: bool);
    /// Orders the window in front, without activating the app, or out.
    fn set_visible(&self, window: &Window, visible: bool);
    /// `alphaValue` of a window, `0..=1`. The window stays ordered in, so its
    /// layout is ready and showing it costs no relayout.
    fn set_alpha(&self, window: &Window, alpha: f32) -> bool;
    /// Moves a window to `x`, `y` (top-left, relative to `display` like
    /// `set_frame`) without resizing it. Returns whether it took.
    fn set_origin(&self, window: &Window, display: Option<gpui::DisplayId>, x: f32, y: f32)
    -> bool;
    /// Applies the hover card style (10.6): a never-key, mouse-transparent
    /// window at the dock's level, with no shadow and the capture policy. It is
    /// ordered out until a seat is hovered.
    fn configure_hover_card(&self, window: &Window, capture_hidden: bool);
    /// Shows the right-click menu (10.6) at `at`, a point in `window`'s own
    /// coordinates (top-left origin, points). `on_pick` gets the id of the
    /// chosen item and is never called when the menu closes with no choice. The
    /// menu runs its own tracking loop, so it needs neither the dock nor the app
    /// to be key or active. Returns whether a menu was shown (false: nothing
    /// happens, as on a platform with no dock).
    fn show_context_menu(
        &self,
        window: &Window,
        at: Point<Pixels>,
        items: &[DockMenuItem],
        on_pick: Box<dyn FnOnce(&str)>,
    ) -> bool;
    /// Whether a tucked dock is ordered out entirely (nothing at the screen
    /// edge) and brought back by `watch_edge`. False keeps the visible strip.
    fn hides_when_tucked(&self) -> bool;
    /// The global rect of `display` (origin at the top-left of the primary
    /// display) and the primary display's height: what a zone is converted
    /// with. A change means the layout moved and a watch must be rebuilt.
    fn display_global(&self, display: gpui::DisplayId) -> Option<(Rect, f32)>;
    /// Whether the pointer is inside `rect`, relative to the top-left of
    /// `display`, read now. `None` when it cannot be told.
    fn pointer_in(&self, display: gpui::DisplayId, rect: Rect) -> Option<bool>;
    /// Calls `notify` after the display layout changed (displays rearranged, the
    /// primary moved, one plugged or unplugged). It carries no value: the receiver
    /// asks again. It may be called from any thread. The guard ends the
    /// observation when dropped; `None` when it cannot be observed.
    fn observe_screens(&self, notify: Box<dyn Fn() + Send + Sync>) -> Option<Box<dyn Any>>;
    /// Watches the pointer for the hidden edge. `zone` is the rect the strip
    /// occupies, relative to the top-left of `display`. `notify` is called only
    /// when the pointer enters or leaves the zone, and may be called from any
    /// thread, so it must only hand the transition over
    /// (a channel send). The guard ends the watch when dropped; `None` when the
    /// platform cannot watch (the strip stays).
    fn watch_edge(
        &self,
        display: gpui::DisplayId,
        zone: Rect,
        notify: Arc<dyn Fn(Transition) + Send + Sync>,
    ) -> Option<Box<dyn Any>>;
}

pub fn platform() -> Box<dyn DockWindowPlatform> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacosDock)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(stub::StubDock)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shape_window_is_below_the_dock_and_the_dock_is_below_the_panel() {
        // The dock covers the neck's seat end.
        const { assert!(GHOST_LEVEL < DOCK_LEVEL) };
        // A dock click never raises it over a panel.
        const { assert!(DOCK_LEVEL < PANEL_LEVEL) };
        // The shape never clips the panel.
        const { assert!(GHOST_LEVEL < PANEL_LEVEL) };
        // Settings gates its Agent Dock page on the base layer's answer: it must be this one.
        assert_eq!(
            platform().supported(),
            crate::prefs::dock::window_layer_supported()
        );
    }
}
