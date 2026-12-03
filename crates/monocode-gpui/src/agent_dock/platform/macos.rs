//! The AppKit implementation of the dock window layer. It reaches the
//! `NSWindow` through the raw handle, like `traffic_lights::floating_panel`.
use super::{DockWindowOptions, DockWindowPlatform};
use crate::traffic_lights::ns_window;
use gpui::{Bounds, Pixels, Window};
use objc2::MainThreadOnly;
use objc2_app_kit::{NSScreen, NSWindowButton, NSWindowCollectionBehavior, NSWindowSharingType};
use objc2_foundation::{NSPoint, NSRect, NSSize};

pub(super) struct MacosDock;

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
        let screens = NSScreen::screens(ns.mtm());
        // GPUI's global y runs down from the top of the primary display, which
        // is the first screen; AppKit's runs up from its bottom.
        let Some(primary) = screens.iter().next() else {
            return false;
        };
        let primary_height = primary.frame().size.height;
        let (w, h) = (
            f64::from(bounds.size.width.as_f32()),
            f64::from(bounds.size.height.as_f32()),
        );
        let frame = NSRect::new(
            NSPoint::new(
                f64::from(bounds.origin.x.as_f32()),
                primary_height - f64::from(bounds.origin.y.as_f32()) - h,
            ),
            NSSize::new(w, h),
        );
        if ns.frame() == frame {
            return true;
        }
        ns.setFrame_display(frame, false);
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
}
