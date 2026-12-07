//! Platforms without a dock window layer (Windows and Linux, phase 3): the
//! setting is hidden and every method does nothing.
pub use super::super::edge_watch::Transition;
use super::super::placement::Rect;
pub use super::{DockMenuItem, DockWindowOptions, DockWindowPlatform};
use gpui::{Bounds, Pixels, Point, Window};
use std::any::Any;
use std::sync::Arc;

pub(super) struct StubDock;

impl DockWindowPlatform for StubDock {
    fn supported(&self) -> bool {
        false
    }
    fn configure(&self, _: &Window, _: DockWindowOptions) {}
    fn set_frame(&self, _: &Window, _: Option<gpui::DisplayId>, _: Bounds<Pixels>) -> bool {
        false
    }
    fn set_capture_hidden(&self, _: &Window, _: bool) -> bool {
        false
    }
    fn other_app_fullscreen(&self, _: gpui::DisplayId) -> Option<bool> {
        None
    }
    fn observe_fullscreen(&self, _: Box<dyn Fn() + Send + Sync>) -> Option<Box<dyn Any>> {
        None
    }
    fn configure_ghost(&self, _: &Window, _: bool) {}
    fn set_visible(&self, _: &Window, _: bool) {}
    fn set_alpha(&self, _: &Window, _: f32) -> bool {
        false
    }
    fn set_origin(&self, _: &Window, _: Option<gpui::DisplayId>, _: f32, _: f32) -> bool {
        false
    }
    fn configure_hover_card(&self, _: &Window, _: bool) {}
    fn show_context_menu(
        &self,
        _: &Window,
        _: Point<Pixels>,
        _: &[DockMenuItem],
        _: Box<dyn FnOnce(&str)>,
    ) -> bool {
        false
    }
    fn hides_when_tucked(&self) -> bool {
        false
    }
    fn display_global(&self, _: gpui::DisplayId) -> Option<(Rect, f32)> {
        None
    }
    fn observe_screens(&self, _: Box<dyn Fn() + Send + Sync>) -> Option<Box<dyn Any>> {
        None
    }
    fn pointer_in(&self, _: gpui::DisplayId, _: Rect) -> Option<bool> {
        None
    }
    fn watch_edge(
        &self,
        _: gpui::DisplayId,
        _: Rect,
        _: Arc<dyn Fn(Transition) + Send + Sync>,
    ) -> Option<Box<dyn Any>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_is_unsupported_and_inert() {
        assert!(!StubDock.supported());
        assert_eq!(StubDock.other_app_fullscreen(gpui::DisplayId::new(1)), None);
        assert!(StubDock.observe_fullscreen(Box::new(|| {})).is_none());
    }
}
