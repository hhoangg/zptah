//! Test doubles for the hidden edge: a platform that hides a tucked dock and
//! hands its pointer sensor to the test, and the controller hooks that put an
//! `AgentDock` in a tucked state without a real window.
use super::autohide::Phase;
use super::edge_watch::{AtomicEdgeWatch, EdgeSensor, EdgeZone, Transition};
use super::placement::{Edge, Rect};
use super::platform::{DockMenuItem, DockWindowOptions, DockWindowPlatform};
use super::{AgentDock, Geometry};
use gpui::{Bounds, Context, DisplayId, Pixels, Point, Window};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// The callback `observe_screens` receives.
pub(crate) type ScreensCallback = Box<dyn Fn() + Send + Sync>;

/// What a test sees of the fake platform.
#[derive(Clone)]
pub(crate) struct FakeEdge {
    pub installs: Rc<Cell<usize>>,
    pub removals: Rc<Cell<usize>>,
    pub sensor: Rc<RefCell<Option<Rc<EdgeSensor>>>>,
    /// What `pointer_in` answers: the real pointer, as a test sets it.
    pub pointer: Rc<Cell<Option<bool>>>,
    /// The callback `observe_screens` was given; a test fires it like the system.
    pub screens: Rc<RefCell<Option<ScreensCallback>>>,
    /// The display's global rect and the primary height, as a test moves them.
    pub layout: Rc<Cell<(Rect, f32)>>,
    /// Makes `watch_edge` fail, as a system that refuses the monitors would.
    pub fail_watch: Rc<Cell<bool>>,
    /// How many times `watch_edge` was called, failed or not.
    pub attempts: Rc<Cell<usize>>,
    /// Whether the platform hides a tucked dock (macOS); off is Windows and Linux.
    pub hides: Rc<Cell<bool>>,
}

impl Default for FakeEdge {
    fn default() -> Self {
        Self {
            installs: Default::default(),
            removals: Default::default(),
            sensor: Default::default(),
            pointer: Default::default(),
            screens: Default::default(),
            layout: Rc::new(Cell::new((Rect::new(0., 0., 1440., 900.), 900.))),
            fail_watch: Default::default(),
            attempts: Default::default(),
            hides: Rc::new(Cell::new(true)),
        }
    }
}

impl FakeEdge {
    pub(crate) fn platform(&self) -> Box<dyn DockWindowPlatform> {
        Box::new(self.clone())
    }

    /// Posts the screen-parameters notification.
    pub(crate) fn fire_screens(&self) {
        let screens = self.screens.borrow();
        (screens.as_ref().expect("the observer is installed"))();
    }

    /// Moves the pointer (AppKit coordinates of the fake zone, see `zone`).
    pub(crate) fn feed(&self, x: f64, y: f64) {
        let sensor = self
            .sensor
            .borrow()
            .clone()
            .expect("the watch is installed");
        sensor.feed(x, y);
    }
}

/// Counts a removal when the watch guard is dropped.
struct Guard {
    removals: Rc<Cell<usize>>,
    _sensor: Rc<EdgeSensor>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.removals.set(self.removals.get() + 1);
    }
}

/// The dock rect the tests use: the right edge of a 1440 x 900 display.
pub(crate) fn dock_rect() -> Rect {
    Rect::new(1396., 300., 44., 600.)
}

/// The zone the fake installs: inside is x 1434..=1441, y 0..=600.
pub(crate) const INSIDE: (f64, f64) = (1437., 300.);
pub(crate) const OUTSIDE: (f64, f64) = (700., 300.);

impl DockWindowPlatform for FakeEdge {
    fn supported(&self) -> bool {
        true
    }
    fn configure(&self, _: &Window, _: DockWindowOptions) {}
    fn set_frame(&self, _: &Window, _: Bounds<Pixels>) -> bool {
        false
    }
    fn set_capture_hidden(&self, _: &Window, _: bool) -> bool {
        false
    }
    fn other_app_fullscreen(&self, _: DisplayId) -> Option<bool> {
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
    fn set_origin(&self, _: &Window, _: f32, _: f32) -> bool {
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
        self.hides.get()
    }
    fn display_global(&self, _: DisplayId) -> Option<(Rect, f32)> {
        Some(self.layout.get())
    }
    fn observe_screens(&self, notify: Box<dyn Fn() + Send + Sync>) -> Option<Box<dyn Any>> {
        *self.screens.borrow_mut() = Some(notify);
        Some(Box::new(()))
    }
    fn pointer_in(&self, _: DisplayId, _: Rect) -> Option<bool> {
        self.pointer.get()
    }
    fn watch_edge(
        &self,
        _: DisplayId,
        zone: Rect,
        notify: Arc<dyn Fn(Transition) + Send + Sync>,
    ) -> Option<Box<dyn Any>> {
        self.attempts.set(self.attempts.get() + 1);
        if self.fail_watch.get() {
            return None;
        }
        let (global, primary_h) = self.layout.get();
        let zone = EdgeZone::from_display(zone, global, f64::from(primary_h));
        let sensor = Rc::new(EdgeSensor::new(
            AtomicEdgeWatch::new(zone, OUTSIDE.0, OUTSIDE.1),
            notify,
        ));
        self.installs.set(self.installs.get() + 1);
        *self.sensor.borrow_mut() = Some(sensor.clone());
        Some(Box::new(Guard {
            removals: self.removals.clone(),
            _sensor: sensor,
        }))
    }
}

impl AgentDock {
    /// Swaps in `platform`, gives the dock a place on a display with auto-hide
    /// on, and lets it come to rest tucked, as after the leave delay.
    pub(crate) fn tuck_for_test(
        &mut self,
        platform: Box<dyn DockWindowPlatform>,
        cx: &mut Context<Self>,
    ) {
        let now = self.place_for_test(platform, cx);
        // Reduce motion: the tuck jumps to its end once the delay is up.
        let later = now + super::autohide::TUCK_DELAY;
        self.autohide
            .state
            .tick(later, super::motion::Reduced::new(true));
        assert_eq!(self.autohide_phase(), Phase::Tucked);
        self.autohide_changed(cx);
    }

    /// Like `tuck_for_test`, but the tuck is left to run: the leave delay and
    /// the spring play out on the executor clock, as in the app.
    pub(crate) fn tuck_animated_for_test(
        &mut self,
        platform: Box<dyn DockWindowPlatform>,
        cx: &mut Context<Self>,
    ) {
        self.place_for_test(platform, cx);
        self.autohide_changed(cx);
    }

    /// Swaps in `platform`, gives the dock a place and turns auto-hide on.
    fn place_for_test(
        &mut self,
        platform: Box<dyn DockWindowPlatform>,
        cx: &mut Context<Self>,
    ) -> std::time::Instant {
        // No window: on macOS the test app opens a real one, whose own hover
        // would move the state. The state machine and the watch are what is tested.
        self.close(cx);
        // Syncs would reapply the (off) auto-hide preference.
        self.subscriptions.clear();
        self.chat_subscriptions.clear();
        self.platform = platform;
        self.geometry = Some(Geometry {
            dock: dock_rect(),
            work: Rect::new(0., 25., 1440., 875.),
            edge: Edge::Right,
            scale: 1.,
            display: Some(DisplayId::new(1)),
        });
        let now = cx.background_executor().now();
        self.autohide.state.set_enabled(true, now);
        now
    }

    pub(crate) fn progress_for_test(&self) -> f32 {
        self.autohide.state.progress()
    }

    /// Whether the view would draw the strip now.
    pub(crate) fn strip_for_test(&self) -> bool {
        self.tuck_pose().is_some_and(|pose| pose.strip)
    }

    /// The poses `edge_sync` pushed to the window when the hidden edge flipped.
    pub(crate) fn pushed_poses_for_test(&self) -> Vec<super::edge_strip::TuckPose> {
        self.autohide.pushed.clone()
    }

    pub(crate) fn close_for_test(&mut self, cx: &mut Context<Self>) {
        self.close(cx);
    }

    pub(crate) fn edge_hidden_for_test(&self) -> bool {
        self.autohide.edge_hidden
    }

    pub(crate) fn dock_visible_for_test(&self) -> bool {
        self.dock_visible()
    }

    pub(crate) fn edge_armed_for_test(&self) -> bool {
        self.autohide.edge.is_some()
    }
}

/// One 16 ms frame of the test clock.
pub(crate) const FRAME: Duration = Duration::from_millis(16);
