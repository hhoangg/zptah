//! The platform window layer of the Agent Dock (spec 5.1, 10). The view, the
//! model and the controller only see this trait; the one `cfg(target_os)` is
//! the choice of the implementation below.
use gpui::{Bounds, Pixels, Window};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "macos"))]
mod stub;

/// The window level of the dock (C7): one below the panels at level 25, so a
/// click on the dock never orders it above a panel.
pub(crate) const DOCK_LEVEL: isize = 24;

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
