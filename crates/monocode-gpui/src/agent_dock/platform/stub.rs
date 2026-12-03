//! Platforms without a dock window layer (Windows and Linux, phase 3): the
//! setting is hidden and every method does nothing.
use super::{DockWindowOptions, DockWindowPlatform};
use gpui::{Bounds, Pixels, Window};

pub(super) struct StubDock;

impl DockWindowPlatform for StubDock {
    fn supported(&self) -> bool {
        false
    }
    fn configure(&self, _: &Window, _: DockWindowOptions) {}
    fn set_frame(&self, _: &Window, _: Bounds<Pixels>) -> bool {
        false
    }
    fn set_capture_hidden(&self, _: &Window, _: bool) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_is_unsupported_and_inert() {
        assert!(!StubDock.supported());
    }
}
