//! The platform window layer of the Agent Dock (spec 5.1, 10). The view, the
//! model and the controller only see this trait; the one `cfg(target_os)` is
//! the choice of the implementation below.
use super::placement::Rect;
use gpui::{Bounds, Pixels, Window};
use std::any::Any;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod stub;

/// The window level of the dock (C7): one below the panels at level 25, so a
/// click on the dock never orders it above a panel.
pub(crate) const DOCK_LEVEL: isize = 24;
/// The level of the panels, of the Quick Composer and of the ghost frame (C7).
pub(crate) const PANEL_LEVEL: isize = 25;

/// What `configure` applies to a freshly opened dock window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DockWindowOptions {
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

/// The never-key rule (C9) is not a method: it is applied at creation through
/// `WindowOptions::can_become_key = false`, so no platform can forget it.
pub(crate) trait DockWindowPlatform {
    /// False on platforms without an implementation; the setting is hidden.
    fn supported(&self) -> bool;
    /// Applies the panel style: level, Spaces behavior, no shadow, no window
    /// buttons and the capture policy. Click-through is option C (10.3): the
    /// window is exactly the seat column, so there is nothing to configure.
    fn configure(&self, window: &Window, options: DockWindowOptions);
    /// Moves and resizes the dock window to `bounds` (global GPUI
    /// coordinates). Returns whether the platform window took it.
    fn set_frame(&self, window: &Window, bounds: Bounds<Pixels>) -> bool;
    /// Hides the dock from capture and sharing (10.4). Returns whether it took
    /// effect.
    fn set_capture_hidden(&self, window: &Window, hidden: bool) -> bool;
    /// Whether another application has a full-screen window on the display
    /// with these global bounds (10.5). `None` when it cannot be told.
    fn other_app_fullscreen(&self, display: Rect) -> Option<bool>;
    /// Calls `notify` after something that can start or end another app's
    /// full screen (a Space or active app change). It carries no value: the
    /// receiver asks again. It may be called from any thread. The guard ends
    /// the observation when dropped; `None` when there is nothing to observe.
    fn observe_fullscreen(&self, notify: Box<dyn Fn() + Send + Sync>) -> Option<Box<dyn Any>>;
    /// Applies the ghost frame style (8.2): a never-key, mouse-transparent
    /// window at the panel level, with no shadow and the capture policy. It is
    /// ordered out until an animation shows it.
    fn configure_ghost(&self, window: &Window, capture_hidden: bool);
    /// Orders the window in front, without activating the app, or out.
    fn set_visible(&self, window: &Window, visible: bool);
    /// `alphaValue` of a window, `0..=1`. The window stays ordered in, so its
    /// layout is ready and showing it costs no relayout.
    fn set_alpha(&self, window: &Window, alpha: f32) -> bool;
    /// Moves a window to `x`, `y` (top-left, relative to its display like
    /// `set_frame`) without resizing it. Returns whether it took.
    fn set_origin(&self, window: &Window, x: f32, y: f32) -> bool;
}

pub(crate) fn platform() -> Box<dyn DockWindowPlatform> {
    #[cfg(target_os = "macos")]
    {
        Box::new(macos::MacosDock)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Box::new(stub::StubDock)
    }
}
