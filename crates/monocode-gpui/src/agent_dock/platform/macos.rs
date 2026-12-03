//! The AppKit implementation of the dock window layer. It reaches the
//! `NSWindow` through the raw handle, like `traffic_lights::floating_panel`.
use super::{DockWindowOptions, DockWindowPlatform, PANEL_LEVEL};
use crate::traffic_lights::ns_window;
use gpui::{Bounds, Pixels, Window};
use objc2::MainThreadMarker;
use objc2_app_kit::{NSScreen, NSWindowButton, NSWindowCollectionBehavior, NSWindowSharingType};
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub(super) struct MacosDock;

/// The screen of a window that is ordered out and so reports none.
fn main_screen() -> Option<objc2::rc::Retained<NSScreen>> {
    NSScreen::mainScreen(MainThreadMarker::new()?)
}

impl DockWindowPlatform for MacosDock {
    fn supported(&self) -> bool {
        true
    }

    fn configure(&self, window: &Window, options: DockWindowOptions) {
        let Some(ns) = ns_window(window) else {
            return;
        };
        for kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(button) = ns.standardWindowButton(kind) {
                button.setHidden(true);
            }
        }
        ns.setLevel(options.level);
        ns.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        ns.setHasShadow(false);
        self.set_capture_hidden(window, options.capture_hidden);
    }

    fn set_frame(&self, window: &Window, bounds: Bounds<Pixels>) -> bool {
        let Some(ns) = ns_window(window) else {
            return false;
        };
        // `bounds` is relative to the top-left of the display the window is
        // on (GPUI's window bounds are); AppKit's y runs up from the bottom
        // of the global space.
        let Some(screen) = ns.screen().or_else(main_screen) else {
            return false;
        };
        let area = screen.frame();
        let (w, h) = (
            f64::from(bounds.size.width.as_f32()),
            f64::from(bounds.size.height.as_f32()),
        );
        let frame = NSRect::new(
            NSPoint::new(
                area.origin.x + f64::from(bounds.origin.x.as_f32()),
                area.origin.y + area.size.height - f64::from(bounds.origin.y.as_f32()) - h,
            ),
            NSSize::new(w, h),
        );
        if ns.frame() != frame {
            ns.setFrame_display(frame, false);
        }
        true
    }

    fn set_capture_hidden(&self, window: &Window, hidden: bool) -> bool {
        let Some(ns) = ns_window(window) else {
            return false;
        };
        let wanted = if hidden {
            NSWindowSharingType::None
        } else {
            NSWindowSharingType::ReadOnly
        };
        ns.setSharingType(wanted);
        ns.sharingType() == wanted
    }

    fn configure_ghost(&self, window: &Window, capture_hidden: bool) {
        let Some(ns) = ns_window(window) else {
            return;
        };
        ns.setLevel(PANEL_LEVEL);
        ns.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        ns.setHasShadow(false);
        // Clicks go through the ghost to whatever is below it, for its whole life.
        ns.setIgnoresMouseEvents(true);
        self.set_capture_hidden(window, capture_hidden);
        ns.orderOut(None);
    }

    fn set_visible(&self, window: &Window, visible: bool) {
        let Some(ns) = ns_window(window) else {
            return;
        };
        if visible {
            // In front without becoming key or activating the app.
            ns.orderFrontRegardless();
        } else {
            ns.orderOut(None);
        }
    }

    fn set_alpha(&self, window: &Window, alpha: f32) -> bool {
        let Some(ns) = ns_window(window) else {
            return false;
        };
        ns.setAlphaValue(f64::from(alpha.clamp(0., 1.)));
        true
    }

    fn set_origin(&self, window: &Window, x: f32, y: f32) -> bool {
        let Some(ns) = ns_window(window) else {
            return false;
        };
        let Some(screen) = ns.screen().or_else(main_screen) else {
            return false;
        };
        let area = screen.frame();
        let height = ns.frame().size.height;
        ns.setFrameOrigin(NSPoint::new(
            area.origin.x + f64::from(x),
            area.origin.y + area.size.height - f64::from(y) - height,
        ));
        true
    }
}
