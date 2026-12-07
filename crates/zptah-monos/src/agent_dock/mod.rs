//! The Agent Dock: an always-visible edge dock for the Monos (spec
//! `docs/superpowers/specs/2026-12-02-agent-dock.md`). This step holds the pure
//! logic, the platform window layer and the dock window with its seats and
//! badges, the panel and ghost (step 5) and the seat springs (step 6).
// Some pure helpers wait for the later steps; until then only the tests use them.
#![allow(dead_code)]

pub mod autohide;
pub use crate::prefs::displays;
pub(crate) mod drag;
pub(crate) mod edge_strip;
#[cfg(any(test, feature = "test-support"))]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
pub mod edge_tests;
pub mod edge_watch;
pub(crate) mod feed;
pub(crate) mod fullscreen;
pub mod ghost;
pub(crate) mod hover_card;
pub(crate) mod look;
pub(crate) mod menu;
pub mod model;
pub(crate) mod motion;
pub(crate) mod neck;
pub use crate::prefs::placement;
pub mod platform;
pub(crate) mod screen_frame;
pub mod settings;
pub(crate) mod settings_page;
pub(crate) mod shape_view;
pub use crate::conversation::status;
pub(crate) mod strings;
pub mod view;

use crate::monos::{DockOpen, DockPlacement, Monos, Placement};
use displays::{DisplayId, DisplayInfo, DisplayKey};
use feed::{DockSnapshot, Plan};
pub use ghost::{Direction, Frame, PanelMotion};
use gpui::{
    App, AppContext, Bounds, Context, Entity, ScrollHandle, Subscription, WeakEntity, WindowBounds,
    WindowHandle, WindowKind, WindowOptions, point, px, size,
};
pub use hover_card::HoverEvent;
pub use model::{DockPresentation, SeatId, build_presentation};
use motion::{CONTENT_SLIDE_PX, Reduced};
use placement::{Edge, Rect, panel_rect, seat_rect};

/// How far a seat column is scrolled, in px, from its handle's offset (0 at
/// the top, negative while the column is scrolled down) and its maximum. Never
/// outside `0..=max`: a stale offset from before a shrink must not shift a seat.
fn scrolled_px(offset_y: f32, max_y: f32) -> f32 {
    (-offset_y).clamp(0., max_y.max(0.))
}

/// The scroll that shows the seat at `index` of `seat_count` in the dock of
/// `geometry`, starting from `current`.
fn reveal_target(geometry: &Geometry, seat_count: usize, index: usize, current: f32) -> f32 {
    let view_h = placement::seat_view_height(geometry.dock.h, geometry.scale);
    let content_h = placement::seat_content_height(seat_count, geometry.scale);
    let max = placement::max_scroll(content_h, view_h);
    placement::scroll_to_reveal(current, index, geometry.scale, view_h, max)
}

/// The rects of a seat's panel: the seat at slot `index` (the column's scroll
/// included) and the panel beside it.
fn seat_and_panel(geometry: &Geometry, index: f32, scroll_px: f32) -> (Rect, Rect) {
    let seat = seat_rect(geometry.dock, index, geometry.scale, scroll_px);
    (
        seat,
        panel_rect(geometry.work, shape_span(geometry), seat, geometry.edge),
    )
}

/// The seat's rect where the user sees it now: at its drawn (fractional while
/// it moves) slot, or at `final_index` when it has not been drawn yet.
fn drawn_seat_rect(
    geometry: &Geometry,
    drawn: &std::collections::HashMap<String, f32>,
    key: &str,
    final_index: usize,
    scroll_px: f32,
) -> Rect {
    let index = drawn.get(key).copied().unwrap_or(final_index as f32);
    seat_rect(geometry.dock, index, geometry.scale, scroll_px)
}
pub use platform::{DockWindowOptions, DockWindowPlatform};
use view::{DockAction, DockView};

const APP_ID: &str = "app.zptah.desktop.agent-dock";
const GHOST_APP_ID: &str = "app.zptah.desktop.agent-dock-ghost";
/// How often the panel animation steps while it runs (about 60 fps).
const STEP: std::time::Duration = std::time::Duration::from_millis(16);
/// One re-check this long after a Space or app change (10.5).
const FULLSCREEN_RECHECK: std::time::Duration = std::time::Duration::from_millis(700);
/// A step never advances the animation by more than this, so a stalled main
/// thread does not make the panel jump.
const MAX_STEP_SECS: f32 = 0.1;

/// Where the dock sits now, as the panel placement needs it.
#[derive(Clone, Copy, Debug)]
struct Geometry {
    dock: Rect,
    work: Rect,
    edge: Edge,
    scale: f32,
    display: Option<gpui::DisplayId>,
}

/// The seat whose panel the dock opened, and the motion of that panel.
struct OpenPanel {
    seat: SeatId,
    motion: PanelMotion,
    /// The final rect of the real panel; the slide is relative to it.
    place: Rect,
    /// The display `place` is relative to: the dock's when the panel opened.
    display: Option<gpui::DisplayId>,
}

/// What becomes of the dock's panel while the dock moves to another display.
enum PanelCarry {
    /// No panel is open: nothing to do.
    Stay,
    /// The panel rests open: it follows its seat to the new display.
    Follow(SeatId, PanelMotion),
    /// The panel is animating: it is hidden.
    Hide,
}

/// What one animation step applies to the windows.
pub(crate) struct Step {
    frame: Frame,
    ghost: Option<WindowHandle<shape_view::GhostView>>,
    /// Show (true) or hide (false) the ghost window, when that changed.
    ghost_visible: Option<bool>,
    panel: Option<WindowHandle<crate::monos::Floating>>,
    place: Rect,
    /// The display `place` and the ghost frame are relative to.
    display: Option<gpui::DisplayId>,
    /// Nothing more to step: the driver stops.
    finished: bool,
}

/// The controller: owns the dock window, rebuilds the presentation when the
/// `Monos` entity or the displays change (5.2, no IPC).
pub struct AgentDock {
    monos: WeakEntity<Monos>,
    platform: Box<dyn DockWindowPlatform>,
    last: Option<DockSnapshot>,
    presentation: DockPresentation,
    main_display: Option<gpui::DisplayId>,
    window: Option<WindowHandle<DockView>>,
    /// The seat column's scroll position, shared with the dock view.
    scroll: ScrollHandle,
    /// The slot each seat is drawn at now, published by the dock view.
    drawn: view::DrawnSeats,
    /// The ghost frame's window (8.2), created and closed with the dock.
    ghost: Option<WindowHandle<shape_view::GhostView>>,
    ghost_shown: bool,
    /// The hover card (10.6): its machine and its helper window.
    hover: hover_card::HoverCard,
    geometry: Option<Geometry>,
    panel: Option<OpenPanel>,
    /// A step loop is running (only while a panel animates).
    driving: bool,
    /// Bumped whenever a step loop starts or the panel state is reset; a loop
    /// whose generation is stale ends, so two loops never run together.
    drive_gen: u64,
    last_step: Option<std::time::Instant>,
    capture_hidden: bool,
    /// The dock is ordered out because another app is full screen (10.5).
    fullscreen_hidden: bool,
    /// Keeps the Space and app change notifications; present only while the
    /// dock window is open and the setting is on. No timer runs for it.
    fullscreen_watch: Option<Box<dyn std::any::Any>>,
    /// Auto-hide: the tuck state machine and its loop (spec 9, 10.3).
    autohide: autohide::Driver,
    /// The display the window was opened on; a change reopens it.
    window_display: Option<gpui::DisplayId>,
    /// What the last placement was computed from.
    last_displays: Vec<DisplayInfo>,
    last_main: Option<gpui::DisplayId>,
    /// A coalesced sync is already queued (chat observers fire per token).
    sync_queued: bool,
    chat_subscriptions: std::collections::HashMap<String, Subscription>,
    subscriptions: Vec<Subscription>,
    /// A drag along the edge, from the press until the dock rests (7.3).
    drag: drag::DragState,
}

fn rect_of(bounds: Bounds<gpui::Pixels>) -> Rect {
    Rect::new(
        bounds.origin.x.as_f32(),
        bounds.origin.y.as_f32(),
        bounds.size.width.as_f32(),
        bounds.size.height.as_f32(),
    )
}

/// The connected displays as the pure model sees them. A `DisplayInfo` id is
/// the index into the returned GPUI ids.
pub fn display_infos(cx: &App) -> (Vec<gpui::DisplayId>, Vec<DisplayInfo>) {
    let primary = cx.primary_display().map(|d| d.id());
    let displays = cx.displays();
    let ids = displays.iter().map(|d| d.id()).collect();
    let infos = displays
        .iter()
        .enumerate()
        .map(|(index, d)| {
            let bounds = rect_of(d.bounds());
            DisplayInfo {
                id: index as DisplayId,
                key: DisplayKey {
                    uuid: d.uuid().ok().map(|u| u.to_string()),
                    bounds,
                },
                bounds,
                visible_bounds: rect_of(d.visible_bounds()),
                primary: Some(d.id()) == primary,
            }
        })
        .collect();
    (ids, infos)
}

impl AgentDock {
    pub fn new(monos: &Entity<Monos>, cx: &mut Context<Self>) -> Self {
        let weak = cx.weak_entity();
        let displays = cx.observe_displays(move |_, cx| {
            let _ = weak.update(cx, |this, cx| this.sync(cx));
        });
        let observe = cx.observe(monos, |this, _, cx| this.sync(cx));
        // The first sync waits until the `Monos` update that created us ends.
        Self::sync_later(cx);
        Self {
            monos: monos.downgrade(),
            platform: platform::platform(),
            last: None,
            presentation: DockPresentation::default(),
            main_display: None,
            window: None,
            scroll: ScrollHandle::new(),
            drawn: Default::default(),
            ghost: None,
            ghost_shown: false,
            hover: Default::default(),
            geometry: None,
            panel: None,
            driving: false,
            drive_gen: 0,
            last_step: None,
            capture_hidden: false,
            fullscreen_hidden: false,
            fullscreen_watch: None,
            autohide: Default::default(),
            window_display: None,
            last_displays: Vec::new(),
            last_main: None,
            sync_queued: false,
            chat_subscriptions: Default::default(),
            subscriptions: vec![displays, observe],
            drag: Default::default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn window(&self) -> Option<WindowHandle<DockView>> {
        self.window
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn main_display(&self) -> Option<gpui::DisplayId> {
        self.main_display
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn presentation(&self) -> &DockPresentation {
        &self.presentation
    }

    /// Syncs once the current update, which may hold `Monos`, is over.
    fn sync_later(cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |this, cx| this.sync(cx));
        });
    }

    /// The display of the main zptah window (D6 "Follow the main window").
    pub(crate) fn set_main_display(&mut self, id: Option<gpui::DisplayId>, cx: &mut Context<Self>) {
        if self.main_display != id {
            self.main_display = id;
            // Not inside the `Monos` update that is calling us.
            Self::sync_later(cx);
        }
    }

    /// Closes the window and drops the observers (the dock is off, D10).
    pub(crate) fn shutdown(&mut self, cx: &mut Context<Self>) {
        self.subscriptions.clear();
        self.chat_subscriptions.clear();
        self.reset_panel(cx);
        self.close(cx);
        self.geometry = None;
    }

    fn close(&mut self, cx: &mut App) {
        let had_window = self.window.is_some();
        if had_window {
            self.reset_panel(cx);
        }
        self.close_hover_card(cx);
        if let Some(handle) = self.window.take() {
            // The window leaves the excluded set with it (11.1).
            crate::pulse::include_window(handle.window_id(), cx);
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        self.window_display = None;
        // No leave event comes for a closed window: the pointer is not over it.
        let now = cx.background_executor().now();
        self.autohide.pointer_gone(now);
        // A new window opens visible, and nothing is watched while there is none.
        self.fullscreen_hidden = false;
        self.autohide.window_closed();
        self.fullscreen_watch = None;
        if had_window {
            self.geometry = None;
        }
    }

    /// Closes the ghost window, if any, and its pulse exclusion.
    fn close_ghost(&mut self, cx: &mut App) {
        if let Some(ghost) = self.ghost.take() {
            crate::pulse::include_window(ghost.window_id(), cx);
            let _ = ghost.update(cx, |_, window, _| window.remove_window());
        }
        self.ghost_shown = false;
    }

    /// Ends the panel animation where it is: the real panel is opaque and in
    /// place again, the ghost is gone. Never leaves a transparent panel behind.
    fn reset_panel(&mut self, cx: &mut App) {
        let was_open = self.panel.take();
        self.driving = false;
        // Any step loop still waiting on its timer ends at its next wake.
        self.drive_gen = self.drive_gen.wrapping_add(1);
        self.last_step = None;
        self.close_ghost(cx);
        let (Some(open), Some(monos)) = (was_open, self.monos.upgrade()) else {
            return;
        };
        let panel = monos.read(cx).dock_panel_handle();
        let place = open.place;
        let display = open.display;
        // Window updates wait until no update is on the stack.
        cx.defer(move |cx| {
            if let Some(panel) = panel {
                let _ = panel.update(cx, |view, window, cx| {
                    let platform = platform::platform();
                    platform.set_alpha(window, 1.);
                    platform.set_origin(window, display, place.x, place.y);
                    view.set_content(1., (0., 0.), cx);
                });
            }
        });
    }

    /// Rebuilds the presentation and brings the window in line with it.
    fn sync(&mut self, cx: &mut Context<Self>) {
        self.sync_inner(cx);
        self.refresh_resting(cx);
    }

    /// Shows `scene` in the ghost window (`None` hides it) with one step, no
    /// timer: the window is touched only now.
    fn push_scene(&mut self, scene: Option<neck::Scene>, cx: &mut Context<Self>) {
        let Some(ghost) = self.ghost else {
            return;
        };
        let visible = scene.is_some();
        let ghost_visible = self.ghost_visibility(visible);
        let step = Step {
            frame: Frame {
                ghost: None,
                ghost_visible: visible,
                scene,
                panel_alpha: 1.,
                content_alpha: 1.,
                panel_offset: (0., 0.),
                window_slide: false,
                move_panel: false,
                done: true,
            },
            ghost: Some(ghost),
            ghost_visible,
            panel: None,
            place: Rect::default(),
            display: self.geometry.and_then(|g| g.display),
            finished: true,
        };
        cx.defer(move |cx| apply_step(&step, cx));
    }

    /// Records whether the ghost should be up and returns the show or hide to
    /// apply, if it changed. It never shows the ghost while the dock is hidden
    /// for a full-screen app; `set_dock_hidden` shows it again on restore.
    fn ghost_visibility(&mut self, visible: bool) -> Option<bool> {
        let change = (visible != self.ghost_shown).then_some(visible);
        self.ghost_shown = visible;
        change.filter(|v| !(*v && self.fullscreen_hidden))
    }

    /// The panel the dock opened is gone (another path closed it): no neck.
    fn forget_panel(&mut self, cx: &mut Context<Self>) {
        if self.panel.take().is_some() {
            self.push_scene(None, cx);
            // A partial chat opacity must not outlive the panel's animation.
            let handle = self
                .monos
                .upgrade()
                .and_then(|monos| monos.read(cx).dock_panel_handle());
            if let Some(handle) = handle {
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |view, _, cx| view.set_content(1., (0., 0.), cx));
                });
            }
        }
    }

    /// Keeps the neck of a resting panel in line with its seat after a sync:
    /// one scene push when something changed, nothing while nothing moved.
    fn refresh_resting(&mut self, cx: &mut Context<Self>) {
        if self.panel.is_none() || self.driving {
            return;
        }
        let shown = self
            .monos
            .upgrade()
            .and_then(|monos| monos.read(cx).dock_panel_shown(cx));
        if shown.is_none() {
            self.forget_panel(cx);
            return;
        }
        let seat_now = self.panel.as_ref().and_then(|open| {
            let geometry = self.geometry?;
            let key = feed::failure_key(&open.seat);
            let index = self
                .presentation
                .seats
                .iter()
                .position(|s| feed::failure_key(&s.id) == key)?;
            let rect = drawn_seat_rect(
                &geometry,
                &self.drawn.borrow(),
                &key,
                index,
                self.scroll_px(),
            );
            geometry.dock.contains_rect(&rect).then_some(rect)
        });
        let reduce = cx.reduce_motion();
        let span = self.geometry.as_ref().map(shape_span);
        let Some(open) = self.panel.as_mut() else {
            return;
        };
        // A new span (a seat below was deleted) changes the neck's thickness
        // even when the open seat did not move.
        let span_changed = span.is_some_and(|span| open.motion.set_shape_span(span));
        let moved = seat_now.is_none_or(|now| ghost::rect_distance(now, open.motion.seat()) >= 1.);
        let hide = seat_now.is_none();
        if !moved
            && !span_changed
            && hide == open.motion.neck_hidden()
            && !(reduce && !open.motion.is_reduced())
        {
            return;
        }
        if reduce {
            open.motion.reduce();
        }
        if let Some(now) = seat_now {
            open.motion.retarget_seat(now);
        }
        open.motion.set_neck_hidden(hide);
        let scene = open.motion.resting_scene();
        self.push_scene(scene, cx);
    }

    fn sync_inner(&mut self, cx: &mut Context<Self>) {
        if self.subscriptions.is_empty() {
            return;
        }
        let Some(monos) = self.monos.upgrade() else {
            self.close(cx);
            return;
        };
        self.watch_chats(&monos, cx);
        let panel_open = self.panel.is_some() || monos.read(cx).dock_panel_shown(cx).is_some();
        self.autohide_panel(panel_open, cx);
        let snapshot = monos.read(cx).dock_snapshot(cx);
        let (ids, infos) = display_infos(cx);
        if self.last.as_ref() == Some(&snapshot)
            && self.window.is_some()
            && self.last_displays == infos
            && self.last_main == self.main_display
        {
            return;
        }
        let layout_changed = self.last_displays != infos;
        self.last_displays = infos.clone();
        self.last_main = self.main_display;
        let prefs = snapshot.prefs.clone();
        let (chief, inputs) = feed::seat_inputs(&snapshot);
        self.presentation = build_presentation(snapshot.monos_enabled, &inputs, chief);
        self.last = Some(snapshot);
        let main = self
            .main_display
            .and_then(|id| ids.iter().position(|d| *d == id))
            .map(|i| i as DisplayId);
        let plan = (prefs.agent_dock && self.platform.supported())
            .then(|| feed::plan(&prefs, &infos, main, self.presentation.seats.len()))
            .flatten();
        let Some(plan) = plan else {
            self.close(cx);
            return;
        };
        let display = ids.get(plan.display as usize).copied();
        let geometry = Geometry {
            dock: plan.rect,
            work: infos
                .iter()
                .find(|d| d.id == plan.display)
                .map_or(plan.rect, |d| d.visible_bounds),
            edge: prefs.agent_dock_edge,
            scale: prefs.scale(),
            display,
        };
        self.geometry = Some(geometry);
        self.autohide_enable(prefs.agent_dock_autohide, cx);
        // The geometry may have changed with no tuck change.
        self.edge_sync(cx);
        // The rect is relative to its display, so another display reopens.
        // A panel that rests open follows the dock (re-placed once the dock has
        // reopened); one that is animating is hidden, as closing the dock ends
        // its animation where it is.
        let mut carry = PanelCarry::Stay;
        if self.window.is_some() && self.window_display != display {
            carry = self.take_panel_for_close(cx);
            self.close(cx);
            self.last_displays = infos;
            self.last_main = self.main_display;
            // Closing the window cleared the place: the reopened window needs it
            // for its frame and its tuck pose.
            self.geometry = Some(geometry);
        }
        // A tucked dock keeps only its strip as the window (10.3 option C).
        let frame_rect = self.autohide_frame(plan.rect);
        let frame = bounds_of(frame_rect);
        let scale = prefs.scale();
        let hide = prefs.agent_dock_hide_capture;
        let edge = prefs.agent_dock_edge;
        if let Some(handle) = self.window {
            let presentation = self.presentation.clone();
            let capture_changed = hide != self.capture_hidden;
            let updated = handle
                .update(cx, |view, window, cx| {
                    if capture_changed {
                        platform::platform().set_capture_hidden(window, hide);
                    }
                    if view.set(&presentation, scale) | view.set_edge(edge) {
                        cx.notify();
                    }
                })
                .is_ok();
            if !updated {
                // The window is gone (closed behind our back): start over.
                crate::pulse::include_window(handle.window_id(), cx);
                self.reset_panel(cx);
                self.window = None;
                self.window_display = None;
                self.sync(cx);
                return;
            }
            if capture_changed {
                self.set_hover_card_capture(hide, cx);
            }
            if capture_changed && let Some(ghost) = self.ghost {
                let _ = ghost.update(cx, |_, window, _| {
                    platform::platform().set_capture_hidden(window, hide);
                });
            }
            self.capture_hidden = hide;
            // Resizing runs AppKit callbacks that update GPUI, so it waits
            // until no entity or window update is on the stack. A drag places
            // the window itself while it runs.
            if !self.drag_busy() {
                cx.spawn(async move |_, cx| {
                    cx.update(|cx| {
                        let _ = handle.update(cx, |_, window, cx| {
                            set_window_frame(window, display, frame_rect, cx);
                        });
                    });
                })
                .detach();
            }
            // The same display with another frame (rearranged, resolution, the
            // macOS Dock shown or hidden): a resting panel is clamped again.
            if layout_changed && let Some((seat, motion)) = self.resting_panel(cx) {
                self.panel = None;
                self.carry_panel(seat, motion, cx);
            }
            self.update_fullscreen(cx);
            return;
        }
        self.open(&plan, display, frame, cx);
        self.finish_carry(carry, cx);
        self.update_fullscreen(cx);
    }

    /// What becomes of the dock's panel when the dock window closes to reopen
    /// on another display. A panel that rests open is taken out of the
    /// controller first, so closing does not reset it onto the old display
    /// before it is re-placed. One that is animating is hidden. With no panel
    /// open nothing changes.
    fn take_panel_for_close(&mut self, cx: &App) -> PanelCarry {
        if let Some((seat, motion)) = self.resting_panel(cx) {
            self.panel = None;
            PanelCarry::Follow(seat, motion)
        } else if self.panel.is_some() {
            PanelCarry::Hide
        } else {
            PanelCarry::Stay
        }
    }

    fn finish_carry(&mut self, carry: PanelCarry, cx: &mut Context<Self>) {
        match carry {
            PanelCarry::Stay => {}
            PanelCarry::Follow(seat, motion) => self.carry_panel(seat, motion, cx),
            PanelCarry::Hide => {
                if let Some(monos) = self.monos.upgrade() {
                    cx.defer(move |cx| monos.update(cx, |monos, cx| monos.hide_dock_panel(cx)));
                }
            }
        }
    }

    /// The seat and motion of a panel that rests open (neither opening nor
    /// closing any more), which can follow the dock to another display.
    /// A panel another path already hid is never brought back.
    fn resting_panel(&self, cx: &App) -> Option<(SeatId, PanelMotion)> {
        let shown = self
            .monos
            .upgrade()
            .is_some_and(|monos| monos.read(cx).dock_panel_shown(cx).is_some());
        self.panel
            .as_ref()
            .filter(|open| shown && !self.driving && open.motion.direction() == Direction::Opening)
            .map(|open| (open.seat.clone(), open.motion.clone()))
    }

    /// The dock reopened on another display (or fell back to the main one) while
    /// the panel of `seat` rested open: places the panel next to the seat on the
    /// new display, with no animation, and brings the resting neck back.
    fn carry_panel(&mut self, seat: SeatId, mut motion: PanelMotion, cx: &mut Context<Self>) {
        let Some(monos) = self.monos.upgrade() else {
            return;
        };
        let Some((seat_rect, panel, edge, placement)) = self.target_of(&seat) else {
            // The seat is gone: nothing to follow.
            cx.defer(move |cx| monos.update(cx, |monos, cx| monos.hide_dock_panel(cx)));
            return;
        };
        // Only the window moves: the chat keeps its focus and its state.
        monos.update(cx, |monos, cx| {
            monos.move_dock_panel(placement.display, placement.panel, cx)
        });
        motion.set_geometry(seat_rect, panel, edge);
        if let Some(geometry) = &self.geometry {
            let _ = motion.set_shape_span(shape_span(geometry));
        }
        let scene = motion.resting_scene();
        self.panel = Some(OpenPanel {
            seat,
            motion,
            place: panel,
            display: placement.display,
        });
        self.push_scene(scene, cx);
    }

    /// Starts or stops the full-screen watch to match the setting, then
    /// applies the current state. Called after every sync that leaves a window.
    fn update_fullscreen(&mut self, cx: &mut Context<Self>) {
        let setting = self.hide_on_fullscreen();
        if setting && self.window.is_some() && self.fullscreen_watch.is_none() {
            let (tx, rx) = async_channel::unbounded::<()>();
            self.fullscreen_watch = self.platform.observe_fullscreen(Box::new(move || {
                let _ = tx.try_send(());
            }));
            if self.fullscreen_watch.is_some() {
                let weak = cx.weak_entity();
                cx.spawn(async move |_, cx| {
                    // Ends when the watch is dropped: the sender goes with it.
                    while rx.recv().await.is_ok() {
                        if weak
                            .update(cx, |this, cx| this.update_fullscreen(cx))
                            .is_err()
                        {
                            break;
                        }
                        // The Space change can arrive before the full-screen
                        // window reaches full size: one bounded re-check.
                        cx.background_executor().timer(FULLSCREEN_RECHECK).await;
                        let again = weak.update(cx, |this, cx| {
                            let setting = this.hide_on_fullscreen();
                            this.apply_fullscreen(setting, cx)
                        });
                        if again.is_err() {
                            break;
                        }
                    }
                })
                .detach();
            }
        } else if !setting {
            self.fullscreen_watch = None;
        }
        self.apply_fullscreen(setting, cx);
    }

    fn hide_on_fullscreen(&self) -> bool {
        self.last
            .as_ref()
            .is_some_and(|s| s.prefs.agent_dock_hide_fullscreen)
    }

    /// Orders the dock out or back in when the full-screen state changes.
    fn apply_fullscreen(&mut self, setting: bool, cx: &mut Context<Self>) {
        let Some(handle) = self.window else {
            return;
        };
        let detection = match (setting, self.window_display) {
            (true, Some(display)) => self.platform.other_app_fullscreen(display),
            _ => None,
        };
        let Some(hidden) = fullscreen::transition(setting, detection, self.fullscreen_hidden)
        else {
            return;
        };
        self.fullscreen_hidden = hidden;
        // Hidden or back, the pointer's place is unknown: start the delay over.
        self.autohide_pointer_gone(cx);
        if hidden {
            self.hover_hide(cx);
        }
        self.set_dock_hidden(handle, !self.dock_visible(), cx);
    }

    /// Orders the dock out or back in, and the ghost with it (a resting neck
    /// must not stay over a full-screen app). The ghost comes back only if it
    /// has something to show. Reusable by auto-hide.
    fn set_dock_hidden(
        &self,
        handle: WindowHandle<DockView>,
        hidden: bool,
        cx: &mut Context<Self>,
    ) {
        let ghost = self.ghost.filter(|_| hidden || self.ghost_shown);
        // Ordering a window runs AppKit callbacks that update GPUI, so it
        // waits until no entity or window update is on the stack.
        cx.spawn(async move |_, cx| {
            cx.update(|cx| {
                let _ = handle.update(cx, |_, window, _| {
                    platform::platform().set_visible(window, !hidden)
                });
                if let Some(ghost) = ghost {
                    let _ = ghost.update(cx, |_, window, _| {
                        platform::platform().set_visible(window, !hidden)
                    });
                }
            });
        })
        .detach();
    }

    /// Syncs when a chat changes, not only when `Monos` does: a background
    /// Mono that starts working or asks for approval does not notify `Monos`.
    fn watch_chats(&mut self, monos: &Entity<Monos>, cx: &mut Context<Self>) {
        let chats = monos.read(cx).dock_chats();
        self.chat_subscriptions
            .retain(|id, _| chats.iter().any(|(c, _)| c == id));
        for (id, chat) in chats {
            if let std::collections::hash_map::Entry::Vacant(slot) =
                self.chat_subscriptions.entry(id)
            {
                slot.insert(cx.observe(&chat, |this, _, cx| this.queue_sync(cx)));
            }
        }
    }

    /// One sync per effect cycle however many chats changed.
    fn queue_sync(&mut self, cx: &mut Context<Self>) {
        if self.sync_queued {
            return;
        }
        self.sync_queued = true;
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |this, cx| {
                this.sync_queued = false;
                this.sync(cx);
            });
        });
    }

    fn open(
        &mut self,
        plan: &Plan,
        display: Option<gpui::DisplayId>,
        bounds: Bounds<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let prefs = self
            .last
            .as_ref()
            .map(|s| s.prefs.clone())
            .unwrap_or_default();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            // Reopened while the dock rests tucked: never shown, not even as the strip.
            show: self.dock_visible(),
            is_resizable: false,
            is_minimizable: false,
            // With no titlebar the top 36 px would swallow clicks as a drag zone.
            is_movable: false,
            // The dock is never the key window (C9): typing stays in the panel.
            can_become_key: false,
            display_id: display,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            app_id: Some(APP_ID.into()),
            ..Default::default()
        };
        let controller = cx.weak_entity();
        // The click runs inside the dock window's own event: the controller
        // must not touch that window until the event is over.
        let sink: view::ActionSink = std::rc::Rc::new(move |action, cx| {
            let controller = controller.clone();
            cx.defer(move |cx| {
                let _ = controller.update(cx, |dock, cx| dock.act(action, cx));
            });
        });
        let presentation = self.presentation.clone();
        let scale = prefs.scale();
        let edge = prefs.agent_dock_edge;
        let scroll = self.scroll.clone();
        let drawn = self.drawn.clone();
        let hover = self.hover_sink(cx);
        let pose = self.tuck_pose();
        let window_options = DockWindowOptions::new(prefs.agent_dock_hide_capture);
        let result = cx.open_window(options, |window, cx| {
            platform::platform().configure(window, window_options);
            // The dock is always visible: it must not count for the pulse
            // clock's visibility and focus checks (C8).
            crate::pulse::exclude_window(window.window_handle().window_id(), cx);
            cx.new(|_| {
                let mut view = DockView::new(sink, presentation, scale)
                    .with_scroll_handle(scroll)
                    .with_drawn_seats(drawn)
                    .with_edge(edge)
                    .with_autohide(hover);
                // Born tucked when it reopens tucked: no full-size flash.
                if let Some(pose) = pose {
                    view.set_tuck(pose);
                }
                view
            })
        });
        match result {
            Ok(handle) => {
                self.window = Some(handle);
                self.window_display = display;
                self.capture_hidden = prefs.agent_dock_hide_capture;
                self.autohide_pointer_gone(cx);
                // A tucked window is only the strip: the ghost and the hover
                // card are placed against the full dock rect.
                let dock_bounds = bounds_of(plan.rect);
                self.open_ghost(display, dock_bounds, prefs.agent_dock_hide_capture, cx);
                self.open_hover_card(display, dock_bounds, prefs.agent_dock_hide_capture, cx);
            }
            Err(error) => log::warn!("agent dock window failed to open: {error}"),
        }
    }

    /// The ghost frame's window (8.2), made once with the dock and reused: a
    /// never-key, mouse-transparent window below the dock and the panel, ordered out until
    /// a panel animates. It is excluded from the pulse clock like the dock (11.1).
    fn open_ghost(
        &mut self,
        display: Option<gpui::DisplayId>,
        bounds: Bounds<gpui::Pixels>,
        capture_hidden: bool,
        cx: &mut Context<Self>,
    ) {
        // Never two ghosts: a window left from before would leak with its exclusion.
        self.close_ghost(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::PopUp,
            focus: false,
            is_resizable: false,
            is_minimizable: false,
            is_movable: false,
            can_become_key: false,
            display_id: display,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            app_id: Some(GHOST_APP_ID.into()),
            ..Default::default()
        };
        let result = cx.open_window(options, |window, cx| {
            platform::platform().configure_ghost(window, capture_hidden);
            crate::pulse::exclude_window(window.window_handle().window_id(), cx);
            cx.new(|_| shape_view::GhostView::default())
        });
        match result {
            Ok(handle) => {
                self.ghost = Some(handle);
                self.ghost_shown = false;
            }
            Err(error) => log::warn!("agent dock ghost window failed to open: {error}"),
        }
    }

    pub fn act(&mut self, action: DockAction, cx: &mut Context<Self>) {
        match action {
            DockAction::OpenPanel(seat) if self.swallow_click() => drop(seat),
            DockAction::OpenPanel(seat) => self.toggle_panel(seat, cx),
            DockAction::Scrolled => self.refresh_resting(cx),
            DockAction::DragPress { pointer_y } => {
                self.drag_press(pointer_y);
                self.autohide_drag_changed(cx);
            }
            DockAction::DragMove { pointer_y } => self.drag_move(pointer_y, cx),
            DockAction::DragEnd => {
                self.drag_end(cx);
                // A press that never became a drag is over now; a settling drag
                // keeps the block until its sync.
                self.autohide_drag_changed(cx);
            }
            // A seat that slides under the pointer while the dock is dragged
            // must not show the hover card again; leaving and clicks still count.
            DockAction::Hover(HoverEvent::Enter(_)) if self.drag_busy() => {}
            DockAction::Hover(event) => self.hover_event(event, cx),
            DockAction::ShowMenu { seat, at } => self.show_menu(seat, at, cx),
            DockAction::OpenMainWindow(seat) => self.open_in_main_window(seat, cx),
            DockAction::HideDock => self.ask_monos(|monos, cx| monos.hide_agent_dock(cx), cx),
            DockAction::OpenDockSettings => {
                self.ask_monos(|monos, cx| monos.open_dock_settings(cx), cx)
            }
        }
    }

    /// How far the seat column is scrolled, in px.
    fn scroll_px(&self) -> f32 {
        scrolled_px(
            self.scroll.offset().y.as_f32(),
            self.scroll.max_offset().y.as_f32(),
        )
    }

    /// Scrolls the seat column the least that shows `seat` with a fade margin on
    /// both sides, so the panel opens beside a seat the user can see.
    fn reveal_seat(&mut self, seat: &SeatId, cx: &mut Context<Self>) {
        let Some(geometry) = self.geometry else {
            return;
        };
        let Some(index) = self.presentation.seats.iter().position(|s| &s.id == seat) else {
            return;
        };
        let current = self.scroll_px();
        let target = reveal_target(&geometry, self.presentation.seats.len(), index, current);
        if (target - current).abs() < 0.5 {
            return;
        }
        // A scroll clears a stale hover, as the wheel does.
        self.hover_event(HoverEvent::Scroll, cx);
        self.scroll.set_offset(point(px(0.), px(-target)));
        if let Some(window) = self.window {
            let _ = window.update(cx, |_, window, _| window.refresh());
        }
    }

    /// Where a seat's panel goes: the seat's rect, the panel's rect and the
    /// placement handed to `Monos`. `None` while the dock has no place.
    fn target_of(&self, seat: &SeatId) -> Option<(Rect, Rect, Edge, DockPlacement)> {
        let geometry = self.geometry?;
        let final_index = self.presentation.seats.iter().position(|s| &s.id == seat)?;
        let scroll = self.scroll_px();
        // The panel is placed from the seat's final slot, so it stays aligned
        // once a reorder ends. Only the ghost leaves from where the seat is
        // drawn now.
        let (_, panel) = seat_and_panel(&geometry, final_index as f32, scroll);
        let seat_rect = drawn_seat_rect(
            &geometry,
            &self.drawn.borrow(),
            &feed::failure_key(seat),
            final_index,
            scroll,
        );
        Some((
            seat_rect,
            panel,
            geometry.edge,
            DockPlacement {
                display: geometry.display,
                panel,
                // The ghost frame grows the panel in (8.2).
                start_hidden: true,
            },
        ))
    }

    /// A click on a seat (8.3): the seat's panel opens growing out of it, the
    /// open seat again closes it, another seat switches the one panel.
    fn toggle_panel(&mut self, seat: SeatId, cx: &mut Context<Self>) {
        // Settings that changed without a sync (reduce motion) apply now.
        self.refresh_resting(cx);
        let key = feed::failure_key(&seat);
        // The failed dot clears in `Monos::open_*`, on every open path.
        let Some(monos) = self.monos.upgrade() else {
            return;
        };
        let shown = monos.read(cx).dock_panel_shown(cx);
        if shown.is_none() {
            self.forget_panel(cx);
        }
        if shown.as_deref() == Some(key.as_str()) {
            match &mut self.panel {
                // A click while it closes opens it again from where it is.
                Some(open) if open.motion.direction() == Direction::Closing => {
                    open.motion.retarget(Direction::Opening);
                    self.start_driver(cx);
                }
                _ => self.close_panel(cx),
            }
            return;
        }
        self.reveal_seat(&seat, cx);
        let Some((seat_rect, panel, edge, placement)) = self.target_of(&seat) else {
            // The dock has no place yet: the panel still opens as the dock's panel
            // (so Esc closes it and never stops the turn), at the top right, with
            // no animation.
            let work = cx
                .primary_display()
                .map(|d| d.visible_bounds())
                .map_or(Rect::new(0., 0., 1440., 900.), rect_of);
            let panel = Rect::new(
                work.right() - placement::PANEL_WIDTH - placement::MARGIN,
                work.y + placement::MARGIN,
                placement::PANEL_WIDTH,
                placement::PANEL_HEIGHT,
            );
            let placement = DockPlacement {
                display: cx.primary_display().map(|d| d.id()),
                panel,
                start_hidden: false,
            };
            self.panel = None;
            monos.update(cx, |monos, cx| {
                open_seat(monos, &seat, Placement::Dock(placement), cx)
            });
            return;
        };
        if shown.is_some() && self.panel.is_some() {
            // Another seat while a panel is open (the owner asked on 2026-12-05
            // for openbot's behaviour): the panel does not move, it is centred
            // on the rail. Its chat swaps now and fades in from nothing, rising
            // a little, and the neck's height springs to this seat.
            // The panel window stays opaque and where it is (`start_hidden`
            // false): only the chat inside fades in, so the fill never blinks.
            // The new chat starts at opacity 0 before it is swapped in.
            // While the panel is still opening or closing (or under reduced
            // motion) there is no such fade: the window is hidden for its own
            // fade as on an open, and the chat shows at full opacity.
            let fades = self
                .panel
                .as_ref()
                .is_some_and(|open| open.motion.switch_fades());
            let handle = monos.read(cx).dock_panel_handle();
            if let Some(handle) = handle {
                let content = if fades {
                    (0., (0., CONTENT_SLIDE_PX))
                } else {
                    (1., (0., 0.))
                };
                let _ = handle.update(cx, |view, _, cx| view.set_content(content.0, content.1, cx));
            }
            let placement = DockPlacement {
                start_hidden: !fades,
                ..placement
            };
            let placed = monos.update(cx, |monos, cx| {
                open_seat(monos, &seat, Placement::Dock(placement), cx)
            });
            if placed != DockOpen::Placed {
                // The Mono is gone or another panel took it: there is nothing to
                // show. Settle to closed, hidden, with its content back to 1 for
                // the next open.
                self.forget_panel(cx);
                monos.update(cx, |monos, cx| monos.hide_dock_panel(cx));
                if let Some(handle) = handle {
                    let _ = handle.update(cx, |view, _, cx| view.set_content(1., (0., 0.), cx));
                }
                return;
            }
            if let Some(open) = &mut self.panel {
                open.seat = seat;
                open.place = panel;
                open.display = placement.display;
                open.motion.switch_to(seat_rect, panel);
            }
            self.start_driver(cx);
            return;
        }
        let opened = monos.update(cx, |monos, cx| {
            open_seat(monos, &seat, Placement::Dock(placement), cx)
        });
        if opened != DockOpen::Placed {
            self.panel = None;
            return;
        }
        let reduced = Reduced::new(cx.reduce_motion());
        let mut motion = PanelMotion::open(seat_rect, panel, edge, reduced);
        if let Some(geometry) = &self.geometry {
            let _ = motion.set_shape_span(shape_span(geometry));
        }
        self.panel = Some(OpenPanel {
            seat,
            motion,
            place: panel,
            display: placement.display,
        });
        self.start_driver(cx);
    }

    /// Closes the dock's panel (a second click on its seat, or Esc): with the
    /// close animation while the dock is placed, at once otherwise. Never stops
    /// or cancels the turn (8.3, O4).
    pub(crate) fn close_panel(&mut self, cx: &mut Context<Self>) {
        if self.panel.is_some() {
            // The shape shrinks into the seat where it is now, not where it was
            // when the panel opened.
            let now = self.panel.as_ref().and_then(|open| {
                let geometry = self.geometry?;
                let index = self
                    .presentation
                    .seats
                    .iter()
                    .position(|s| feed::failure_key(&s.id) == feed::failure_key(&open.seat))?;
                Some(drawn_seat_rect(
                    &geometry,
                    &self.drawn.borrow(),
                    &feed::failure_key(&open.seat),
                    index,
                    self.scroll_px(),
                ))
            });
            if let Some(open) = &mut self.panel {
                if let Some(now) = now {
                    open.motion.retarget_seat(now);
                }
                open.motion.retarget(Direction::Closing);
            }
            self.start_driver(cx);
            return;
        }
        let Some(monos) = self.monos.upgrade() else {
            return;
        };
        // The caller may be inside the panel's own window update.
        cx.defer(move |cx| monos.update(cx, |monos, cx| monos.hide_dock_panel(cx)));
    }

    /// Starts the step loop. It runs only while a panel animates: no frames are
    /// requested when nothing moves (11.1). It is a timer, not a `pulse`
    /// lease: a lease is refused under reduced motion, and the reduced fade
    /// still has to run, and the ghost window is hidden between animations.
    fn start_driver(&mut self, cx: &mut Context<Self>) {
        if self.driving {
            return;
        }
        self.driving = true;
        self.hover_panel_started(cx);
        self.drive_gen = self.drive_gen.wrapping_add(1);
        let generation = self.drive_gen;
        self.last_step = Some(cx.background_executor().now());
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STEP).await;
                let now = cx.background_executor().now();
                let Ok(step) = this.update(cx, |dock, cx| dock.step(generation, now, cx)) else {
                    break;
                };
                let Some(step) = step else {
                    let _ = this.update(cx, |dock, cx| dock.hover_panel_stopped(generation, cx));
                    break;
                };
                let finished = step.finished;
                cx.update(|cx| apply_step(&step, cx));
                if finished {
                    let _ = this.update(cx, |dock, cx| dock.hover_panel_stopped(generation, cx));
                    break;
                }
            }
        })
        .detach();
    }

    /// One step of the loop, `now` after the last.
    /// A loop of an older generation gets `None` and ends.
    fn step(
        &mut self,
        generation: u64,
        now: std::time::Instant,
        cx: &mut Context<Self>,
    ) -> Option<Step> {
        if generation != self.drive_gen {
            return None;
        }
        let dt = self
            .last_step
            .map_or(0., |last| now.saturating_duration_since(last).as_secs_f32());
        self.last_step = Some(now);
        self.advance_by(dt.min(MAX_STEP_SECS), cx)
    }

    /// Advances the open or close by `dt` seconds. `None` when no panel animates.
    fn advance_by(&mut self, dt: f32, cx: &mut Context<Self>) -> Option<Step> {
        let Some(open) = self.panel.as_mut() else {
            self.driving = false;
            return None;
        };
        let frame = open.motion.advance(dt);
        let monos = self.monos.upgrade();
        let open = self.panel.as_ref()?;
        let closed = frame.done && open.motion.direction() == Direction::Closing;
        let finished = frame.done;
        let place = open.place;
        let display = open.display;
        let panel = monos.as_ref().and_then(|m| m.read(cx).dock_panel_handle());
        if closed {
            // The close ended: the panel is hidden for the next open.
            self.panel = None;
            if let Some(monos) = &monos {
                monos.update(cx, |monos, cx| monos.hide_dock_panel(cx));
            }
        }
        if finished {
            self.driving = false;
        }
        // The window also stays up for the static neck of a resting panel.
        let visible = frame.ghost_visible || frame.scene.is_some();
        let ghost_visible = self.ghost_visibility(visible);
        Some(Step {
            frame,
            ghost: self.ghost,
            ghost_visible,
            panel,
            place,
            display,
            finished,
        })
    }

    /// Drops the dock's place, as before the first display sync. On macOS the
    /// dock window is real and gets a place, on Linux it never does, so tests
    /// of the no-place path clear it to behave the same on both.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_geometry_for_test(&mut self) {
        self.geometry = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_scroll_for_test(&mut self, offset_y: f32) {
        self.scroll.set_offset(point(px(0.), px(offset_y)));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_geometry_for_test(&mut self, dock: Rect, work: Rect, edge: Edge) {
        self.geometry = Some(Geometry {
            dock,
            work,
            edge,
            scale: 1.,
            display: None,
        });
    }

    /// Like `set_geometry_for_test`, on a display.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_geometry_on_for_test(
        &mut self,
        dock: Rect,
        work: Rect,
        edge: Edge,
        display: gpui::DisplayId,
    ) {
        self.set_geometry_for_test(dock, work, edge);
        if let Some(geometry) = &mut self.geometry {
            geometry.display = Some(display);
        }
    }

    /// The display the open panel is relative to (`None`: no panel open).
    #[cfg(any(test, feature = "test-support"))]
    pub fn panel_display_for_test(&self) -> Option<Option<gpui::DisplayId>> {
        self.panel.as_ref().map(|open| open.display)
    }

    /// The final rect of the open panel.
    #[cfg(any(test, feature = "test-support"))]
    pub fn panel_place_for_test(&self) -> Option<Rect> {
        self.panel.as_ref().map(|open| open.place)
    }

    /// Pretends the dock window was opened on `display`, so the next `sync`
    /// sees a display change and runs the real reopen path.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_window_display_for_test(&mut self, display: gpui::DisplayId) {
        self.window_display = Some(display);
        self.last = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn sync_for_test(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn has_window_for_test(&self) -> bool {
        self.window.is_some()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_platform_for_test(&mut self, platform: Box<dyn DockWindowPlatform>) {
        self.platform = platform;
    }

    /// Steps the panel animation by `dt` seconds, as the driver would.
    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_for_test(&mut self, dt: f32, cx: &mut Context<Self>) -> Option<Frame> {
        self.advance_by(dt, cx).map(|step| {
            apply_step(&step, cx);
            step.frame
        })
    }

    /// Like `advance_for_test`, also telling whether the step carries the
    /// panel's window (it must, for the alpha to be restored).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn advance_step_for_test(
        &mut self,
        dt: f32,
        cx: &mut Context<Self>,
    ) -> Option<(Frame, bool)> {
        self.advance_by(dt, cx).map(|step| {
            apply_step(&step, cx);
            (step.frame, step.panel.is_some())
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn drive_generation(&self) -> u64 {
        self.drive_gen
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn step_for_test(&mut self, generation: u64, cx: &mut Context<Self>) -> Option<Frame> {
        let now = std::time::Instant::now();
        self.step(generation, now, cx).map(|step| step.frame)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn reset_panel_for_test(&mut self, cx: &mut Context<Self>) {
        self.reset_panel(cx);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn panel_direction(&self) -> Option<Direction> {
        self.panel.as_ref().map(|open| open.motion.direction())
    }
}

/// Opens a seat's panel with `placement`.
fn open_seat(
    monos: &mut Monos,
    seat: &SeatId,
    placement: Placement,
    cx: &mut Context<Monos>,
) -> DockOpen {
    match seat {
        SeatId::Chief => monos.open_chief_panel_at(placement, cx),
        SeatId::Mono(id) => monos.open_floating_at(id.clone(), placement, cx),
    }
}

/// The dock band's vertical extent: from its top end (below the top flare
/// zone) to its bottom end (above the handle zone). The neck keeps clear of
/// the rounded corners at both ends.
fn shape_span(geometry: &Geometry) -> (f32, f32) {
    (
        geometry.dock.y + placement::FLARE * geometry.scale,
        geometry.dock.bottom() - placement::HANDLE_ZONE * geometry.scale,
    )
}

/// Moves and resizes the dock window, then tells GPUI about it. On macOS
/// `setFrame:display:` calls the view's resize callback synchronously, but that
/// callback cannot update the window while it is already being updated (as it
/// is here), so GPUI would keep the old size, layout and pointer position.
/// `bounds_changed` makes it re-read them and redraw.
pub(crate) fn set_window_frame(
    window: &mut gpui::Window,
    display: Option<gpui::DisplayId>,
    frame: Rect,
    cx: &mut gpui::App,
) {
    if platform::platform().set_frame(window, display, bounds_of(frame)) {
        window.bounds_changed(cx);
    }
}

fn bounds_of(rect: Rect) -> Bounds<gpui::Pixels> {
    Bounds {
        origin: point(px(rect.x), px(rect.y)),
        size: size(px(rect.w), px(rect.h)),
    }
}

/// Applies one step to the windows. Only what changed is touched: the ghost
/// gets no `setFrame` when less than 1 px remains (the frame is `None` then),
/// and the real panel only changes `alphaValue` and its origin (the slide): its
/// size is never animated (8.2).
fn apply_step(step: &Step, cx: &mut App) {
    let platform = platform::platform();
    if let Some(ghost) = step.ghost {
        let _ = ghost.update(cx, |view, window, cx| {
            // The window is sized to the ghost, the neck and the seat; it gets
            // a new frame only when that moved by 1 px or more.
            if let Some(rect) = view.set_scene(step.frame.scene, cx) {
                set_window_frame(window, step.display, rect, cx);
            }
            if let Some(visible) = step.ghost_visible {
                platform.set_visible(window, visible);
            }
        });
    }
    if let Some(panel) = step.panel {
        let _ = panel.update(cx, |view, window, cx| {
            platform.set_alpha(window, step.frame.panel_alpha);
            // The chat slides into place while it fades in (8 px) inside the
            // panel, so the window never hangs past the shape body under it,
            // and a new chat after a seat switch fades and rises the same way.
            // Under reduced motion there is no shape: the window itself slides
            // (24 px), by its origin only, so nothing relayouts. A fade out
            // stays in place, so a panel the user moved by its header is never
            // pulled back while it is visible.
            let (dx, dy) = step.frame.panel_offset;
            if step.frame.window_slide {
                view.set_content(1., (0., 0.), cx);
                if step.frame.move_panel {
                    platform.set_origin(window, step.display, step.place.x + dx, step.place.y + dy);
                }
            } else {
                // `panel_offset` is zero in a plain fade out; a close that
                // starts in the middle of a seat switch holds the chat's
                // offset instead of snapping it back.
                view.set_content(step.frame.content_alpha, (dx, dy), cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use placement::{DOCK_W, PITCH, SEAT_TOP, SLOT};

    fn geometry() -> Geometry {
        Geometry {
            dock: Rect::new(1440. - DOCK_W, 300., DOCK_W, 600.),
            work: Rect::new(0., 25., 1440., 1200.),
            edge: Edge::Right,
            scale: 1.,
            display: None,
        }
    }

    #[test]
    fn a_seat_out_of_view_in_a_capped_dock_is_revealed_inside_the_seat_view() {
        let work = Rect::new(0., 25., 1440., 805.);
        let dock = placement::dock_rect(work, Edge::Right, 0.5, 17, 1.);
        assert_eq!(dock.h, placement::PANEL_HEIGHT);
        let g = Geometry {
            dock,
            work,
            edge: Edge::Right,
            scale: 1.,
            display: None,
        };
        let band_top = dock.y + placement::FLARE;
        let band_bottom = dock.bottom() - placement::HANDLE_ZONE;
        for index in [15, 16, 0, 8] {
            let scroll = reveal_target(&g, 17, index, 0.);
            let (seat, panel) = seat_and_panel(&g, index as f32, scroll);
            assert!(
                seat.y >= band_top && seat.bottom() <= band_bottom,
                "{index}"
            );
            // Not clamped to the band: the seat really is where it is drawn.
            assert_eq!(
                seat.y,
                dock.y + placement::SEAT_TOP + index as f32 * PITCH - scroll
            );
            assert!(work.contains_rect(&panel));
        }
        // From the bottom back to a seat at the top.
        let max = placement::max_scroll(
            placement::seat_content_height(17, 1.),
            placement::seat_view_height(dock.h, 1.),
        );
        assert_eq!(reveal_target(&g, 17, 16, 0.), max);
        assert_eq!(reveal_target(&g, 17, 0, max), 0.);
    }

    #[test]
    fn the_scroll_amount_is_the_negated_offset_clamped_to_the_range() {
        assert_eq!(scrolled_px(0., 300.), 0.);
        assert_eq!(scrolled_px(-88., 300.), 88.);
        // A stale offset beyond the maximum, or an overscroll above the top.
        assert_eq!(scrolled_px(-500., 300.), 300.);
        assert_eq!(scrolled_px(12., 300.), 0.);
        assert_eq!(scrolled_px(-50., 0.), 0.);
    }

    #[test]
    fn the_ghost_and_the_panel_open_beside_the_seat_the_column_shows() {
        // Regression: in a scrolled column the ghost opened beside the seat
        // that sits at that index in an unscrolled column.
        let g = geometry();
        let (top_seat, top_panel) = seat_and_panel(&g, 5., 0.);
        let (seat, panel) = seat_and_panel(&g, 5., 2. * PITCH);
        assert_eq!(top_seat.y - seat.y, 2. * PITCH);
        assert_eq!(seat.y, g.dock.y + SEAT_TOP + 3. * PITCH);
        // The panel is centred on the rail, not on the seat, so every seat has
        // the very same one.
        let span = shape_span(&g);
        assert!((panel.center().y - (span.0 + span.1) / 2.).abs() < 1e-3);
        assert_eq!(panel, top_panel);
        // The seat scrolled to the top is the first one's rect.
        let (first, _) = seat_and_panel(&g, 0., 0.);
        assert_eq!(seat_and_panel(&g, 2., 2. * PITCH).0, first);
    }

    #[test]
    fn the_ghost_leaves_the_slot_a_moving_seat_is_drawn_at() {
        // A seat mid-reorder sits between its old and new slots: the rect is
        // taken from that drawn slot, not from the final roster index.
        let g = geometry();
        let (at_old, _) = seat_and_panel(&g, 4., 0.);
        let (at_new, _) = seat_and_panel(&g, 2., 0.);
        let (between, panel) = seat_and_panel(&g, 3.25, 0.);
        assert_eq!(between.y, at_old.y - 0.75 * PITCH);
        assert!(between.y > at_new.y && between.y < at_old.y);
        let span = shape_span(&g);
        assert!((panel.center().y - (span.0 + span.1) / 2.).abs() < 1e-3);
    }

    #[test]
    fn the_panel_is_placed_from_the_final_slot_during_a_reorder() {
        let g = geometry();
        let mut drawn = std::collections::HashMap::new();
        drawn.insert("a".to_string(), 3.25);
        // The ghost starts at the drawn slot, the panel comes from the final one.
        let ghost = drawn_seat_rect(&g, &drawn, "a", 2, 0.);
        let (final_seat, panel) = seat_and_panel(&g, 2., 0.);
        assert_ne!(ghost.y, final_seat.y);
        assert_eq!(ghost.y, seat_rect(g.dock, 3.25, 1., 0.).y);
        assert_eq!(
            panel,
            seat_and_panel(&g, 4., 0.).1,
            "the same for every slot"
        );
        let _ = final_seat;
    }

    #[test]
    fn the_close_target_is_the_seat_where_it_is_drawn_now() {
        let g = geometry();
        let mut drawn = std::collections::HashMap::new();
        let opened = drawn_seat_rect(&g, &drawn, "a", 4, 0.);
        // The seat moved to slot 1.5 while the panel was open.
        drawn.insert("a".to_string(), 1.5);
        let now = drawn_seat_rect(&g, &drawn, "a", 4, 0.);
        assert_eq!(now.y, seat_rect(g.dock, 1.5, 1., 0.).y);
        assert_ne!(now.y, opened.y);
        // Scrolling moves it too.
        assert_eq!(drawn_seat_rect(&g, &drawn, "a", 4, SLOT).y, now.y - SLOT);
    }
}
