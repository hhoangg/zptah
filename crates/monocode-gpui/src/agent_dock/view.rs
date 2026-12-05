//! The dock window's content (spec 6, 10.3 option C): one solid shape in the
//! dock fill, flush against the screen edge and flared into it at both ends,
//! with the seat column on it and a drag handle arc under it (see `look`).
//! The window is as wide as the seats and their padding. Its corners the
//! shape does not cover (above the shoulders, beside the flares) start no
//! drag (`look::hits_dock`).
//!
//! Seats move with the springs of `motion` (spec 9): appear, disappear,
//! reorder, hover and press. A seat is never scaled as a div (that would
//! relayout and blur it): its circle and avatar are sized per frame from the
//! seat's current scale, and its slot is placed at the spring's current y. The
//! view asks for another frame only while a spring still moves, and never under
//! reduced motion, where every value jumps to its end.
use super::drag::seat_spread;
use super::edge_strip::{HoverSink, TuckLayer, TuckPose};
use super::feed::failure_key;
use super::hover_card::HoverEvent;
use super::look;
use super::model::{DockPresentation, Seat, SeatId};
use super::motion::{Reduced, SeatMotions, SeatPose};
use super::placement::{
    self, AVATAR, DOCK_W, Edge, FLARE, HANDLE_ZONE, PITCH, Rect, SHAPE_PAD, SIDE_PAD, SLOT,
};
use super::status::{Badge, DockState};
use crate::monos::avatar::avatar_fill;
use gpui::{
    AnyElement, App, Context, IntoElement, MouseButton, MouseDownEvent, ParentElement, Render,
    ScrollHandle, Styled, Window, canvas, div, point, prelude::*, px, rgb,
};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

/// A frame never advances the springs by more than this, so a stalled main
/// thread does not make the seats jump.
const MAX_FRAME_SECS: f32 = 0.1;

/// Seat key to the slot index it is drawn at now.
pub(crate) type DrawnSeats = Rc<std::cell::RefCell<HashMap<String, f32>>>;

/// What the view asks of the controller.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum DockAction {
    /// A click on a seat opens (or switches to) its floating panel.
    OpenPanel(SeatId),
    /// The seat column was scrolled: a resting neck follows its seat.
    Scrolled,
    /// The button went down on the dock; `pointer_y` is on the display (7.3).
    DragPress { pointer_y: f32 },
    /// The pointer moved with the button held; `pointer_y` is on the display.
    DragMove { pointer_y: f32 },
    /// The button went up.
    DragEnd,
    /// A right click: the menu of 10.6, at `at` in the dock window's own
    /// coordinates. `seat` is the seat under the pointer, if any.
    ShowMenu {
        seat: Option<SeatId>,
        at: gpui::Point<gpui::Pixels>,
    },
    /// Menu item "Open in main window".
    OpenMainWindow(Option<SeatId>),
    /// Menu item "Hide dock": also turns the preference off.
    HideDock,
    /// Menu item "Dock settings".
    OpenDockSettings,
    /// The pointer or a click changed what the hover card does (10.6).
    Hover(HoverEvent),
}

/// Where the view sends its actions (the controller).
pub(crate) type ActionSink = Rc<dyn Fn(DockAction, &mut App)>;

pub(crate) struct DockView {
    sink: ActionSink,
    presentation: DockPresentation,
    scale: f32,
    /// The seat column's scroll position. The controller reads it to place the
    /// ghost frame beside the seat the user sees (8.2, 6.1.1).
    scroll: ScrollHandle,
    motion: SeatMotions,
    /// Every seat seen so far that the motion still draws, so a seat that left
    /// the roster can shrink away with its own look.
    known: HashMap<String, Seat>,
    /// The slot each present seat is drawn at right now (fractional while it
    /// moves), published each frame for the controller (8.2).
    drawn: DrawnSeats,
    last_frame: Option<Instant>,
    /// How far the dock is stretched by a drag, in px (spec 9, phase 2).
    stretch: f32,
    /// The button went down on the column and its up has not been seen.
    pressing: bool,
    /// Auto-hide: the tucked look and the hover hook (spec 9).
    tuck: TuckLayer,
    /// The screen edge the dock is flush against; the shape and the handle
    /// mirror with it.
    edge: Edge,
    /// The pointer is over the drag handle.
    handle_hover: bool,
    /// The dock is being dragged along its edge (set by the controller).
    dragging: bool,
}

const AMBER: u32 = 0xf5a524;
const RED: u32 = 0xe5484d;
/// The badge colors that are not status colors: the unread pill and its text,
/// the clock's disc and the text on the amber body.
const UNREAD: u32 = 0x5f4176;
const CREAM: u32 = 0xf6efe2;
const CLOCK: u32 = 0x6b7280;
/// How far the waiting ring's box reaches past the avatar box, in px at 100
/// percent: the ring's border fills the 2 px of margin the 44 px slot has
/// around the 40 px avatar, so it never crosses the pixel art.
pub(crate) const WAITING_RING_OUTSET: f32 = 2.;

/// A badge's placement on the avatar: its outer edge (ring included) reaches
/// 5 px past the avatar's right side and 3 px past its bottom, at 100 percent.
const BADGE_RIGHT: f32 = -5.;
const BADGE_BOTTOM: f32 = -3.;
/// Body and ring sizes in px at 100 percent (outer size = body + 2 * ring).
/// Waiting: 18 body, 24 outer. Unread: 16 body, 22 outer, a pill for counts.
/// Failed and limit: 16 body, 20 outer.
pub(crate) const BANG_BODY: f32 = 18.;
pub(crate) const BANG_RING: f32 = 3.;
pub(crate) const COUNT_BODY: f32 = 16.;
pub(crate) const COUNT_RING: f32 = 3.;
pub(crate) const DOT_BODY: f32 = 16.;
pub(crate) const DOT_RING: f32 = 2.;

fn parse_color(color: &str) -> u32 {
    u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0x6f84a3)
}

/// The mascot state for `avatar`: only a working seat plays its animation.
fn avatar_status(state: DockState) -> &'static str {
    if state == DockState::Working {
        "working"
    } else {
        "idle"
    }
}

impl DockView {
    pub(crate) fn new(sink: ActionSink, presentation: DockPresentation, scale: f32) -> Self {
        Self {
            sink,
            presentation,
            scale,
            scroll: ScrollHandle::new(),
            motion: SeatMotions::default(),
            known: HashMap::new(),
            drawn: DrawnSeats::default(),
            last_frame: None,
            stretch: 0.,
            pressing: false,
            tuck: TuckLayer::default(),
            edge: Edge::Right,
            handle_hover: false,
            dragging: false,
        }
    }

    /// The screen edge the dock sits on.
    pub(crate) fn with_edge(mut self, edge: Edge) -> Self {
        self.edge = edge;
        self
    }

    /// Returns whether the edge changed.
    pub(crate) fn set_edge(&mut self, edge: Edge) -> bool {
        let changed = self.edge != edge;
        self.edge = edge;
        changed
    }

    /// The dock is dragged along its edge now (or no longer). Returns whether
    /// it changed, so the caller notifies only then.
    pub(crate) fn set_dragging(&mut self, dragging: bool) -> bool {
        let changed = self.dragging != dragging;
        self.dragging = dragging;
        changed
    }

    /// Reports the pointer entering and leaving the window, for auto-hide.
    pub(crate) fn with_autohide(mut self, sink: HoverSink) -> Self {
        self.tuck.set_sink(sink);
        self
    }

    /// How tucked the dock is. Returns whether it changed.
    pub(crate) fn set_tuck(&mut self, pose: TuckPose) -> bool {
        self.tuck.set_pose(pose)
    }

    /// Publishes the drawn slot of every seat into `drawn`.
    pub(crate) fn with_drawn_seats(mut self, drawn: DrawnSeats) -> Self {
        self.drawn = drawn;
        self
    }

    /// Shares `scroll` as the seat column's scroll handle.
    pub(crate) fn with_scroll_handle(mut self, scroll: ScrollHandle) -> Self {
        self.scroll = scroll;
        self
    }

    /// Sets the drag stretch in px; returns whether it changed.
    pub(crate) fn set_stretch(&mut self, stretch: f32) -> bool {
        if self.stretch == stretch {
            return false;
        }
        self.stretch = stretch;
        true
    }

    /// Returns whether anything changed, so the caller notifies only then.
    pub(crate) fn set(&mut self, presentation: &DockPresentation, scale: f32) -> bool {
        if self.presentation == *presentation && self.scale == scale {
            return false;
        }
        self.presentation = presentation.clone();
        self.scale = scale;
        true
    }

    /// The seat's badge: a body in its status color inside a ring in the dock
    /// fill (so it reads on any avatar), at the avatar's bottom-right corner.
    fn badge(seat: &Seat, s: f32) -> Option<AnyElement> {
        let body = |size: f32| {
            div()
                .flex()
                .items_center()
                .justify_center()
                .min_w(px(size * s))
                .h(px(size * s))
                .rounded_full()
                .text_color(rgb(CREAM))
        };
        let ringed = |inner: gpui::Div, ring: f32, name: &'static str| {
            div()
                .debug_selector(move || format!("{name}-ring"))
                .absolute()
                .right(px(BADGE_RIGHT * s))
                .bottom(px(BADGE_BOTTOM * s))
                .flex()
                .p(px(ring * s))
                .rounded_full()
                .bg(look::dock_fill())
                .child(inner)
                .into_any_element()
        };
        match seat.badge {
            Badge::None => None,
            Badge::Bang => Some(ringed(
                body(BANG_BODY)
                    .debug_selector(|| "dock-badge-bang".into())
                    .bg(rgb(AMBER))
                    .text_size(px(12. * s))
                    .child("!"),
                BANG_RING,
                "dock-badge-bang",
            )),
            Badge::RedDot => Some(ringed(
                body(DOT_BODY)
                    .debug_selector(|| "dock-badge-failed".into())
                    .bg(rgb(RED)),
                DOT_RING,
                "dock-badge-failed",
            )),
            Badge::Clock => Some(ringed(
                body(DOT_BODY)
                    .debug_selector(|| "dock-badge-clock".into())
                    .bg(rgb(CLOCK))
                    .text_size(px(11. * s))
                    .child("\u{23f2}"),
                DOT_RING,
                "dock-badge-clock",
            )),
            Badge::Count(_) => seat.badge.label().map(|label| {
                ringed(
                    body(COUNT_BODY)
                        .debug_selector(|| "dock-badge-count".into())
                        .px(px(3. * s))
                        .bg(rgb(UNREAD))
                        .text_size(px(11. * s))
                        .child(label),
                    COUNT_RING,
                    "dock-badge-count",
                )
            }),
        }
    }

    /// One seat: a fixed 44 px slot (it takes the clicks at full size) holding
    /// the 40 px avatar, which is sized from the seat's current scale. There is
    /// no circle and no outline: the avatar sits on the shape's own fill.
    fn seat(
        &self,
        seat: &Seat,
        pose: &SeatPose,
        first_temporary: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = self.scale;
        let id = seat.id.clone();
        let key = pose.key.clone();
        let selector = format!("dock-seat-{key}");
        let avatar_selector = format!("dock-avatar-{key}");
        // The avatar's scale: appear and disappear times hover, press and open.
        let k = s * pose.scale;
        let waiting = seat.state == DockState::Waiting;
        let face = (k > 0.01).then(|| {
            div()
                .debug_selector(move || avatar_selector.clone())
                .relative()
                .size(px(AVATAR * k))
                .flex()
                .items_center()
                .justify_center()
                .when(seat.state == DockState::Limit, |d| d.opacity(0.5))
                .child(avatar_fill(
                    &seat.mascot,
                    parse_color(&seat.color),
                    avatar_status(seat.state),
                    AVATAR * k,
                    true,
                ))
                // The waiting signal is a status ring, not a generic outline.
                .when(waiting, |d| {
                    d.child(
                        div()
                            .debug_selector(|| "dock-waiting-ring".into())
                            .absolute()
                            // Outside the art: the ring's 2 px border sits
                            // just beyond the avatar box, in the slot's margin.
                            .left(px(-WAITING_RING_OUTSET * k))
                            .top(px(-WAITING_RING_OUTSET * k))
                            .right(px(-WAITING_RING_OUTSET * k))
                            .bottom(px(-WAITING_RING_OUTSET * k))
                            .rounded_full()
                            .border_2()
                            .border_color(rgb(AMBER)),
                    )
                })
                .children(Self::badge(seat, k))
        });
        let slot_box = Rect::new(0., 0., SLOT * s, SLOT * s);
        let marker = (pose.present
            && look::shows_marker(first_temporary == Some(key.as_str()), self.dragging))
        .then(|| {
            let r = look::marker_rect(slot_box, self.edge, s * pose.scale.min(1.));
            div()
                .debug_selector(|| "dock-temporary-marker".into())
                .absolute()
                .left(px(r.x))
                .top(px(r.y))
                .w(px(r.w))
                .h(px(r.h))
                .rounded_full()
                .bg(crate::theme::content(0.4))
        });
        let count = self.presentation.seats.len();
        let spread = seat_spread(self.stretch, pose.index.round().max(0.) as usize, count);
        let top = SHAPE_PAD * s + pose.index * PITCH * s + spread;
        let slot = div()
            .id(gpui::SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .absolute()
            .left(px(SIDE_PAD * s))
            .top(px(top))
            .w(px(SLOT * s))
            .h(px(SLOT * s))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .children(face)
            .children(marker);
        if !pose.present {
            // A seat that left only shrinks away: no clicks, no hover.
            return slot.into_any_element();
        }
        let hover_key = key.clone();
        let down_key = key.clone();
        let menu_id = id.clone();
        let up_key = key.clone();
        let out_key = key;
        slot.cursor(if self.dragging {
            gpui::CursorStyle::ClosedHand
        } else {
            gpui::CursorStyle::PointingHand
        })
        .on_hover(cx.listener(move |this, hovering: &bool, _, cx| {
            let event = if *hovering {
                HoverEvent::Enter(hover_key.clone())
            } else {
                HoverEvent::Leave(hover_key.clone())
            };
            (this.sink.clone())(DockAction::Hover(event), cx);
            this.motion
                .set_hover(&hover_key, *hovering, reduced_motion(cx));
            if !*hovering {
                this.motion
                    .set_pressed(&hover_key, false, reduced_motion(cx));
            }
            cx.notify();
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                // A click or the start of a drag: the card steps aside.
                (this.sink.clone())(DockAction::Hover(HoverEvent::Click), cx);
                this.motion.set_pressed(&down_key, true, reduced_motion(cx));
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                let sink = this.sink.clone();
                sink(DockAction::Hover(HoverEvent::Click), cx);
                sink(
                    DockAction::ShowMenu {
                        seat: Some(menu_id.clone()),
                        at: event.position,
                    },
                    cx,
                );
                // The column behind the seat does not open a second menu.
                cx.stop_propagation();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.motion.set_pressed(&up_key, false, reduced_motion(cx));
                cx.notify();
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.motion.set_pressed(&out_key, false, reduced_motion(cx));
                cx.notify();
            }),
        )
        .on_click({
            let sink = self.sink.clone();
            move |_, _, cx| sink(DockAction::OpenPanel(id.clone()), cx)
        })
        .into_any_element()
    }
}

fn reduced_motion(cx: &App) -> Reduced {
    Reduced::new(cx.reduce_motion())
}

/// The pointer's y on the display: the window's own top plus the pointer's
/// place in it. Measured at the event, so it does not depend on where the
/// window was a moment ago while the dock moves under the pointer.
fn display_y(window: &Window, pointer_y: f32) -> f32 {
    window.bounds().origin.y.as_f32() + pointer_y
}

/// The pointer's y on the display for a drag move, or `None` for a synthetic
/// replay. The platform re-sends the last move every 16 ms while the button is
/// held; it is no motion, and against a window that has since moved its display
/// y would be wrong. A real move is never dropped, even at the same window
/// position as the one before (the window follows the pointer).
fn drag_move_y(event: &gpui::MouseMoveEvent, window_top: f32) -> Option<f32> {
    if event.synthetic {
        return None;
    }
    Some(window_top + event.position.y.as_f32())
}

impl DockView {
    /// Reports every pointer move of the window, hovered or not. While the
    /// button is held the dock window lags behind the pointer, which is then
    /// outside the window, and a hover-gated `on_mouse_move` would drop those
    /// moves (the dock froze, then jumped, and a release stopped short of the
    /// edge).
    fn drag_moves(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event(move |event: &gpui::MouseMoveEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Bubble {
                        return;
                    }
                    let window_top = window.bounds().origin.y.as_f32();
                    let pressed = event.pressed_button == Some(MouseButton::Left);
                    view.update(cx, |this, cx| {
                        if pressed && this.pressing {
                            let Some(pointer_y) = drag_move_y(event, window_top) else {
                                return;
                            };
                            (this.sink)(DockAction::DragMove { pointer_y }, cx);
                        } else if this.pressing {
                            // The button-up never reached the dock (it went up
                            // over another window): a move with no button held
                            // ends the press.
                            this.pressing = false;
                            (this.sink)(DockAction::DragEnd, cx);
                        }
                    });
                });
            },
        )
        .absolute()
        .size_full()
    }
}

impl Render for DockView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reduced = reduced_motion(cx);
        for seat in &self.presentation.seats {
            self.known.insert(failure_key(&seat.id), seat.clone());
        }
        let keys: Vec<String> = self
            .presentation
            .seats
            .iter()
            .map(|seat| failure_key(&seat.id))
            .collect();
        self.motion.sync(&keys, reduced);
        for seat in &self.presentation.seats {
            self.motion
                .set_open(&failure_key(&seat.id), seat.open, reduced);
        }
        // Spring time is the time between two frames; under reduced motion
        // nothing is stepped and the values already are at their end.
        let now = Instant::now();
        let dt = self
            .last_frame
            .map_or(0., |last| now.saturating_duration_since(last).as_secs_f32())
            .min(MAX_FRAME_SECS);
        let moving = self.motion.advance(dt, reduced);
        self.last_frame = moving.then_some(now);
        if moving {
            window.request_animation_frame();
        }
        let poses = self.motion.poses();
        {
            let mut drawn = self.drawn.borrow_mut();
            drawn.clear();
            drawn.extend(
                poses
                    .iter()
                    .filter(|p| p.present)
                    .map(|p| (p.key.clone(), p.index)),
            );
        }
        self.known
            .retain(|key, _| poses.iter().any(|p| &p.key == key));
        let first_temporary = look::first_temporary(&self.presentation.seats)
            .map(|index| failure_key(&self.presentation.seats[index].id));
        let seats: Vec<AnyElement> = poses
            .iter()
            .filter_map(|pose| {
                let seat = self.known.get(&pose.key)?.clone();
                Some(self.seat(&seat, pose, first_temporary.as_deref(), cx))
            })
            .collect();
        let s = self.scale;
        let flare = FLARE * s;
        let zone = HANDLE_ZONE * s;
        let content_h = placement::seat_content_height(keys.len(), s);
        let edge = self.edge;
        let radius = look::SHAPE_RADIUS * s;
        // The one shape: the band with a flare at each end, in the dock fill.
        // It ends where the bottom flare meets the screen edge; the rest of the
        // strip below holds the handle.
        let shape_paint = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let outline = look::shape_outline(
                    bounds.size.width.as_f32(),
                    bounds.size.height.as_f32(),
                    radius,
                    flare,
                    edge,
                );
                crate::visuals::paint_path(
                    &outline,
                    bounds.origin,
                    1.,
                    0.,
                    true,
                    look::dock_fill(),
                    window,
                );
            },
        )
        .size_full();
        let shape = div()
            .debug_selector(|| "dock-shape".into())
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(zone - flare))
            .child(shape_paint);
        // The drag handle: a quarter-circle arc under the bottom flare that
        // thickens and moves toward the rail on hover and while dragging.
        let state = look::handle_state(self.handle_hover, self.dragging);
        let stroke = look::handle_stroke(state) * s;
        let lift = look::handle_lift(state);
        let arc = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let line = look::handle_polyline(bounds.size.width.as_f32(), s, lift, edge);
                let fill = look::dock_fill();
                crate::visuals::paint_path(&line, bounds.origin, 1., stroke, false, fill, window);
                // Round caps: a dot of the stroke's width on each end.
                for end in [line[0], line[line.len() - 1]] {
                    let at =
                        bounds.origin + point(px(end[0] - stroke / 2.), px(end[1] - stroke / 2.));
                    window.paint_quad(
                        gpui::fill(
                            gpui::Bounds::new(at, gpui::size(px(stroke), px(stroke))),
                            fill,
                        )
                        .corner_radii(px(stroke / 2.)),
                    );
                }
            },
        )
        .size_full();
        let arc_zone = div()
            .absolute()
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .h(px(zone))
            .child(arc);
        // Its hit area: the arc widened by 10 px on every side (20 px stroke).
        let hit = look::handle_hit_rect(DOCK_W * s, zone, s, edge);
        let handle = div()
            .id("dock-handle")
            .debug_selector(|| "dock-handle".into())
            .absolute()
            .left(px(hit.x))
            .bottom(px(zone - hit.bottom()))
            .w(px(hit.w))
            .h(px(hit.h))
            // Only the arc's own 20 px band counts as the handle: the box that
            // holds it is wider, so the hover follows the pointer inside it.
            .when(self.handle_hover, |d| {
                d.cursor(look::handle_cursor(self.dragging))
            })
            .on_hover(cx.listener(|this, hovering: &bool, _, cx| {
                if !*hovering && this.handle_hover {
                    this.handle_hover = false;
                    cx.notify();
                }
            }))
            .on_mouse_move(
                cx.listener(move |this, event: &gpui::MouseMoveEvent, window, cx| {
                    let size = window.viewport_size();
                    let top = size.height.as_f32() - zone;
                    let p = [event.position.x.as_f32(), event.position.y.as_f32() - top];
                    let over = look::handle_hit(size.width.as_f32(), s, edge, p);
                    if this.handle_hover != over {
                        this.handle_hover = over;
                        cx.notify();
                    }
                }),
            );
        // The column scrolls inside the window when the seats do not fit the
        // work area (6.1.1). The window is capped at the panel's height and the work area.
        let column = div()
            .id("dock-column")
            .absolute()
            .top(px(flare))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(zone))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                (this.sink.clone())(DockAction::Hover(HoverEvent::Scroll), cx);
            }))
            .on_scroll_wheel({
                let sink = self.sink.clone();
                move |_, _, cx| sink(DockAction::Scrolled, cx)
            })
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(content_h))
                    .flex_none()
                    .children(seats),
            );
        // The seats fade into the dock fill at an end that can scroll further.
        // A bare canvas has no hitbox, so the pointer passes through to the seats.
        let view_h = placement::seat_view_height(window.viewport_size().height.as_f32(), s);
        let max = placement::max_scroll(content_h, view_h);
        let scroll = placement::clamp_scroll(-self.scroll.offset().y.as_f32(), max);
        let (fade_top, fade_bottom) = placement::fade_ends(scroll, max);
        let fade_h = placement::SEAT_FADE * s;
        // The inner side (away from the screen edge) has the shape's rounded
        // corners right at the ends of the band, so the overlay rounds the same
        // corner and never paints fill into the empty area outside it.
        // The width comes from the paint bounds (the shape's width), not the
        // window, which is narrower than the shape while auto-hide slides it.
        let corner_h = (window.viewport_size().height.as_f32() - 2. * flare) / 2.;
        let fade = |top: bool| {
            let solid = look::dock_fill();
            let clear = gpui::Hsla { a: 0., ..solid };
            let (from, to) = if top { (solid, clear) } else { (clear, solid) };
            let paint = canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let corner = px(radius
                        .min(bounds.size.width.as_f32() - flare)
                        .min(corner_h)
                        .max(0.));
                    let mut corners = gpui::Corners::<gpui::Pixels>::default();
                    match (top, edge) {
                        (true, Edge::Right) => corners.top_left = corner,
                        (true, Edge::Left) => corners.top_right = corner,
                        (false, Edge::Right) => corners.bottom_left = corner,
                        (false, Edge::Left) => corners.bottom_right = corner,
                    }
                    window.paint_quad(
                        gpui::fill(
                            bounds,
                            gpui::linear_gradient(
                                180.,
                                gpui::linear_color_stop(from, 0.),
                                gpui::linear_color_stop(to, 1.),
                            ),
                        )
                        .corner_radii(corners),
                    );
                },
            )
            .size_full();
            let name = if top {
                "dock-fade-top"
            } else {
                "dock-fade-bottom"
            };
            div()
                .debug_selector(move || name.into())
                .absolute()
                .left(px(0.))
                .right(px(0.))
                .h(px(fade_h))
                .when(top, |d| d.top(px(flare)))
                .when(!top, |d| d.bottom(px(zone)))
                .child(paint)
        };
        // The press, drag and menu belong to the whole dock, handle included.
        let body = div()
            .id("dock-body")
            .relative()
            .size_full()
            .when(self.dragging, |d| d.cursor(gpui::CursorStyle::ClosedHand))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    // The window's corners the shape does not cover are not
                    // the dock: a press there starts nothing. A tucked window
                    // is narrower than the dock and is all strip.
                    let size = window.viewport_size();
                    let (w, h) = (size.width.as_f32(), size.height.as_f32());
                    let p = [event.position.x.as_f32(), event.position.y.as_f32()];
                    if w >= DOCK_W * s - 0.5 && !look::hits_dock(w, h, s, edge, p) {
                        return;
                    }
                    this.pressing = true;
                    let pointer_y = display_y(window, event.position.y.as_f32());
                    (this.sink)(DockAction::DragPress { pointer_y }, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.pressing = false;
                    (this.sink)(DockAction::DragEnd, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.pressing = false;
                    (this.sink)(DockAction::DragEnd, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    let sink = this.sink.clone();
                    sink(DockAction::Hover(HoverEvent::Click), cx);
                    sink(
                        DockAction::ShowMenu {
                            seat: None,
                            at: event.position,
                        },
                        cx,
                    );
                }),
            )
            .child(shape)
            .child(arc_zone)
            .child(column)
            .when(fade_top, |d| d.child(fade(true)))
            .when(fade_bottom, |d| d.child(fade(false)))
            .child(handle)
            .child(self.drag_moves(cx))
            .into_any_element();
        self.tuck.wrap(body, window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dock::model::{SeatInput, build_presentation};
    use crate::agent_dock::motion::OPEN_SCALE;
    use crate::agent_dock::placement::{DOCK_W, Rect, SEAT_TOP, seat_rect};
    use crate::agent_dock::status::SeatFlags;
    use gpui::TestAppContext;
    use std::cell::RefCell;

    #[test]
    fn a_real_move_at_the_same_window_position_counts_and_a_replay_does_not() {
        let at = |synthetic: bool| gpui::MouseMoveEvent {
            position: gpui::point(px(10.), px(5.)),
            pressed_button: Some(MouseButton::Left),
            synthetic,
            ..Default::default()
        };
        assert_eq!(drag_move_y(&at(false), 100.), Some(105.));
        // The window caught up with the pointer: the same window position, a
        // new display y, and it is a real move.
        assert_eq!(drag_move_y(&at(false), 140.), Some(145.));
        assert_eq!(drag_move_y(&at(true), 140.), None, "a replay is no motion");
    }

    fn input(id: &str, flags: SeatFlags) -> SeatInput {
        SeatInput {
            id: SeatId::Mono(id.into()),
            name: id.into(),
            mascot: "cat".into(),
            color: "#6f84a3".into(),
            flags,
            hidden: false,
            open: false,
        }
    }

    fn presentation(inputs: &[SeatInput]) -> DockPresentation {
        build_presentation(true, inputs, None)
    }

    fn sink() -> (ActionSink, Rc<RefCell<Vec<DockAction>>>) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        // The drag actions are left out here: a click is also a press and a
        // release, and the tests of the menu, hover and click look at the rest.
        let sink: ActionSink = Rc::new(move |action, _| {
            if !matches!(
                action,
                DockAction::DragPress { .. } | DockAction::DragMove { .. } | DockAction::DragEnd
            ) {
                log.borrow_mut().push(action);
            }
        });
        (sink, seen)
    }

    #[gpui::test]
    fn every_badge_has_its_own_marker(cx: &mut TestAppContext) {
        let p = presentation(&[
            input(
                "w",
                SeatFlags {
                    waiting: true,
                    ..Default::default()
                },
            ),
            input(
                "f",
                SeatFlags {
                    failed: true,
                    ..Default::default()
                },
            ),
            input(
                "l",
                SeatFlags {
                    limit: true,
                    ..Default::default()
                },
            ),
            input(
                "u",
                SeatFlags {
                    count: 120,
                    ..Default::default()
                },
            ),
            input("i", SeatFlags::default()),
        ]);
        let (sink, _) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        for marker in [
            "dock-badge-bang",
            "dock-badge-failed",
            "dock-badge-clock",
            "dock-badge-count",
        ] {
            assert!(cx.debug_bounds(marker).is_some(), "{marker}");
        }
        // The idle seat has a seat marker and no badge of its own.
        assert!(cx.debug_bounds("dock-seat-i").is_some());
    }

    #[gpui::test]
    fn a_seat_with_no_failure_has_no_red_dot(cx: &mut TestAppContext) {
        let p = presentation(&[input("a", SeatFlags::default())]);
        let (sink, _) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        assert!(cx.debug_bounds("dock-badge-failed").is_none());
    }

    #[gpui::test]
    fn pressing_moving_and_releasing_on_a_seat_sends_the_drag_actions(cx: &mut TestAppContext) {
        let p = presentation(&[input("a", SeatFlags::default())]);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let sink: ActionSink = Rc::new(move |action, _| log.borrow_mut().push(action));
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let start = cx.debug_bounds("dock-seat-a").unwrap().center();
        let moved = gpui::point(start.x, start.y + px(30.));
        cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
        let actions = seen.borrow();
        // The seat's own mouse down (the hover card steps aside) comes first.
        assert_eq!(
            actions
                .iter()
                .find(|a| matches!(a, DockAction::DragPress { .. })),
            Some(&DockAction::DragPress {
                pointer_y: start.y.as_f32()
            })
        );
        assert!(actions.contains(&DockAction::DragMove {
            pointer_y: moved.y.as_f32()
        }));
        assert!(actions.contains(&DockAction::DragEnd));
    }

    #[gpui::test]
    fn a_move_with_no_button_after_a_lost_mouse_up_ends_the_press(cx: &mut TestAppContext) {
        let p = presentation(&[input("a", SeatFlags::default())]);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let sink: ActionSink = Rc::new(move |action, _| log.borrow_mut().push(action));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let start = cx.debug_bounds("dock-seat-a").unwrap().center();
        cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
        // The up went elsewhere: the next move arrives with no button.
        cx.simulate_mouse_move(
            gpui::point(start.x, start.y + px(30.)),
            None,
            Default::default(),
        );
        assert_eq!(seen.borrow().last(), Some(&DockAction::DragEnd));
        let ends = |s: &Vec<DockAction>| s.iter().filter(|a| **a == DockAction::DragEnd).count();
        assert_eq!(ends(&seen.borrow()), 1);
        // Hovering afterwards sends nothing more.
        cx.simulate_mouse_move(start, None, Default::default());
        assert_eq!(ends(&seen.borrow()), 1);
    }

    #[gpui::test]
    fn a_click_on_a_seat_opens_its_panel(cx: &mut TestAppContext) {
        let p = presentation(&[
            input("a", SeatFlags::default()),
            input("b", SeatFlags::default()),
        ]);
        let (sink, seen) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let bounds = cx.debug_bounds("dock-seat-b").unwrap();
        cx.simulate_mouse_move(bounds.center(), None, Default::default());
        cx.simulate_click(bounds.center(), Default::default());
        // The pointer arrives first; the mouse down tells the hover card to step
        // aside, then the click opens.
        assert_eq!(
            *seen.borrow(),
            vec![
                DockAction::Hover(HoverEvent::Enter("b".into())),
                DockAction::Hover(HoverEvent::Click),
                DockAction::OpenPanel(SeatId::Mono("b".into()))
            ]
        );
    }

    #[gpui::test]
    fn a_right_click_on_a_seat_asks_for_the_menu_of_that_seat_and_opens_no_panel(
        cx: &mut TestAppContext,
    ) {
        let p = presentation(&[
            input("a", SeatFlags::default()),
            input("b", SeatFlags::default()),
        ]);
        let (sink, seen) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let at = cx.debug_bounds("dock-seat-b").unwrap().center();
        cx.simulate_mouse_move(at, None, Default::default());
        cx.simulate_mouse_down(at, MouseButton::Right, Default::default());
        cx.simulate_mouse_up(at, MouseButton::Right, Default::default());
        assert_eq!(
            *seen.borrow(),
            vec![
                DockAction::Hover(HoverEvent::Enter("b".into())),
                DockAction::Hover(HoverEvent::Click),
                DockAction::ShowMenu {
                    seat: Some(SeatId::Mono("b".into())),
                    at,
                }
            ],
            "one menu, for the seat, and no OpenPanel"
        );
    }

    #[gpui::test]
    fn a_right_click_below_the_seats_asks_for_the_menu_with_no_seat(cx: &mut TestAppContext) {
        let p = presentation(&[input("a", SeatFlags::default())]);
        let (sink, seen) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let at = gpui::point(px(5.), px(SLOT * 4.));
        cx.simulate_mouse_down(at, MouseButton::Right, Default::default());
        assert_eq!(
            *seen.borrow(),
            vec![
                DockAction::Hover(HoverEvent::Click),
                DockAction::ShowMenu { seat: None, at }
            ]
        );
    }

    #[gpui::test]
    fn hovering_a_seat_reports_enter_and_leave_with_its_key(cx: &mut TestAppContext) {
        let p = presentation(&[
            input("a", SeatFlags::default()),
            input("b", SeatFlags::default()),
        ]);
        let (sink, seen) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let on_b = cx.debug_bounds("dock-seat-b").unwrap().center();
        cx.simulate_mouse_move(on_b, None, Default::default());
        assert_eq!(
            *seen.borrow(),
            vec![DockAction::Hover(HoverEvent::Enter("b".into()))]
        );
        let away = gpui::point(px(5.), px(SLOT * 6.));
        cx.simulate_mouse_move(away, None, Default::default());
        assert_eq!(
            seen.borrow().last(),
            Some(&DockAction::Hover(HoverEvent::Leave("b".into())))
        );
    }

    #[gpui::test]
    fn scrolling_the_column_reports_a_scroll(cx: &mut TestAppContext) {
        let inputs: Vec<SeatInput> = (0..40)
            .map(|i| input(&i.to_string(), SeatFlags::default()))
            .collect();
        let (sink, seen) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, presentation(&inputs), 1.));
        let at = cx.debug_bounds("dock-seat-1").unwrap().center();
        cx.simulate_event(gpui::ScrollWheelEvent {
            position: at,
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-30.))),
            modifiers: Default::default(),
            touch_phase: gpui::TouchPhase::Moved,
        });
        assert!(
            seen.borrow()
                .contains(&DockAction::Hover(HoverEvent::Scroll)),
            "{:?}",
            seen.borrow()
        );
    }

    #[gpui::test]
    fn the_view_notifies_only_when_the_presentation_changes(cx: &mut TestAppContext) {
        let p = presentation(&[input("a", SeatFlags::default())]);
        let (sink, _) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p.clone(), 1.));
        view.update(cx, |view, _| {
            assert!(!view.set(&p, 1.));
            assert!(view.set(&p, 1.2));
            let other = presentation(&[input("b", SeatFlags::default())]);
            assert!(view.set(&other, 1.2));
        });
    }

    #[gpui::test]
    fn seats_keep_their_size_when_they_do_not_fit(cx: &mut TestAppContext) {
        let inputs: Vec<SeatInput> = (0..30)
            .map(|i| input(&i.to_string(), SeatFlags::default()))
            .collect();
        let (sink, _) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, presentation(&inputs), 1.));
        let first = cx.debug_bounds("dock-seat-0").unwrap();
        assert_eq!(first.size.height, gpui::px(SLOT));
    }

    #[gpui::test]
    fn the_edge_fades_show_only_at_an_end_that_can_scroll(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let inputs: Vec<SeatInput> = (0..40)
            .map(|i| input(&i.to_string(), SeatFlags::default()))
            .collect();
        let (sink, _) = sink();
        let scroll = ScrollHandle::new();
        let handle = scroll.clone();
        let (_view, cx) = cx.add_window_view(|_, _| {
            DockView::new(sink, presentation(&inputs), 1.).with_scroll_handle(handle)
        });
        assert!(cx.debug_bounds("dock-fade-top").is_none());
        assert!(cx.debug_bounds("dock-fade-bottom").is_some());
        scroll.set_offset(gpui::point(px(0.), px(-2. * PITCH)));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(cx.debug_bounds("dock-fade-top").is_some());
        assert!(cx.debug_bounds("dock-fade-bottom").is_some());
        let max = scroll.max_offset().y.as_f32();
        scroll.set_offset(gpui::point(px(0.), px(-max)));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert!(cx.debug_bounds("dock-fade-top").is_some());
        assert!(cx.debug_bounds("dock-fade-bottom").is_none());
    }

    #[gpui::test]
    fn the_seat_column_scroll_moves_the_drawn_seats_as_the_ghost_rect_expects(
        cx: &mut TestAppContext,
    ) {
        // Regression for the ghost opening beside the wrong seat: the rect the
        // controller computes (placement::seat_rect with the scroll) is where
        // the view draws the seat.
        cx.update(|cx| cx.set_reduce_motion(true));
        let inputs: Vec<SeatInput> = (0..40)
            .map(|i| input(&i.to_string(), SeatFlags::default()))
            .collect();
        let (sink, _) = sink();
        let scroll = ScrollHandle::new();
        let handle = scroll.clone();
        let (_view, cx) = cx.add_window_view(|_, _| {
            DockView::new(sink, presentation(&inputs), 1.).with_scroll_handle(handle)
        });
        let window_h = cx.update(|window, _| window.viewport_size().height.as_f32());
        let dock = Rect::new(0., 0., DOCK_W, window_h);
        let at_top = cx.debug_bounds("dock-seat-3").unwrap();
        assert_eq!(at_top.origin.y.as_f32(), seat_rect(dock, 3., 1., 0.).y);
        assert_eq!(at_top.origin.x.as_f32(), seat_rect(dock, 3., 1., 0.).x);
        assert!(scroll.max_offset().y.as_f32() > 2. * PITCH);
        scroll.set_offset(gpui::point(px(0.), px(-2. * PITCH)));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let amount = -scroll.offset().y.as_f32();
        assert_eq!(amount, 2. * PITCH);
        let scrolled = cx.debug_bounds("dock-seat-3").unwrap();
        assert_eq!(
            scrolled.origin.y.as_f32(),
            seat_rect(dock, 3., 1., amount).y
        );
    }

    #[gpui::test]
    fn a_seat_that_leaves_shrinks_away_and_takes_no_click_unless_motion_is_reduced(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(false));
        let both = presentation(&[
            input("a", SeatFlags::default()),
            input("b", SeatFlags::default()),
        ]);
        let only_b = presentation(&[input("b", SeatFlags::default())]);
        let (sink, seen) = sink();
        let (view, cx) = cx.add_window_view(|_, _| DockView::new(sink, both, 1.));
        view.update(cx, |view, cx| {
            // Skip the appear: put every spring at rest.
            view.motion.advance(10., Reduced::new(false));
            assert!(view.set(&only_b, 1.));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("dock-seat-a").is_some(),
            "drawn while it shrinks"
        );
        let click = cx.debug_bounds("dock-seat-a").unwrap().center();
        cx.simulate_click(click, Default::default());
        assert!(seen.borrow().is_empty(), "a seat that left takes no click");
        view.update(cx, |view, cx| {
            view.motion.advance(10., Reduced::new(false));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("dock-seat-a").is_none(),
            "gone once it is nothing"
        );
    }

    #[gpui::test]
    fn a_seat_that_leaves_is_gone_at_once_under_reduced_motion(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let both = presentation(&[
            input("a", SeatFlags::default()),
            input("b", SeatFlags::default()),
        ]);
        let only_b = presentation(&[input("b", SeatFlags::default())]);
        let (sink, _) = sink();
        let (view, cx) = cx.add_window_view(|_, _| DockView::new(sink, both, 1.));
        assert!(cx.debug_bounds("dock-seat-a").is_some());
        view.update(cx, |view, cx| {
            assert!(view.set(&only_b, 1.));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("dock-seat-a").is_none());
        assert_eq!(
            cx.debug_bounds("dock-seat-b").unwrap().origin.y.as_f32(),
            SEAT_TOP
        );
    }

    #[gpui::test]
    fn a_new_seat_starts_at_scale_zero_with_springs_and_full_size_when_reduced(
        cx: &mut TestAppContext,
    ) {
        let p = presentation(&[input("a", SeatFlags::default())]);
        cx.update(|cx| cx.set_reduce_motion(false));
        let (sink1, _) = sink();
        // Start with no seat and the pointer away from the handle, so no repaint
        // steps a spring with a real time delta before the seat arrives.
        let (view, vcx) =
            cx.add_window_view(|_, _| DockView::new(sink1, DockPresentation::default(), 1.));
        vcx.simulate_mouse_move(gpui::point(px(500.), px(500.)), None, Default::default());
        vcx.run_until_parked();
        view.update(vcx, |view, cx| {
            assert!(view.set(&p, 1.));
            cx.notify();
        });
        // One render: the first frame of the appear has a zero time step.
        view.update(vcx, |view, _| {
            assert_eq!(view.motion.pose("a").unwrap().scale, 0.);
        });
        cx.update(|cx| cx.set_reduce_motion(true));
        let (sink2, _) = sink();
        let (view, _) = cx.add_window_view(|_, _| DockView::new(sink2, p, 1.));
        view.update(cx, |view, _| {
            assert_eq!(view.motion.pose("a").unwrap().scale, 1.);
        });
    }

    #[gpui::test]
    fn the_drawn_slot_of_a_moving_seat_is_published_for_the_ghost(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(false));
        let ab = presentation(&[
            input("a", SeatFlags::default()),
            input("b", SeatFlags::default()),
        ]);
        let ba = presentation(&[
            input("b", SeatFlags::default()),
            input("a", SeatFlags::default()),
        ]);
        let (sink, _) = sink();
        let drawn = DrawnSeats::default();
        let published = drawn.clone();
        let (view, cx) =
            cx.add_window_view(|_, _| DockView::new(sink, ab, 1.).with_drawn_seats(drawn));
        view.update(cx, |view, cx| {
            view.motion.advance(10., Reduced::new(false));
            assert!(view.set(&ba, 1.));
            cx.notify();
        });
        cx.run_until_parked();
        // The roster order is b, a, but the seats still sit at their old slots.
        let slots = published.borrow().clone();
        assert!(slots["a"] < 1. && slots["a"] >= 0., "{slots:?}");
        assert!(slots["b"] > 0. && slots["b"] <= 1., "{slots:?}");
    }

    fn mono(id: &str, hidden: bool, open: bool) -> SeatInput {
        SeatInput {
            hidden,
            open,
            // A hidden Mono has a seat only while it waits for the owner.
            flags: SeatFlags {
                waiting: hidden,
                ..Default::default()
            },
            ..input(id, SeatFlags::default())
        }
    }

    fn view_with<'a>(
        cx: &'a mut TestAppContext,
        inputs: &[SeatInput],
        edge: Edge,
    ) -> (gpui::Entity<DockView>, &'a mut gpui::VisualTestContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (sink, _) = sink();
        let p = presentation(inputs);
        cx.add_window_view(|_, _| DockView::new(sink, p, 1.).with_edge(edge))
    }

    #[gpui::test]
    fn the_dock_is_one_shape_flush_to_the_right_edge_with_the_seats_on_it(cx: &mut TestAppContext) {
        let (_view, cx) = view_with(
            cx,
            &[mono("a", false, false), mono("b", false, false)],
            Edge::Right,
        );
        let window = cx.update(|window, _| window.viewport_size());
        let shape = cx.debug_bounds("dock-shape").unwrap();
        assert_eq!(shape.right(), window.width, "flush on the right edge");
        assert_eq!(shape.origin.x.as_f32(), 0.);
        assert_eq!(
            shape.origin.y.as_f32(),
            0.,
            "the top flare starts the window"
        );
        assert_eq!(
            shape.bottom().as_f32(),
            window.height.as_f32() - (HANDLE_ZONE - FLARE),
            "the bottom flare ends above the rest of the handle strip"
        );
        // Both seats stand on the band: below the flare, above the handle strip.
        for key in ["dock-seat-a", "dock-seat-b"] {
            let seat = cx.debug_bounds(key).unwrap();
            assert!(shape.contains(&seat.origin) && shape.contains(&seat.bottom_right()));
            assert!(seat.origin.y.as_f32() >= FLARE + SHAPE_PAD);
        }
        let a = cx.debug_bounds("dock-seat-a").unwrap();
        assert_eq!(
            a.origin.y.as_f32(),
            FLARE + SHAPE_PAD,
            "pad 10 under the band top"
        );
        let outline = look::shape_outline(
            shape.size.width.as_f32(),
            shape.size.height.as_f32(),
            look::SHAPE_RADIUS,
            FLARE,
            Edge::Right,
        );
        assert!(outline.iter().any(|p| p[0] == shape.size.width.as_f32()));
        assert!(!outline.iter().any(|p| p[0] > shape.size.width.as_f32()));
    }

    #[gpui::test]
    fn the_dock_is_flush_to_the_left_edge_and_mirrors_its_parts(cx: &mut TestAppContext) {
        let (_view, cx) = view_with(cx, &[mono("a", false, true)], Edge::Left);
        let shape = cx.debug_bounds("dock-shape").unwrap();
        assert_eq!(shape.origin.x.as_f32(), 0., "flush on the left edge");
        let outline = look::shape_outline(
            shape.size.width.as_f32(),
            shape.size.height.as_f32(),
            look::SHAPE_RADIUS,
            FLARE,
            Edge::Left,
        );
        assert!(outline.iter().any(|p| p[0] == 0.));
        assert!(!outline.iter().any(|p| p[0] < 0.));
        // The handle's hit area is mirrored to the screen side too: its box
        // reaches the left edge's side of the window.
        let handle = cx.debug_bounds("dock-handle").unwrap();
        assert!(handle.origin.x.as_f32() < DOCK_W / 2.);
        let seat = cx.debug_bounds("dock-seat-a").unwrap();
        assert_eq!(seat.origin.x.as_f32(), SIDE_PAD, "pad on the edge side too");
    }

    #[gpui::test]
    fn a_seat_is_44_with_a_40_avatar_and_no_circle(cx: &mut TestAppContext) {
        let (_view, cx) = view_with(cx, &[mono("a", false, false)], Edge::Right);
        let seat = cx.debug_bounds("dock-seat-a").unwrap();
        assert_eq!(
            (seat.size.width.as_f32(), seat.size.height.as_f32()),
            (44., 44.)
        );
        let avatar = cx.debug_bounds("dock-avatar-a").unwrap();
        assert_eq!(
            (avatar.size.width.as_f32(), avatar.size.height.as_f32()),
            (40., 40.)
        );
        assert!(
            cx.debug_bounds("dock-waiting-ring").is_none(),
            "an idle seat has no ring of any kind"
        );
    }

    #[gpui::test]
    fn the_open_seat_is_drawn_at_scale_1_12_with_no_extra_indicator(cx: &mut TestAppContext) {
        let (_view, cx) = view_with(
            cx,
            &[mono("a", false, false), mono("b", false, true)],
            Edge::Right,
        );
        let side = |cx: &mut gpui::VisualTestContext, key: &'static str| {
            cx.debug_bounds(key).unwrap().size.width.as_f32()
        };
        // Layout bounds are whole pixels: 44.8 is reported as 45.
        assert_eq!(
            side(cx, "dock-avatar-b"),
            (AVATAR * OPEN_SCALE).round(),
            "the open seat is 1.12 times larger"
        );
        assert_eq!(side(cx, "dock-avatar-a"), AVATAR);
        // openbot marks the open seat only with the scale (and the neck).
        assert!(cx.debug_bounds("dock-open-indicator").is_none());
    }

    #[gpui::test]
    fn only_a_waiting_seat_has_a_status_ring(cx: &mut TestAppContext) {
        let p = presentation(&[input(
            "w",
            SeatFlags {
                waiting: true,
                ..Default::default()
            },
        )]);
        let (sink, _) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        assert!(cx.debug_bounds("dock-waiting-ring").is_some());
        assert!(cx.debug_bounds("dock-badge-bang").is_some());
    }

    #[gpui::test]
    fn badges_sit_at_the_avatars_bottom_right_with_openbots_sizes(cx: &mut TestAppContext) {
        let seat = |id: &str, flags: SeatFlags| input(id, flags);
        let p = presentation(&[
            seat(
                "w",
                SeatFlags {
                    waiting: true,
                    ..Default::default()
                },
            ),
            seat(
                "u",
                SeatFlags {
                    count: 3,
                    ..Default::default()
                },
            ),
        ]);
        let (sink, _) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let dims = |cx: &mut gpui::VisualTestContext, key: &'static str| {
            let b = cx.debug_bounds(key).unwrap();
            (b.size.width.as_f32(), b.size.height.as_f32())
        };
        // Waiting: an 18 body and a 24 outer; unread: 16 tall body, 22 outer.
        assert_eq!(dims(cx, "dock-badge-bang"), (BANG_BODY, BANG_BODY));
        let ring = cx.debug_bounds("dock-badge-bang-ring").unwrap();
        assert_eq!(ring.size.height.as_f32(), BANG_BODY + 2. * BANG_RING);
        let count = cx.debug_bounds("dock-badge-count").unwrap();
        assert_eq!(count.size.height.as_f32(), COUNT_BODY);
        let count_ring = cx.debug_bounds("dock-badge-count-ring").unwrap();
        assert_eq!(count_ring.size.height.as_f32(), 22.);
        // Bottom-right of the avatar: the ring's outer edge is 5 past the
        // right side and 3 past the bottom.
        let avatar = cx.debug_bounds("dock-avatar-w").unwrap();
        assert_eq!(ring.right().as_f32(), avatar.right().as_f32() + 5.);
        assert_eq!(ring.bottom().as_f32(), avatar.bottom().as_f32() + 3.);
        assert!(ring.center().y > avatar.center().y && ring.center().x > avatar.center().x);
    }

    #[gpui::test]
    fn the_handle_sits_in_the_bottom_strip_and_the_marker_only_on_the_first_temporary_seat(
        cx: &mut TestAppContext,
    ) {
        let (view, cx) = view_with(
            cx,
            &[
                mono("a", false, false),
                mono("b", true, false),
                mono("c", true, false),
            ],
            Edge::Right,
        );
        let handle = cx.debug_bounds("dock-handle").unwrap();
        let window = cx.update(|window, _| window.viewport_size());
        let band_end = window.height.as_f32() - HANDLE_ZONE;
        assert!(
            handle.origin.y.as_f32() >= band_end - 0.5,
            "below the band's bottom end"
        );
        assert!(handle.bottom().as_f32() <= window.height.as_f32() + 0.5);
        assert!(
            handle.origin.x.as_f32() > 0. && handle.right().as_f32() <= window.width.as_f32() + 0.5,
            "on the screen side, inside the window"
        );
        let b = cx.debug_bounds("dock-seat-b").unwrap();
        let marker = cx.debug_bounds("dock-temporary-marker").unwrap();
        assert_eq!(
            marker.origin.y.as_f32(),
            b.origin.y.as_f32() - 6.,
            "on b, not c"
        );
        assert_eq!(
            (marker.size.width.as_f32(), marker.size.height.as_f32()),
            (24., 2.)
        );
        assert_eq!(marker.origin.x.as_f32() - b.origin.x.as_f32(), 10.);
        // Not while dragging.
        view.update(cx, |view, cx| {
            assert!(view.set_dragging(true));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("dock-temporary-marker").is_none());
        view.update(cx, |view, cx| {
            assert!(view.set_dragging(false));
            cx.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("dock-temporary-marker").is_some());
    }

    #[gpui::test]
    fn no_marker_on_a_temporary_seat_with_no_saved_seat_above_it(cx: &mut TestAppContext) {
        let (_view, cx) = view_with(
            cx,
            &[mono("a", true, false), mono("b", true, false)],
            Edge::Right,
        );
        assert!(cx.debug_bounds("dock-seat-a").is_some());
        assert!(cx.debug_bounds("dock-temporary-marker").is_none());
    }

    #[gpui::test]
    fn no_marker_without_a_temporary_seat(cx: &mut TestAppContext) {
        let (_view, cx) = view_with(
            cx,
            &[mono("a", false, false), mono("b", false, false)],
            Edge::Right,
        );
        assert!(cx.debug_bounds("dock-temporary-marker").is_none());
    }

    #[gpui::test]
    fn pressing_the_handle_starts_the_drag_actions(cx: &mut TestAppContext) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let sink: ActionSink = Rc::new(move |action, _| log.borrow_mut().push(action));
        cx.update(|cx| cx.set_reduce_motion(true));
        let p = presentation(&[input("a", SeatFlags::default())]);
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        // A point on the arc itself (the box around it also holds empty corners).
        let window = cx.update(|window, _| window.viewport_size());
        let line = look::handle_polyline(window.width.as_f32(), 1., 0., Edge::Right);
        let on_arc = line[line.len() / 2];
        let at = point(
            px(on_arc[0]),
            px(window.height.as_f32() - HANDLE_ZONE + on_arc[1]),
        );
        let moved = gpui::point(at.x, at.y + px(30.));
        cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
        let actions = seen.borrow();
        assert!(actions.contains(&DockAction::DragPress {
            pointer_y: at.y.as_f32()
        }));
        assert!(actions.contains(&DockAction::DragMove {
            pointer_y: moved.y.as_f32()
        }));
        assert!(actions.contains(&DockAction::DragEnd));
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a, DockAction::OpenPanel(_))),
            "a press on the handle opens no panel"
        );
    }

    #[gpui::test]
    fn a_press_on_a_transparent_corner_starts_no_drag(cx: &mut TestAppContext) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let sink: ActionSink = Rc::new(move |action, _| log.borrow_mut().push(action));
        cx.update(|cx| cx.set_reduce_motion(true));
        let p = presentation(&[input("a", SeatFlags::default())]);
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let window = cx.update(|window, _| window.viewport_size());
        // Above the top shoulder, and the bottom inner corner.
        for y in [2., window.height.as_f32() - 2.] {
            let at = point(px(2.), px(y));
            cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
            cx.simulate_mouse_up(at, MouseButton::Left, Default::default());
        }
        assert!(
            !seen
                .borrow()
                .iter()
                .any(|a| matches!(a, DockAction::DragPress { .. })),
            "{:?}",
            seen.borrow()
        );
        // The same press on the seat does start one.
        let seat = cx.debug_bounds("dock-seat-a").unwrap().center();
        cx.simulate_mouse_down(seat, MouseButton::Left, Default::default());
        assert!(
            seen.borrow()
                .iter()
                .any(|a| matches!(a, DockAction::DragPress { .. }))
        );
    }

    #[gpui::test]
    fn the_waiting_ring_lies_outside_the_avatar_art_and_inside_the_slot(cx: &mut TestAppContext) {
        let p = presentation(&[input(
            "w",
            SeatFlags {
                waiting: true,
                ..Default::default()
            },
        )]);
        let (sink, _) = sink();
        cx.update(|cx| cx.set_reduce_motion(true));
        let (_view, cx) = cx.add_window_view(|_, _| DockView::new(sink, p, 1.));
        let ring = cx.debug_bounds("dock-waiting-ring").unwrap();
        let avatar = cx.debug_bounds("dock-avatar-w").unwrap();
        let slot = cx.debug_bounds("dock-seat-w").unwrap();
        assert_eq!(ring.origin.x.as_f32(), avatar.origin.x.as_f32() - 2.);
        assert_eq!(ring.origin.y.as_f32(), avatar.origin.y.as_f32() - 2.);
        assert_eq!(ring.right().as_f32(), avatar.right().as_f32() + 2.);
        assert_eq!(ring.bottom().as_f32(), avatar.bottom().as_f32() + 2.);
        assert!(ring.origin.x >= slot.origin.x && ring.origin.y >= slot.origin.y);
        assert!(ring.right() <= slot.right() && ring.bottom() <= slot.bottom());
    }

    #[test]
    fn the_view_sets_edge_and_dragging_and_reports_changes() {
        let (sink, _) = sink();
        let mut view = DockView::new(sink, DockPresentation::default(), 1.);
        assert!(!view.set_edge(Edge::Right));
        assert!(view.set_edge(Edge::Left));
        assert!(!view.set_dragging(false));
        assert!(view.set_dragging(true));
        assert!(!view.set_dragging(true));
    }
}
