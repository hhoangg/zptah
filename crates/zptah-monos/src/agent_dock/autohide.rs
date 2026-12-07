//! Auto-hide (spec 9 "tuck", 10.3 option C): the state machine that decides when
//! the dock tucks against its edge, the pure frame geometry, and the small
//! controller glue that applies both to the dock window.
//!
//! The state machine is pure: time is passed in as an `Instant`, so tests step
//! a fake clock and never wait. The window is always exactly as large as what
//! is visible (option C): the dock rect while shown, only the edge strip while
//! tucked, so a click anywhere else reaches the app below.
//!
//! Where the platform can (`hides_when_tucked`, macOS) a dock that rests tucked
//! is ordered out altogether: nothing shows at the screen edge, and a mouse
//! monitor (`edge_watch.rs`, installed only while tucked) brings it back when
//! the pointer rests in the edge zone. Elsewhere the strip stays.
use super::AgentDock;
pub use super::edge_strip::{HoverSink, TuckPose};
pub use super::edge_watch::{Dwell, REVEAL_DWELL, Transition};
use super::ghost::SpringState;
use super::motion::{Reduced, Spring, step_spring};
use super::placement::{Edge, Rect};
use super::view::DockView;
use gpui::{App, Context, DisplayId, WindowHandle};
use std::any::Any;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The tuck spring (reference constants from the spec, tuned on a real dock).
pub(crate) const TUCK: Spring = Spring {
    stiffness: 260.,
    damping: 22.,
    mass: 1.,
};
/// The farthest the dock slides toward its edge, in px. The dock is narrower
/// than this, so the real travel is `tuck_travel`.
pub(crate) const TUCK_DISTANCE: f32 = 96.;
/// The width of the edge strip that stays visible while tucked.
pub(crate) const STRIP_WIDTH: f32 = 6.;
/// How long the pointer must stay away before the dock tucks (openbot: 900 ms).
pub const TUCK_DELAY: Duration = Duration::from_millis(900);
/// How often the spring steps while the dock moves (about 60 fps).
const STEP: Duration = Duration::from_millis(16);
/// A step never advances the spring by more than this, so a stalled main
/// thread does not make the dock jump.
const MAX_STEP_SECS: f32 = 0.1;

/// Where the dock is in its tuck cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Shown,
    Tucking,
    Tucked,
    Untucking,
}

/// The auto-hide state machine. `pos` is the tuck progress: 0 is shown, 1 is
/// tucked. It never reads a clock: every method that depends on time takes
/// `now`.
#[derive(Clone, Debug)]
pub(crate) struct AutoHide {
    enabled: bool,
    hovered: bool,
    /// A panel (or menu) opened from a seat is open: the dock must not tuck.
    blocked: bool,
    pos: SpringState,
    target: f32,
    /// When the pointer has been away long enough to tuck.
    due: Option<Instant>,
    /// When the spring was last stepped; `None` while at rest.
    last: Option<Instant>,
    /// The tuck has slid the dock fully out (progress reached 1) and not been
    /// retargeted toward shown since. Sticky through the spring's settle.
    slid_out: bool,
}

impl Default for AutoHide {
    fn default() -> Self {
        Self {
            enabled: false,
            hovered: false,
            blocked: false,
            pos: SpringState { pos: 0., vel: 0. },
            target: 0.,
            due: None,
            last: None,
            slid_out: false,
        }
    }
}

impl AutoHide {
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }

    /// The tuck progress for the window frame and the view, always in `0..=1`
    /// (the spring may overshoot a little; the window must not).
    pub(crate) fn progress(&self) -> f32 {
        self.pos.pos.clamp(0., 1.)
    }

    fn moving(&self) -> bool {
        self.pos.pos != self.target || self.pos.vel != 0.
    }

    pub(crate) fn phase(&self) -> Phase {
        match (self.moving(), self.target >= 0.5) {
            (false, false) => Phase::Shown,
            (false, true) => Phase::Tucked,
            (true, true) => Phase::Tucking,
            (true, false) => Phase::Untucking,
        }
    }

    /// The dock has slid fully off its edge: true from the first step where the
    /// progress reaches 1 (before the spring is at rest) until the dock is sent
    /// back toward shown, disabled or revealed. At rest tucked it is also true.
    pub(crate) fn slid_out(&self) -> bool {
        self.enabled && self.target >= 0.5 && (self.slid_out || !self.moving())
    }

    /// Moves toward `target`. Without springs the dock jumps there.
    fn retarget(&mut self, target: f32, now: Instant, reduced: Reduced) {
        self.target = target;
        if target < 0.5 {
            self.slid_out = false;
        }
        if reduced.springs() {
            if self.moving() && self.last.is_none() {
                self.last = Some(now);
            }
        } else {
            self.pos = SpringState {
                pos: target,
                vel: 0.,
            };
            self.last = None;
        }
    }

    /// Starts the leave delay when nothing keeps the dock open.
    fn reschedule(&mut self, now: Instant) {
        self.due = (self.enabled && !self.hovered && !self.blocked && self.target < 0.5)
            .then(|| now + TUCK_DELAY);
    }

    /// The Auto-hide setting changed. Turning it off shows the dock at once.
    /// Returns whether anything changed.
    pub(crate) fn set_enabled(&mut self, enabled: bool, now: Instant) -> bool {
        if self.enabled == enabled {
            return false;
        }
        self.enabled = enabled;
        if enabled {
            self.reschedule(now);
        } else {
            // A hover seen while off is stale by the time it is turned on again.
            self.hovered = false;
            self.due = None;
            self.target = 0.;
            self.pos = SpringState { pos: 0., vel: 0. };
            self.last = None;
            self.slid_out = false;
        }
        true
    }

    /// The pointer entered or left the dock window (the strip while tucked).
    pub(crate) fn set_hovered(&mut self, hovered: bool, now: Instant, reduced: Reduced) -> bool {
        if self.hovered == hovered {
            return false;
        }
        self.hovered = hovered;
        if !self.enabled {
            return true;
        }
        if hovered {
            self.due = None;
            if self.target >= 0.5 {
                self.retarget(0., now, reduced);
            }
        } else {
            self.reschedule(now);
        }
        true
    }

    /// The pointer rested at the hidden edge: bring the dock back as if it were
    /// hovered. Nothing is hovered yet (the window is still being ordered in),
    /// so the leave delay starts at once: a dock the pointer never reaches
    /// tucks again, and the window's own hover cancels it. Returns whether
    /// anything changed.
    pub(crate) fn reveal(&mut self, now: Instant, reduced: Reduced) -> bool {
        if !self.enabled || self.target < 0.5 {
            return false;
        }
        self.retarget(0., now, reduced);
        self.reschedule(now);
        true
    }

    /// A panel opened from a seat (or a menu) is open. It stops the dock from
    /// tucking and brings the dock back when it is tucked or on its way out, so
    /// the panel never anchors to a seat the user cannot see.
    pub(crate) fn set_blocked(&mut self, blocked: bool, now: Instant, reduced: Reduced) -> bool {
        if self.blocked == blocked {
            return false;
        }
        self.blocked = blocked;
        if !self.enabled {
            return true;
        }
        if blocked {
            self.due = None;
            if self.target >= 0.5 {
                self.retarget(0., now, reduced);
            }
        } else {
            self.reschedule(now);
        }
        true
    }

    /// The pointer is known to be away, whatever the window last reported: the
    /// window was closed or ordered out while it was hovered, so no leave event
    /// ever came. The leave delay starts again from `now`.
    pub(crate) fn pointer_gone(&mut self, now: Instant) {
        self.hovered = false;
        self.reschedule(now);
    }

    /// The leave delay is up at `now` (the tuck is about to start).
    pub(crate) fn tuck_due(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| now >= due)
    }

    /// Advances to `now`: fires a due tuck and steps the spring. Returns
    /// whether the progress changed, so the caller only touches the window then.
    pub(crate) fn tick(&mut self, now: Instant, reduced: Reduced) -> bool {
        let before = self.pos;
        if self.due.is_some_and(|due| now >= due) {
            self.due = None;
            self.retarget(1., now, reduced);
        }
        if self.moving() && !reduced.springs() {
            // Reduce motion turned on mid-move: finish at once.
            self.pos = SpringState {
                pos: self.target,
                vel: 0.,
            };
            self.last = None;
        } else if self.moving() {
            let dt = self.last.map_or(0., |last| {
                now.saturating_duration_since(last)
                    .as_secs_f32()
                    .min(MAX_STEP_SECS)
            });
            self.last = Some(now);
            if dt > 0. {
                step_spring(&mut self.pos, self.target, TUCK, dt);
            }
        } else {
            self.last = None;
        }
        if self.target >= 0.5 && self.pos.pos >= 1. {
            self.slid_out = true;
        }
        self.pos.pos != before.pos
    }

    /// How long until the next `tick` is needed: one frame while the dock
    /// moves, the rest of the leave delay while it waits, `None` at rest. The
    /// driver sleeps exactly that long, so an idle dock costs no wakeups.
    pub(crate) fn next_wake(&self, now: Instant) -> Option<Duration> {
        if self.moving() {
            Some(STEP)
        } else {
            self.due.map(|due| due.saturating_duration_since(now))
        }
    }
}

/// How far the window's inner side moves toward the edge when fully tucked:
/// all of the dock's width but the strip window, and never more than
/// `TUCK_DISTANCE`. The column slides further, see `content_offset`.
pub(crate) fn tuck_travel(dock_w: f32) -> f32 {
    (dock_w - STRIP_WIDTH).clamp(0., TUCK_DISTANCE)
}

fn clamp_progress(progress: f32) -> f32 {
    if progress.is_nan() {
        0.
    } else {
        progress.clamp(0., 1.)
    }
}

/// The window frame for `progress` (0 shown, 1 tucked): the dock rect shrunk
/// toward its screen edge, down to the strip. The height and `y` never change.
pub(crate) fn tucked_frame(dock: Rect, edge: Edge, progress: f32) -> Rect {
    let w = dock.w - tuck_travel(dock.w) * clamp_progress(progress);
    let x = match edge {
        Edge::Left => dock.x,
        Edge::Right => dock.right() - w,
    };
    Rect::new(x, dock.y, w, dock.h)
}

/// Where the seat column sits inside the shrunken window, so it slides with
/// the edge instead of being squeezed: the column keeps its width and the
/// window clips it. The column slides the dock's whole width, so at full tuck
/// nothing of the rail is left in the strip-wide window (openbot tucks the
/// whole rail off screen); the straight strip bar is all that shows.
pub(crate) fn content_offset(dock_w: f32, edge: Edge, progress: f32) -> f32 {
    let p = clamp_progress(progress);
    match edge {
        Edge::Left => -dock_w * p,
        // The window's inner side already moves by `tuck_travel`.
        Edge::Right => (dock_w - tuck_travel(dock_w)) * p,
    }
}

/// The progress at which a dock that hides when tucked has its column fully
/// outside the window. The spring reaches 1 only at its first crossing, so the
/// column is gone a few frames earlier and a stalled main thread between the
/// last slide frame and the order-out never leaves a sliver on screen.
pub(crate) const OUT_AT: f32 = 0.85;

/// Extra px the column goes past the window's inner side once fully out, as a
/// safety margin, so rounding or a slightly late frame still shows no pixel.
pub(crate) const HIDE_MARGIN_PX: f32 = 2.;

/// Where the seat column sits for a dock with no strip (the window is ordered
/// out when tucked): the visible part of the column shrinks like
/// `dock_w * (1 - q)` on both edges, with q = min(1, p / OUT_AT), so it is
/// entirely outside the window from `OUT_AT` on. On the right edge the window
/// itself shrinks to `dock_w - travel * p`, so the offset is measured from that
/// width; `HIDE_MARGIN_PX * q` (at most 2 px less visible than the left edge)
/// leaves a clear margin once out.
pub(crate) fn hidden_content_offset(dock_w: f32, edge: Edge, progress: f32) -> f32 {
    let p = clamp_progress(progress);
    let q = (p / OUT_AT).min(1.);
    match edge {
        Edge::Left => -dock_w * q,
        Edge::Right => dock_w * q - tuck_travel(dock_w) * p + HIDE_MARGIN_PX * q,
    }
}

/// The window frame and the view pose for a dock planned at `dock`. One place
/// computes both, so a reopened window gets the same pair as a live one.
pub(crate) fn window_look(
    dock: Rect,
    edge: Edge,
    enabled: bool,
    progress: f32,
    strip: bool,
) -> (Rect, TuckPose) {
    let frame = if enabled {
        tucked_frame(dock, edge, progress)
    } else {
        dock
    };
    let pose = TuckPose {
        enabled,
        progress: if enabled {
            clamp_progress(progress)
        } else {
            0.
        },
        edge,
        dock_w: dock.w,
        strip,
    };
    (frame, pose)
}

/// One frame to apply to the dock window.
pub(crate) struct TuckApply {
    handle: WindowHandle<DockView>,
    /// `None` while a drag places the window itself: only the pose changes.
    frame: Option<Rect>,
    /// The display the frame is relative to.
    display: Option<gpui::DisplayId>,
    pose: TuckPose,
}

/// What the controller keeps for auto-hide.
#[derive(Default)]
pub(crate) struct Driver {
    pub(super) state: AutoHide,
    /// Bumped on every kick; a loop of an older generation ends.
    generation: u64,
    /// A panel opened from a seat is open (from the last sync).
    panel_open: bool,
    /// The dock window is ordered out because it rests tucked (the hidden edge).
    pub(super) edge_hidden: bool,
    /// The mouse monitors of the hidden edge; present only while it waits.
    pub(super) edge: Option<EdgeInstall>,
    /// Bumped on every install and removal, so a message of an older watch is dropped.
    edge_gen: u64,
    /// The pointer's rest in the edge zone.
    dwell: Dwell,
    /// The dock was brought back by the monitor and no hover has come from the
    /// window since: the pointer may rest on it without the window knowing.
    revealed: bool,
    /// The watch key whose install failed, so a tucked dock does not retry the
    /// install on every spring step. Cleared when the dock leaves the tuck.
    edge_failed: Option<WatchKey>,
    /// The poses `edge_sync` pushed to the window when it flipped the hidden edge.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) pushed: Vec<TuckPose>,
}

/// The display, the zone relative to it, and the display's global rect with the
/// primary height.
type WatchKey = (DisplayId, Rect, Rect, f32);

/// A running watch of the edge zone, and what it was built for.
pub(super) struct EdgeInstall {
    /// The display, the zone relative to it, and the display's global rect with
    /// the primary height: a layout change makes a new key and so a new watch.
    key: WatchKey,
    _guard: Box<dyn Any>,
    /// The screen-parameters observation, held only while the watch is.
    _screens: Box<dyn Any>,
}

/// What the watch reports to the controller's foreground task.
enum EdgeMsg {
    Pointer(Transition),
    /// The display layout may have changed (rearranged, primary moved).
    Screens,
}

/// Applies a frame and a pose to the dock window.
impl Driver {
    /// The pointer is not over the window any more (it was closed).
    pub(crate) fn pointer_gone(&mut self, now: Instant) {
        self.state.pointer_gone(now);
    }

    /// The dock window is closed: nothing is watched. `edge_hidden` stays, so a
    /// window that reopens tucked is born hidden (it never shows the strip).
    pub(crate) fn window_closed(&mut self) {
        self.disarm();
        self.revealed = false;
    }

    fn disarm(&mut self) {
        if self.edge.take().is_some() {
            self.edge_gen = self.edge_gen.wrapping_add(1);
        }
        self.dwell.reset();
    }
}

fn apply_tuck(next: &TuckApply, cx: &mut App) {
    let pose = next.pose;
    let frame = next.frame;
    let display = next.display;
    let _ = next.handle.update(cx, |view, window, cx| {
        if view.set_tuck(pose) {
            cx.notify();
        }
        if let Some(frame) = frame {
            super::set_window_frame(window, display, frame, cx);
        }
    });
}

enum Tick {
    /// A newer loop took over, or the dock is gone: end this one.
    Stale,
    Idle,
    Apply(TuckApply),
}

impl AgentDock {
    fn reduced_now(cx: &App) -> Reduced {
        Reduced::new(cx.reduce_motion())
    }

    /// The window frame the dock should have now, for `dock` as planned. Used
    /// by a sync, which must not undo a tuck.
    pub(crate) fn autohide_frame(&self, dock: Rect) -> Rect {
        match self.geometry {
            Some(geometry) => self.look(dock, geometry.edge).0,
            None => dock,
        }
    }

    fn look(&self, dock: Rect, edge: Edge) -> (Rect, TuckPose) {
        let state = &self.autohide.state;
        window_look(
            dock,
            edge,
            state.enabled(),
            state.progress(),
            self.strip_shown(),
        )
    }

    /// Whether the view draws the edge strip while tucked. Only a platform that
    /// hides a tucked dock (macOS) slides straight off the edge with no
    /// strip. The exception is a dock that slid out but could not
    /// be hidden (the watch failed to install): the strip is its fallback, so
    /// the dock never becomes invisible and unreachable.
    fn strip_shown(&self) -> bool {
        if !self.platform.hides_when_tucked() {
            return true;
        }
        self.autohide.state.slid_out() && !self.autohide.edge_hidden
    }

    /// How the view should look now. `None` while the dock has no place.
    pub(crate) fn tuck_pose(&self) -> Option<TuckPose> {
        let geometry = self.geometry?;
        Some(self.look(geometry.dock, geometry.edge).1)
    }

    fn tuck_apply(&self) -> Option<TuckApply> {
        let handle = self.window?;
        let geometry = self.geometry?;
        let (frame, pose) = self.look(geometry.dock, geometry.edge);
        Some(TuckApply {
            handle,
            // A drag (or its settle) owns the window frame; a tuck frame would
            // fight it. The sync that ends the drag applies the final frame.
            frame: (!self.drag_busy()).then_some(frame),
            display: geometry.display,
            pose,
        })
    }

    /// The window was closed or ordered out, or comes back: the pointer is not
    /// known to be over it, so the leave delay starts again.
    pub(crate) fn autohide_pointer_gone(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.autohide.state.pointer_gone(now);
        self.autohide_changed(cx);
    }

    /// The hover callback for the dock view. It runs inside the window's own
    /// event, so the controller is updated after it.
    pub(crate) fn hover_sink(&self, cx: &mut Context<Self>) -> HoverSink {
        let controller = cx.weak_entity();
        std::rc::Rc::new(move |hovering, cx| {
            let controller = controller.clone();
            cx.defer(move |cx| {
                let _ = controller.update(cx, |dock, cx| dock.autohide_hover(hovering, cx));
            });
        })
    }

    pub(crate) fn autohide_hover(&mut self, hovering: bool, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let reduced = Self::reduced_now(cx);
        // The window knows where the pointer is now.
        self.autohide.revealed = false;
        if self.autohide.state.set_hovered(hovering, now, reduced) {
            self.autohide_changed(cx);
        }
    }

    /// The Auto-hide setting, from a sync.
    pub(crate) fn autohide_enable(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.autohide.state.set_enabled(enabled, now) {
            self.autohide_changed(cx);
        }
    }

    /// Whether a panel opened from a seat is open, from a sync.
    pub(crate) fn autohide_panel(&mut self, open: bool, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let reduced = Self::reduced_now(cx);
        self.autohide.panel_open = open;
        // A dock being dragged stays shown, like one with a panel open.
        if self
            .autohide
            .state
            .set_blocked(open || self.drag_busy(), now, reduced)
        {
            self.autohide_changed(cx);
        }
    }

    /// A drag started or ended its press: it blocks the tuck like a panel.
    pub(crate) fn autohide_drag_changed(&mut self, cx: &mut Context<Self>) {
        let open = self.autohide.panel_open;
        self.autohide_panel(open, cx);
    }

    /// Whether the pointer is over the shown dock, read from the system.
    fn pointer_over_dock(&self) -> bool {
        let Some(geometry) = self.geometry else {
            return false;
        };
        geometry
            .display
            .and_then(|display| self.platform.pointer_in(display, geometry.dock))
            == Some(true)
    }

    /// Whether the dock window is ordered in: neither another app's full screen
    /// nor a hidden edge has taken it out. The one place that decides it.
    pub(crate) fn dock_visible(&self) -> bool {
        !self.fullscreen_hidden && !self.autohide.edge_hidden
    }

    /// Brings the hidden edge in line with the state: orders the window out
    /// when the dock rests tucked and the pointer watch runs, in when it does
    /// not, and installs or removes the mouse monitors. It is cheap and
    /// idempotent, so every input that may change the answer calls it.
    pub fn edge_sync(&mut self, cx: &mut Context<Self>) {
        let state = &self.autohide.state;
        // The window goes as soon as the slide ends; the spring may still be
        // settling then.
        let tucked = self.platform.hides_when_tucked() && state.enabled() && state.slid_out();
        // The watch runs while tucked, unless another app's full screen already
        // hides the dock. It never runs while the dock is shown.
        let armed = tucked && !self.fullscreen_hidden && self.edge_arm(cx);
        if !armed {
            self.autohide.disarm();
        }
        if !tucked {
            self.autohide.edge_failed = None;
        }
        // Hidden only while something can bring it back: a watch that failed to
        // install leaves the strip, never an unreachable dock.
        let hidden = tucked && (armed || self.fullscreen_hidden);
        if hidden != self.autohide.edge_hidden {
            self.autohide.edge_hidden = hidden;
            // The pose depends on the hidden edge (the strip is the fallback
            // when the dock cannot be hidden), and callers of this sync do not
            // all reapply it: push it first. Both go through the executor in
            // order, so the pose is in place before the window is ordered in.
            self.push_pose(cx);
            if let Some(handle) = self.window {
                self.set_dock_hidden(handle, !self.dock_visible(), cx);
            }
        }
    }

    /// Sends the current pose and frame to the window, deferred like the other
    /// window updates.
    fn push_pose(&mut self, cx: &mut Context<Self>) {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(pose) = self.tuck_pose() {
            self.autohide.pushed.push(pose);
        }
        if let Some(apply) = self.tuck_apply() {
            cx.spawn(async move |_, cx| cx.update(|cx| apply_tuck(&apply, cx)))
                .detach();
        }
    }

    /// Installs the pointer watch for the current zone, or keeps the ones
    /// running when nothing changed. The zone is the rect the strip occupies.
    fn edge_arm(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(geometry) = self.geometry else {
            return false;
        };
        let Some(display) = geometry.display else {
            return false;
        };
        let zone = tucked_frame(geometry.dock, geometry.edge, 1.);
        let Some((global, primary_h)) = self.platform.display_global(display) else {
            return false;
        };
        let key = (display, zone, global, primary_h);
        if self.autohide.edge_failed == Some(key) {
            return false;
        }
        if self
            .autohide
            .edge
            .as_ref()
            .is_some_and(|installed| installed.key == key)
        {
            return true;
        }
        self.autohide.disarm();
        let (tx, rx) = async_channel::unbounded::<EdgeMsg>();
        let pointer_tx = tx.clone();
        let notify: Arc<dyn Fn(Transition) + Send + Sync> = Arc::new(move |transition| {
            let _ = pointer_tx.try_send(EdgeMsg::Pointer(transition));
        });
        let Some(guard) = self.platform.watch_edge(display, zone, notify) else {
            self.autohide.edge_failed = Some(key);
            return false;
        };
        // Without the layout observer a rearranged display would leave the zone
        // stale and the hidden dock unreachable: then the strip stays instead.
        let Some(screens) = self.platform.observe_screens(Box::new(move || {
            let _ = tx.try_send(EdgeMsg::Screens);
        })) else {
            self.autohide.edge_failed = Some(key);
            return false;
        };
        self.autohide.edge_gen = self.autohide.edge_gen.wrapping_add(1);
        let generation = self.autohide.edge_gen;
        self.autohide.edge = Some(EdgeInstall {
            key,
            _guard: guard,
            _screens: screens,
        });
        // Idle until a message arrives; ends when the watch (and with it the
        // sender) is dropped.
        cx.spawn(async move |this, cx| {
            while let Ok(message) = rx.recv().await {
                let now = cx.background_executor().now();
                let Ok(()) = this.update(cx, |dock, cx| {
                    if dock.autohide.edge_gen != generation {
                        return;
                    }
                    match message {
                        EdgeMsg::Pointer(transition) => dock.edge_transition(transition, now, cx),
                        // Rebuilds the watch when the zone's global place moved.
                        EdgeMsg::Screens => dock.edge_sync(cx),
                    }
                }) else {
                    break;
                };
            }
        })
        .detach();
        // A pointer already resting in the zone counts as an entry, so resting
        // at the edge brings the dock back (the monitor itself only reports crossings).
        if self.platform.pointer_in(display, zone) == Some(true) {
            let now = cx.background_executor().now();
            self.edge_transition(Transition::Entered, now, cx);
        }
        true
    }

    /// The pointer entered or left the edge zone. An entry starts the dwell
    /// timer; a leave cancels the dwell.
    pub(crate) fn edge_transition(
        &mut self,
        transition: Transition,
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        if self.autohide.edge.is_none() {
            return;
        }
        self.autohide.dwell.apply(transition, now);
        if transition != Transition::Entered {
            return;
        }
        let generation = self.autohide.edge_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REVEAL_DWELL).await;
            let now = cx.background_executor().now();
            let _ = this.update(cx, |dock, cx| {
                if dock.autohide.edge_gen == generation {
                    dock.edge_dwell_elapsed(now, cx);
                }
            });
        })
        .detach();
    }

    /// The dwell timer fired: reveal the dock if the pointer is still inside.
    fn edge_dwell_elapsed(&mut self, now: Instant, cx: &mut Context<Self>) {
        if !self.autohide.dwell.ready(now) {
            return;
        }
        self.autohide.dwell.reset();
        let reduced = Self::reduced_now(cx);
        if self.autohide.state.reveal(now, reduced) {
            self.autohide.revealed = true;
            self.autohide_changed(cx);
        }
    }

    /// An input changed the state: show the result and start a loop for what
    /// is still to come (a leave delay or a spring).
    pub(crate) fn autohide_changed(&mut self, cx: &mut Context<Self>) {
        self.edge_sync(cx);
        let now = cx.background_executor().now();
        let immediate = self.tuck_apply();
        self.autohide.generation = self.autohide.generation.wrapping_add(1);
        let generation = self.autohide.generation;
        let wanted = self.autohide.state.next_wake(now).is_some();
        // Window updates wait until no entity or window update is on the stack.
        cx.spawn(async move |this, cx| {
            if let Some(immediate) = immediate {
                cx.update(|cx| apply_tuck(&immediate, cx));
            }
            if !wanted {
                return;
            }
            loop {
                let wake = this.update(cx, |dock, cx| {
                    let now = cx.background_executor().now();
                    dock.autohide.state.next_wake(now)
                });
                let Ok(Some(wait)) = wake else {
                    break;
                };
                cx.background_executor().timer(wait).await;
                let now = cx.background_executor().now();
                let Ok(tick) = this.update(cx, |dock, cx| dock.autohide_tick(generation, now, cx))
                else {
                    break;
                };
                match tick {
                    Tick::Stale => break,
                    Tick::Idle => {}
                    Tick::Apply(next) => cx.update(|cx| apply_tuck(&next, cx)),
                }
            }
        })
        .detach();
    }

    fn autohide_tick(&mut self, generation: u64, now: Instant, cx: &mut Context<Self>) -> Tick {
        if generation != self.autohide.generation {
            return Tick::Stale;
        }
        let reduced = Self::reduced_now(cx);
        if self.autohide.revealed && self.autohide.state.tuck_due(now) {
            // A reveal by the monitor, and no hover since: the window may not
            // know the pointer rests on it. Ask the system; if it does, wait
            // another delay instead of tucking under it.
            if self.pointer_over_dock() {
                self.autohide.state.pointer_gone(now);
                return Tick::Idle;
            }
            self.autohide.revealed = false;
        }
        let changed = self.autohide.state.tick(now, reduced);
        // The move may have just come to rest tucked: order the window out.
        self.edge_sync(cx);
        if !changed {
            return Tick::Idle;
        }
        self.tuck_apply().map_or(Tick::Idle, Tick::Apply)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn autohide_phase(&self) -> Phase {
        self.autohide.state.phase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Springs on.
    fn animated() -> Reduced {
        Reduced::new(false)
    }

    /// Reduce motion on: every move jumps to its end.
    fn instant() -> Reduced {
        Reduced::new(true)
    }

    /// A fake clock: the base instant plus milliseconds. Never reads the real one.
    struct Clock(Instant);
    impl Clock {
        fn new() -> Self {
            Self(Instant::now())
        }
        fn at(&self, ms: u64) -> Instant {
            self.0 + Duration::from_millis(ms)
        }
    }

    /// Steps frames of 16 ms from `from` until `until` (inclusive).
    fn run(state: &mut AutoHide, clock: &Clock, from: u64, until: u64, reduced: Reduced) -> u64 {
        let mut t = from;
        while t < until {
            t += 16;
            state.tick(clock.at(t), reduced);
        }
        t
    }

    fn enabled(clock: &Clock) -> AutoHide {
        let mut state = AutoHide::default();
        assert!(state.set_enabled(true, clock.at(0)));
        state
    }

    #[test]
    fn it_is_inert_until_enabled() {
        let clock = Clock::new();
        let mut state = AutoHide::default();
        assert_eq!(state.phase(), Phase::Shown);
        assert_eq!(state.next_wake(clock.at(0)), None);
        assert!(!state.tick(clock.at(10_000), animated()));
        assert!(state.set_hovered(true, clock.at(0), animated()));
        assert!(state.set_hovered(false, clock.at(1), animated()));
        assert_eq!(state.next_wake(clock.at(2)), None);
        assert_eq!(state.phase(), Phase::Shown);
    }

    #[test]
    fn enabling_waits_the_delay_then_tucks_with_a_spring() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        assert_eq!(state.next_wake(clock.at(0)), Some(TUCK_DELAY));
        assert!(!state.tick(clock.at(delay - 1), animated()));
        assert_eq!(state.phase(), Phase::Shown);
        // The delay is up: it starts moving.
        state.tick(clock.at(delay), animated());
        assert_eq!(state.phase(), Phase::Tucking);
        assert_eq!(state.next_wake(clock.at(delay)), Some(STEP));
        assert!(state.tick(clock.at(delay + 16), animated()));
        assert!(state.progress() > 0. && state.progress() < 1.);
        let end = run(&mut state, &clock, delay + 16, delay + 5_000, animated());
        assert_eq!(state.phase(), Phase::Tucked);
        assert_eq!(state.progress(), 1.);
        assert_eq!(state.next_wake(clock.at(end)), None, "no timer at rest");
    }

    #[test]
    fn the_spring_never_pushes_the_frame_outside_zero_to_one() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        let mut t = delay;
        for _ in 0..400 {
            t += 16;
            state.tick(clock.at(t), animated());
            assert!(
                (0. ..=1.).contains(&state.progress()),
                "{}",
                state.progress()
            );
        }
    }

    #[test]
    fn a_hover_during_the_delay_cancels_the_tuck_and_leaving_restarts_it() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        assert!(state.set_hovered(true, clock.at(300), animated()));
        assert_eq!(state.next_wake(clock.at(300)), None);
        assert!(!state.tick(clock.at(5_000), animated()));
        assert_eq!(state.phase(), Phase::Shown);
        // Leaving restarts the whole delay from the leave time.
        assert!(state.set_hovered(false, clock.at(6_000), animated()));
        let delay = TUCK_DELAY.as_millis() as u64;
        assert!(!state.tick(clock.at(6_000 + delay - 1), animated()));
        state.tick(clock.at(6_000 + delay), animated());
        assert_eq!(state.phase(), Phase::Tucking);
    }

    #[test]
    fn hovering_the_strip_untucks_and_leaving_tucks_again() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(delay), animated());
        let t = run(&mut state, &clock, delay, delay + 5_000, animated());
        assert_eq!(state.phase(), Phase::Tucked);
        assert!(state.set_hovered(true, clock.at(t), animated()));
        assert_eq!(state.phase(), Phase::Untucking);
        let t = run(&mut state, &clock, t, t + 5_000, animated());
        assert_eq!(state.phase(), Phase::Shown);
        assert_eq!(state.progress(), 0.);
        assert_eq!(state.next_wake(clock.at(t)), None, "hover keeps it shown");
        assert!(state.set_hovered(false, clock.at(t), animated()));
        state.tick(clock.at(t + delay), animated());
        assert_eq!(state.phase(), Phase::Tucking);
    }

    #[test]
    fn a_hovered_dock_tucks_after_the_leave_and_only_the_strip_brings_it_back() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        assert!(state.set_hovered(true, clock.at(0), animated()));
        let t = run(&mut state, &clock, 0, 2_000, animated());
        assert_eq!(state.phase(), Phase::Shown, "hover keeps it shown");
        assert!(state.set_hovered(false, clock.at(t), animated()));
        let t = run(&mut state, &clock, t, t + delay + 5_000, animated());
        assert_eq!(state.phase(), Phase::Tucked);
        assert_eq!(state.progress(), 1.);
        // Ticks alone never reveal it.
        let t = run(&mut state, &clock, t, t + 5_000, animated());
        assert_eq!(state.phase(), Phase::Tucked);
        assert_eq!(state.progress(), 1.);
        // Hovering the strip does.
        assert!(state.set_hovered(true, clock.at(t), animated()));
        assert_eq!(state.phase(), Phase::Untucking);
        run(&mut state, &clock, t, t + 5_000, animated());
        assert_eq!(state.phase(), Phase::Shown);
    }

    #[test]
    fn hovering_while_it_tucks_turns_it_around() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(delay), animated());
        let t = run(&mut state, &clock, delay, delay + 96, animated());
        assert_eq!(state.phase(), Phase::Tucking);
        let at = state.progress();
        assert!(state.set_hovered(true, clock.at(t), animated()));
        assert_eq!(state.phase(), Phase::Untucking);
        run(&mut state, &clock, t, t + 5_000, animated());
        assert_eq!(state.phase(), Phase::Shown);
        assert!(at > 0.);
    }

    #[test]
    fn an_open_panel_blocks_the_tuck_until_it_closes() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        assert!(state.set_blocked(true, clock.at(10), animated()));
        assert!(!state.tick(clock.at(60_000), animated()));
        assert_eq!(state.phase(), Phase::Shown);
        assert_eq!(state.next_wake(clock.at(60_000)), None);
        // The pointer is away when the panel closes: the delay starts then.
        assert!(state.set_blocked(false, clock.at(60_000), animated()));
        let delay = TUCK_DELAY.as_millis() as u64;
        assert!(!state.tick(clock.at(60_000 + delay - 1), animated()));
        state.tick(clock.at(60_000 + delay), animated());
        assert_eq!(state.phase(), Phase::Tucking);
    }

    #[test]
    fn a_panel_opening_brings_back_a_dock_that_is_tucking_or_tucked() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(delay), animated());
        let t = run(&mut state, &clock, delay, delay + 64, animated());
        assert_eq!(state.phase(), Phase::Tucking);
        state.set_blocked(true, clock.at(t), animated());
        assert_eq!(state.phase(), Phase::Untucking);
        let t = run(&mut state, &clock, t, t + 5_000, animated());
        assert_eq!(state.phase(), Phase::Shown);
        // Unblocked and away: tuck fully, then a panel opening brings it back.
        state.set_blocked(false, clock.at(t), animated());
        let t = run(&mut state, &clock, t, t + delay + 5_000, animated());
        assert_eq!(state.phase(), Phase::Tucked);
        state.set_blocked(true, clock.at(t), animated());
        assert_eq!(state.phase(), Phase::Untucking);
        run(&mut state, &clock, t, t + 5_000, animated());
        assert_eq!(state.phase(), Phase::Shown);
    }

    #[test]
    fn the_slid_out_latch_sets_when_progress_first_reaches_one_and_outlives_the_settle() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        assert!(!state.slid_out());
        state.tick(clock.at(delay), animated());
        let mut t = delay;
        let mut first = None;
        while state.phase() != Phase::Tucked {
            t += 16;
            state.tick(clock.at(t), animated());
            if first.is_none() && state.progress() >= 1. {
                first = Some(t);
                // The spring is still settling, yet the dock is out.
                assert_eq!(state.phase(), Phase::Tucking);
                assert!(state.slid_out());
            } else if first.is_none() {
                assert!(!state.slid_out(), "not before progress reaches 1");
            } else {
                assert!(state.slid_out(), "it stays through the settle");
            }
            assert!(t < delay + 10_000, "the spring settles");
        }
        assert!(first.is_some_and(|f| f < t), "it latched before rest");
        assert!(state.slid_out());
        // A reveal clears it at once, and so does turning auto-hide off.
        assert!(state.reveal(clock.at(t), animated()));
        assert!(!state.slid_out());
        // Untucking: well inside the leave delay it is still not slid out.
        let t = run(&mut state, &clock, t, t + 500, animated());
        assert!(!state.slid_out());
        state.set_hovered(true, clock.at(t), animated());
        let t = run(&mut state, &clock, t, t + 5_000, animated());
        assert_eq!(state.phase(), Phase::Shown);
        state.set_hovered(false, clock.at(t), animated());
        let t = run(&mut state, &clock, t, t + delay + 5_000, animated());
        assert!(state.slid_out());
        state.set_enabled(false, clock.at(t));
        assert!(!state.slid_out());
    }

    #[test]
    fn hover_clears_the_slid_out_latch_while_the_spring_still_settles() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(delay), animated());
        let mut t = delay;
        while state.progress() < 1. {
            t += 16;
            state.tick(clock.at(t), animated());
        }
        assert!(state.slid_out() && state.phase() == Phase::Tucking);
        state.set_hovered(true, clock.at(t), animated());
        assert!(!state.slid_out());
    }

    #[test]
    fn with_reduced_motion_the_tuck_is_slid_out_at_once() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(delay), instant());
        assert_eq!(state.phase(), Phase::Tucked);
        assert!(state.slid_out());
    }

    #[test]
    fn a_dock_without_a_strip_slides_its_column_fully_out_of_the_window() {
        let dock = Rect::new(1396., 300., 44., 600.);
        let (frame, pose) = window_look(dock, Edge::Right, true, 1., false);
        assert!(!pose.strip);
        // The column keeps its dock width; at the end it starts at or past the
        // window's right side, so none of it is inside the window.
        let left = hidden_content_offset(pose.dock_w, Edge::Right, 1.);
        assert!(left >= frame.w + 1., "{left} {}", frame.w);
        let (frame, pose) = window_look(dock, Edge::Left, true, 1., false);
        let left = hidden_content_offset(pose.dock_w, Edge::Left, 1.);
        assert!(left + pose.dock_w <= 0., "{left} {}", frame.w);
        let (_, with_strip) = window_look(dock, Edge::Right, true, 1., true);
        assert!(with_strip.strip);
    }

    #[test]
    fn a_reopened_tucked_dock_gets_the_strip_frame_and_an_enabled_pose() {
        let dock = Rect::new(1396., 300., 44., 600.);
        let (frame, pose) = window_look(dock, Edge::Right, true, 1., true);
        assert_eq!(frame, tucked_frame(dock, Edge::Right, 1.));
        assert_eq!(frame.w, STRIP_WIDTH);
        assert!(pose.enabled && pose.progress == 1. && pose.dock_w == 44.);
        // With the setting off the window is the dock and the pose is inert.
        let (frame, pose) = window_look(dock, Edge::Right, false, 1., true);
        assert_eq!(frame, dock);
        assert!(!pose.enabled && pose.progress == 0.);
    }

    #[test]
    fn a_tucked_dock_still_shows_on_hover_after_its_window_was_reopened() {
        // A display change closes the window and opens another one: the state
        // keeps the tuck, and the first hover of the strip brings the dock back.
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(delay), animated());
        let t = run(&mut state, &clock, delay, delay + 5_000, animated());
        assert_eq!(state.phase(), Phase::Tucked);
        // Close, then open: the pointer is not known to be over the new window.
        state.pointer_gone(clock.at(t));
        state.pointer_gone(clock.at(t));
        assert!(state.enabled());
        assert_eq!(state.phase(), Phase::Tucked);
        assert_eq!(state.progress(), 1.);
        assert_eq!(state.next_wake(clock.at(t)), None, "still at rest");
        assert!(state.set_hovered(true, clock.at(t + 1), animated()));
        assert_eq!(state.phase(), Phase::Untucking);
        run(&mut state, &clock, t + 1, t + 5_000, animated());
        assert_eq!(state.phase(), Phase::Shown);
    }

    #[test]
    fn a_dock_hidden_while_hovered_tucks_after_it_returns() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        state.set_hovered(true, clock.at(10), animated());
        assert_eq!(state.next_wake(clock.at(10)), None);
        // The window was ordered out: no leave event comes. It returns later.
        state.pointer_gone(clock.at(9_000));
        let delay = TUCK_DELAY.as_millis() as u64;
        assert!(!state.tick(clock.at(9_000 + delay - 1), animated()));
        state.tick(clock.at(9_000 + delay), animated());
        assert_eq!(state.phase(), Phase::Tucking);
    }

    #[test]
    fn a_hover_seen_while_the_setting_was_off_does_not_stick() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        state.set_hovered(true, clock.at(10), animated());
        state.set_enabled(false, clock.at(20));
        state.set_enabled(true, clock.at(30));
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(30 + delay), animated());
        assert_eq!(state.phase(), Phase::Tucking);
    }

    #[test]
    fn reduce_motion_turning_on_mid_move_finishes_the_move() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(delay), animated());
        let t = run(&mut state, &clock, delay, delay + 48, animated());
        assert_eq!(state.phase(), Phase::Tucking);
        assert!(state.tick(clock.at(t + 16), instant()));
        assert_eq!(state.phase(), Phase::Tucked);
        assert_eq!(state.progress(), 1.);
    }

    #[test]
    fn turning_the_setting_off_shows_the_dock_at_once() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(delay), animated());
        let t = run(&mut state, &clock, delay, delay + 5_000, animated());
        assert_eq!(state.phase(), Phase::Tucked);
        assert!(state.set_enabled(false, clock.at(t)));
        assert_eq!(state.phase(), Phase::Shown);
        assert_eq!(state.progress(), 0.);
        assert_eq!(state.next_wake(clock.at(t)), None);
        assert!(!state.set_enabled(false, clock.at(t)), "no change");
    }

    #[test]
    fn turning_the_setting_off_cancels_a_pending_tuck() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        state.set_enabled(false, clock.at(100));
        assert!(!state.tick(clock.at(60_000), animated()));
        assert_eq!(state.phase(), Phase::Shown);
    }

    #[test]
    fn reduced_motion_tucks_and_untucks_instantly() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        // The leave delay still applies; the move itself does not animate.
        assert!(!state.tick(clock.at(delay - 1), instant()));
        assert!(state.tick(clock.at(delay), instant()));
        assert_eq!(state.phase(), Phase::Tucked);
        assert_eq!(state.progress(), 1.);
        assert_eq!(state.next_wake(clock.at(delay)), None);
        assert!(state.set_hovered(true, clock.at(delay + 5), instant()));
        assert_eq!(state.phase(), Phase::Shown);
        assert_eq!(state.progress(), 0.);
    }

    #[test]
    fn frames_shrink_toward_the_right_edge() {
        let dock = Rect::new(1396., 300., 44., 600.);
        assert_eq!(tucked_frame(dock, Edge::Right, 0.), dock);
        let tucked = tucked_frame(dock, Edge::Right, 1.);
        assert_eq!(
            tucked,
            Rect::new(1440. - STRIP_WIDTH, 300., STRIP_WIDTH, 600.)
        );
        let half = tucked_frame(dock, Edge::Right, 0.5);
        assert_eq!(half.right(), dock.right(), "the screen edge never moves");
        assert!(half.w < dock.w && half.w > STRIP_WIDTH);
    }

    #[test]
    fn frames_shrink_toward_the_left_edge() {
        let dock = Rect::new(0., 100., 44., 400.);
        assert_eq!(tucked_frame(dock, Edge::Left, 0.), dock);
        assert_eq!(
            tucked_frame(dock, Edge::Left, 1.),
            Rect::new(0., 100., STRIP_WIDTH, 400.)
        );
    }

    #[test]
    fn the_tucked_frame_is_only_the_strip() {
        // Option C: nothing outside the strip belongs to the window, so a
        // click there reaches the app below.
        for scale in [0.7_f32, 1., 1.4] {
            let dock = Rect::new(1440. - 44. * scale, 50., 44. * scale, 500.);
            for edge in [Edge::Left, Edge::Right] {
                let frame = tucked_frame(dock, edge, 1.);
                assert_eq!(frame.w, STRIP_WIDTH);
                assert_eq!((frame.y, frame.h), (dock.y, dock.h));
                assert!(dock.contains_rect(&frame));
            }
        }
    }

    #[test]
    fn progress_outside_the_range_is_clamped_and_nan_means_shown() {
        let dock = Rect::new(1396., 0., 44., 100.);
        assert_eq!(tucked_frame(dock, Edge::Right, -3.), dock);
        assert_eq!(
            tucked_frame(dock, Edge::Right, 7.),
            tucked_frame(dock, Edge::Right, 1.)
        );
        assert_eq!(tucked_frame(dock, Edge::Right, f32::NAN), dock);
    }

    #[test]
    fn a_dock_no_wider_than_the_strip_does_not_move() {
        let dock = Rect::new(100., 0., STRIP_WIDTH - 1., 100.);
        assert_eq!(tuck_travel(dock.w), 0.);
        assert_eq!(tucked_frame(dock, Edge::Right, 1.), dock);
        // And the travel never passes the reference distance.
        assert_eq!(tuck_travel(10_000.), TUCK_DISTANCE);
    }

    #[test]
    fn a_tucked_window_keeps_its_outer_edge_on_the_screen_edge_at_every_scale() {
        use super::super::placement::dock_rect;
        let work = Rect::new(0., 25., 1440., 805.);
        for scale in [0.7_f32, 1., 1.15, 1.4] {
            for p in [0., 0.3, 1.] {
                let right = dock_rect(work, Edge::Right, 0.5, 3, scale);
                let frame = tucked_frame(right, Edge::Right, p);
                assert_eq!(frame.right(), work.right(), "right {scale} {p}");
                assert_eq!((frame.y, frame.h), (right.y, right.h));
                let left = dock_rect(work, Edge::Left, 0.5, 3, scale);
                assert_eq!(
                    tucked_frame(left, Edge::Left, p).x,
                    work.x,
                    "left {scale} {p}"
                );
            }
        }
    }

    #[test]
    fn the_column_keeps_its_width_and_slides_fully_out_of_the_window() {
        let w = 64.;
        assert_eq!(content_offset(w, Edge::Left, 0.), 0.);
        assert_eq!(content_offset(w, Edge::Right, 0.), 0.);
        // Fully tucked: the whole dock width past the screen edge.
        assert_eq!(content_offset(w, Edge::Left, 1.), -w);
        assert_eq!(content_offset(w, Edge::Right, 1.), STRIP_WIDTH);
        for edge in [Edge::Left, Edge::Right] {
            let dock = Rect::new(if edge == Edge::Left { 0. } else { 1440. - w }, 0., w, 100.);
            for p in [0.25, 0.5, 0.75, 1.] {
                let frame = tucked_frame(dock, edge, p);
                let off = content_offset(w, edge, p);
                // The column's screen position: it moved `p` of its width
                // toward the edge, so none of it is inside the window at p = 1.
                let col_x = frame.x + off;
                let moved = match edge {
                    Edge::Left => dock.x - col_x,
                    Edge::Right => col_x - dock.x,
                };
                assert!((moved - w * p).abs() < 1e-3, "{edge:?} {p}: {moved}");
                let visible = ((col_x + w).min(frame.right()) - col_x.max(frame.x)).max(0.);
                if p == 1. {
                    assert_eq!(visible, 0., "{edge:?}: nothing of the rail shows");
                }
            }
        }
    }

    const TEST_SAMPLES_BEFORE_OUT_AT: usize = 50;

    /// How much of the column shows inside the window (px).
    fn visible_column(dock_w: f32, frame: Rect, off: f32) -> f32 {
        let col_x = frame.x + off;
        ((col_x + dock_w).min(frame.right()) - col_x.max(frame.x)).max(0.)
    }

    fn dock_at(edge: Edge, w: f32) -> Rect {
        Rect::new(if edge == Edge::Left { 0. } else { 1440. - w }, 0., w, 100.)
    }

    #[test]
    fn without_a_strip_the_column_is_fully_outside_the_window_from_out_at_on() {
        for edge in [Edge::Left, Edge::Right] {
            for scale in [0.7_f32, 1., 1.4] {
                let w = crate::agent_dock::placement::DOCK_W * scale;
                let dock = dock_at(edge, w);
                assert_eq!(hidden_content_offset(w, edge, 0.), 0.);
                for i in 0..=100 {
                    let p = OUT_AT + (1. - OUT_AT) * i as f32 / 100.;
                    let frame = tucked_frame(dock, edge, p);
                    let off = hidden_content_offset(w, edge, p);
                    assert_eq!(visible_column(w, frame, off), 0., "{edge:?} {scale} {p}");
                }
                // Up to OUT_AT it slides monotonically and never past out (after it the
                // right offset follows the shrinking window, checked above).
                let mut last = 0.;
                for i in 0..=100 {
                    let off = hidden_content_offset(w, edge, OUT_AT * i as f32 / 100.).abs();
                    assert!(off + 1e-3 >= last && off <= w + HIDE_MARGIN_PX + 1e-3);
                    last = off;
                }
            }
        }
    }

    #[test]
    fn with_a_strip_the_column_offsets_are_unchanged() {
        let w = 64.;
        let travel = tuck_travel(w);
        for p in [0., 0.3, 0.6, 1.] {
            assert_eq!(content_offset(w, Edge::Left, p), -w * p);
            assert_eq!(content_offset(w, Edge::Right, p), (w - travel) * p);
        }
    }

    #[test]
    fn the_column_is_fully_out_on_every_spring_step_from_out_at_to_the_latch() {
        for edge in [Edge::Left, Edge::Right] {
            for scale in [0.7_f32, 0.85, 1., 1.2, 1.4] {
                let w = crate::agent_dock::placement::DOCK_W * scale;
                let dock = dock_at(edge, w);
                let mut s = SpringState { pos: 0., vel: 0. };
                let mut out_steps = 0;
                let mut steps = 0;
                // Each step is one drawn frame; the loop ends at the latch
                // (progress first reaching 1), whose own frame is not drawn.
                loop {
                    s = super::super::ghost::spring_step(s, 1., TUCK, 0.016);
                    steps += 1;
                    assert!(steps < 200, "the spring never reached 1");
                    if s.pos >= 1. {
                        break;
                    }
                    let frame = tucked_frame(dock, edge, s.pos);
                    let off = hidden_content_offset(w, edge, s.pos);
                    if s.pos >= OUT_AT {
                        out_steps += 1;
                        let seen = visible_column(w, frame, off);
                        assert_eq!(seen, 0., "{edge:?} {scale} {}", s.pos);
                    }
                }
                assert!(out_steps >= 2, "{edge:?} {scale}: {out_steps}");
            }
        }
    }

    #[test]
    fn both_edges_show_the_same_column_width_within_the_margin_before_out_at() {
        for scale in [0.7_f32, 1., 1.4] {
            let w = crate::agent_dock::placement::DOCK_W * scale;
            for i in 0..TEST_SAMPLES_BEFORE_OUT_AT {
                let p = OUT_AT * i as f32 / TEST_SAMPLES_BEFORE_OUT_AT as f32;
                let seen = |edge| {
                    let dock = dock_at(edge, w);
                    let frame = tucked_frame(dock, edge, p);
                    visible_column(w, frame, hidden_content_offset(w, edge, p))
                };
                let (l, r) = (seen(Edge::Left), seen(Edge::Right));
                assert!(
                    (l - r).abs() <= HIDE_MARGIN_PX + 1e-3,
                    "{scale} {p}: {l} {r}"
                );
            }
            // Once out, the right edge has at least 1 px of margin.
            let frame = tucked_frame(dock_at(Edge::Right, w), Edge::Right, OUT_AT);
            let off = hidden_content_offset(w, Edge::Right, OUT_AT);
            assert!(off >= frame.w + 1., "{scale}: {off} {}", frame.w);
        }
    }

    /// A dock that came to rest tucked at `t`, with the time it got there.
    fn rested(clock: &Clock) -> (AutoHide, u64) {
        let mut state = enabled(clock);
        let delay = TUCK_DELAY.as_millis() as u64;
        state.tick(clock.at(delay), animated());
        let t = run(&mut state, clock, delay, delay + 5_000, animated());
        assert_eq!(state.phase(), Phase::Tucked);
        (state, t)
    }

    #[test]
    fn a_reveal_brings_a_tucked_dock_back_and_it_tucks_again_when_no_hover_comes() {
        let clock = Clock::new();
        let (mut state, t) = rested(&clock);
        assert!(state.reveal(clock.at(t), animated()));
        assert_eq!(state.phase(), Phase::Untucking);
        // The dock comes out (the spring gets near 0 well before the delay is
        // up), then the leave delay tucks it again with no hover to stop it.
        let mut least = 1_f32;
        let mut at = t;
        while at < t + 5_000 {
            at += 16;
            state.tick(clock.at(at), animated());
            least = least.min(state.progress());
        }
        assert!(least < 0.05, "it came out: {least}");
        assert_eq!(state.phase(), Phase::Tucked, "not stuck revealed");
    }

    #[test]
    fn a_hover_after_a_reveal_keeps_the_dock_until_the_pointer_leaves() {
        let clock = Clock::new();
        let (mut state, t) = rested(&clock);
        state.reveal(clock.at(t), animated());
        assert!(state.set_hovered(true, clock.at(t + 100), animated()));
        let t = run(&mut state, &clock, t, t + 5_000, animated());
        assert_eq!(state.phase(), Phase::Shown, "the hover cancelled the tuck");
        assert_eq!(state.next_wake(clock.at(t)), None);
        assert!(state.set_hovered(false, clock.at(t), animated()));
        run(
            &mut state,
            &clock,
            t,
            t + TUCK_DELAY.as_millis() as u64 + 5_000,
            animated(),
        );
        assert_eq!(state.phase(), Phase::Tucked);
    }

    #[test]
    fn a_reveal_does_nothing_unless_the_dock_is_tucked() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        assert!(!state.reveal(clock.at(1), animated()), "shown");
        assert_eq!(state.phase(), Phase::Shown);
        let mut off = AutoHide::default();
        assert!(!off.reveal(clock.at(1), animated()), "auto-hide off");
    }

    #[test]
    fn a_reveal_with_reduced_motion_is_instant_and_still_tucks_after_the_delay() {
        let clock = Clock::new();
        let (mut state, t) = rested(&clock);
        assert!(state.reveal(clock.at(t), instant()));
        assert_eq!(state.phase(), Phase::Shown);
        assert_eq!(state.progress(), 0.);
        let delay = TUCK_DELAY.as_millis() as u64;
        assert!(!state.tick(clock.at(t + delay - 1), instant()));
        assert!(state.tick(clock.at(t + delay), instant()));
        assert_eq!(state.phase(), Phase::Tucked);
    }

    #[test]
    fn the_tuck_starts_900_ms_after_the_pointer_left() {
        let clock = Clock::new();
        let mut state = enabled(&clock);
        state.set_hovered(true, clock.at(100), animated());
        state.set_hovered(false, clock.at(1_000), animated());
        assert!(!state.tick(clock.at(1_899), animated()), "899 ms: not yet");
        assert_eq!(state.phase(), Phase::Shown);
        state.tick(clock.at(1_900), animated());
        assert_eq!(state.phase(), Phase::Tucking, "900 ms: it tucks");
    }
}
