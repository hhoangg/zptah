//! The dock window's content (spec 6, 10.3 option C): one solid shape in the
//! window frame color, flush against the screen edge, with the seat column on
//! it and a drag handle arc above it (see `look`). The window is exactly as
//! wide as a seat, so it has no empty area to click through.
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
use super::neck::{Neck, Scene};
use super::placement::{
    AVATAR, Edge, HANDLE_ZONE, PADDING, PITCH, Point, Rect, SHAPE_PAD, SIDE_PAD, SLOT,
};
use super::status::{Badge, DockState};
use crate::monos::avatar::avatar;
use gpui::{
    AnyElement, App, Context, Hsla, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    PathBuilder, Render, ScrollHandle, Styled, Window, canvas, div, hsla, point, prelude::*, px,
    rgb,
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
    /// The button went down on the dock; `pointer_y` is in the window (7.3).
    DragPress { pointer_y: f32 },
    /// The pointer moved with the button held.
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
    /// The screen edge the dock is flush against; the shape, the handle and the
    /// open indicator mirror with it.
    edge: Edge,
    /// The pointer is over the drag handle.
    handle_hover: bool,
    /// The dock is being dragged along its edge (set by the controller).
    dragging: bool,
}

const AMBER: u32 = 0xf5a524;
const RED: u32 = 0xe5484d;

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

    fn badge(seat: &Seat, s: f32) -> Option<AnyElement> {
        let size = 14. * s;
        let base = div()
            .absolute()
            .top(px(0.))
            .right(px(0.))
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(size))
            .h(px(size))
            .rounded_full()
            .text_size(px(9. * s))
            .text_color(rgb(0xffffff))
            .border_1()
            // A cut-out in the shape's color, so the badge reads on any avatar.
            .border_color(look::dock_fill());
        match seat.badge {
            Badge::None => None,
            Badge::Bang => Some(
                base.debug_selector(|| "dock-badge-bang".into())
                    .bg(rgb(AMBER))
                    .child("!")
                    .into_any_element(),
            ),
            // A 1 px cut-out (base) tells it from the amber "!" without color alone.
            Badge::RedDot => Some(
                base.debug_selector(|| "dock-badge-failed".into())
                    .w(px(size * 0.7))
                    .min_w(px(size * 0.7))
                    .h(px(size * 0.7))
                    .bg(rgb(RED))
                    .into_any_element(),
            ),
            Badge::Clock => Some(
                base.debug_selector(|| "dock-badge-clock".into())
                    .bg(rgb(0x6b7280))
                    .child("\u{23f2}")
                    .into_any_element(),
            ),
            Badge::Count(_) => seat.badge.label().map(|label| {
                base.debug_selector(|| "dock-badge-count".into())
                    .px(px(3. * s))
                    .bg(rgb(0x3b82f6))
                    .child(label)
                    .into_any_element()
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
                .child(avatar(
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
                            .inset_0()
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
        let indicator = (pose.present && seat.open).then(|| {
            let r = look::indicator_rect(slot_box, self.edge, s);
            div()
                .debug_selector(|| "dock-open-indicator".into())
                .absolute()
                .left(px(r.x))
                .top(px(r.y))
                .w(px(r.w))
                .h(px(r.h))
                .rounded_full()
                .bg(crate::theme::accent_color())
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
            .children(marker)
            .children(indicator);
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

fn ring() -> Hsla {
    if crate::theme::is_light() {
        hsla(0., 0., 0., 0.18)
    } else {
        hsla(0., 0., 1., 0.22)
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
        let zone = HANDLE_ZONE * s;
        let content_h = (keys.len() as f32 * PITCH + PADDING - HANDLE_ZONE).max(0.) * s;
        let edge = self.edge;
        let radius = look::SHAPE_RADIUS * s;
        // The one shape: the window below the handle zone, in the frame color.
        let shape_paint = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let outline = look::shape_outline(
                    bounds.size.width.as_f32(),
                    bounds.size.height.as_f32(),
                    radius,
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
            .top(px(zone))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
            .child(shape_paint);
        // The drag handle: an arc over the shape that thickens on hover and
        // while dragging. Its zone is the whole strip above the shape.
        let state = look::handle_state(self.handle_hover, self.dragging);
        let stroke = look::handle_stroke(state) * s;
        let lift = look::handle_lift(state) * s;
        let arc = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let arc = look::handle_arc(
                    bounds.size.width.as_f32(),
                    bounds.size.height.as_f32(),
                    lift,
                    edge,
                );
                let line = look::handle_polyline(arc);
                let fill = look::dock_fill();
                crate::visuals::paint_path(&line, bounds.origin, 1., stroke, false, fill, window);
                // Round caps: a dot of the stroke's width on each end.
                for end in [arc[0], arc[3]] {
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
        let handle = div()
            .id("dock-handle")
            .debug_selector(|| "dock-handle".into())
            .absolute()
            .top(px(0.))
            .left(px(0.))
            .right(px(0.))
            .h(px(zone))
            .cursor(look::handle_cursor(self.dragging))
            .on_hover(cx.listener(|this, hovering: &bool, _, cx| {
                if this.handle_hover != *hovering {
                    this.handle_hover = *hovering;
                    cx.notify();
                }
            }))
            .child(arc);
        // The column scrolls inside the window when the seats do not fit the
        // work area (6.1.1). The window never grows past the work area.
        let column = div()
            .id("dock-column")
            .absolute()
            .top(px(zone))
            .left(px(0.))
            .right(px(0.))
            .bottom(px(0.))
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
        // The press, drag and menu belong to the whole dock, handle included.
        let body = div()
            .id("dock-body")
            .relative()
            .size_full()
            .when(self.dragging, |d| d.cursor(gpui::CursorStyle::ClosedHand))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.pressing = true;
                    let pointer_y = event.position.y.as_f32();
                    (this.sink)(DockAction::DragPress { pointer_y }, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    let pointer_y = event.position.y.as_f32();
                    (this.sink)(DockAction::DragMove { pointer_y }, cx);
                } else if this.pressing {
                    // The button-up never reached the dock (it went up over
                    // another window): a move with no button held ends the press.
                    this.pressing = false;
                    (this.sink)(DockAction::DragEnd, cx);
                }
            }))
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
            .child(handle)
            .child(column)
            .into_any_element();
        self.tuck.wrap(body, window, cx)
    }
}

/// The ghost window's content (8.2, D7 neck): the ghost's rounded rectangle in
/// the panel's colors, with no chat inside, and the neck between the seat and
/// it, drawn by one `canvas`. The window is sized to the content (see
/// `neck::scene`), so everything is drawn relative to the window's origin.
#[derive(Default)]
pub(crate) struct GhostView {
    scene: Option<Scene>,
    /// The frame last applied to the window, to skip a `setFrame` under 1 px.
    applied: Option<Rect>,
}

impl GhostView {
    /// Takes the next scene. Returns the window frame to set, when it moved by
    /// 1 px or more. Repaints only when something changed, so a resting panel
    /// costs no frames.
    pub(crate) fn set_scene(
        &mut self,
        scene: Option<Scene>,
        cx: &mut Context<Self>,
    ) -> Option<Rect> {
        let frame = scene
            .and_then(|s| super::ghost::needs_frame(self.applied, s.window).then_some(s.window));
        if let Some(frame) = frame {
            self.applied = Some(frame);
        }
        if scene.is_none() {
            self.applied = None;
        }
        if self.scene != scene {
            self.scene = scene;
            cx.notify();
        }
        frame
    }
}

impl Render for GhostView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let root = div().id("dock-ghost").size_full().relative();
        let Some(scene) = self.scene else {
            return root;
        };
        // Relative to the frame the window really has: it keeps its last frame
        // while a new one is under 1 px away.
        let frame = self.applied.unwrap_or(scene.window);
        let (ox, oy) = (frame.x, frame.y);
        let neck = scene.neck.map(|neck| {
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| paint_neck(&neck, bounds.origin, ox, oy, window),
            )
            .absolute()
            .size_full()
        });
        let body = scene.body.map(|b| {
            div()
                .absolute()
                .left(px(b.x - ox))
                .top(px(b.y - oy))
                .w(px(b.w))
                .h(px(b.h))
                .rounded(px(12.))
                .bg(crate::theme::floating_fill())
                .border_1()
                .border_color(ring())
        });
        root.children(neck).children(body)
    }
}

/// Paints the neck: a filled bridge in the panel's fill and a hairline along
/// its two curved sides, in the panel's border color.
fn paint_neck(
    neck: &Neck,
    origin: gpui::Point<gpui::Pixels>,
    ox: f32,
    oy: f32,
    window: &mut Window,
) {
    let at = |p: Point| origin + point(px(p.x - ox), px(p.y - oy));
    let top = neck.top_curve();
    let bottom = neck.bottom_curve();
    let mut fill_path = PathBuilder::fill();
    fill_path.move_to(at(top[0]));
    fill_path.cubic_bezier_to(at(top[3]), at(top[1]), at(top[2]));
    fill_path.line_to(at(bottom[3]));
    fill_path.cubic_bezier_to(at(bottom[0]), at(bottom[2]), at(bottom[1]));
    fill_path.close();
    if let Ok(path) = fill_path.build() {
        window.paint_path(path, crate::theme::floating_fill());
    }
    for curve in [top, bottom] {
        let mut line = PathBuilder::stroke(px(1.));
        line.move_to(at(curve[0]));
        line.cubic_bezier_to(at(curve[3]), at(curve[1]), at(curve[2]));
        if let Ok(path) = line.build() {
            window.paint_path(path, ring());
        }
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
            HANDLE_ZONE,
            "below the handle zone"
        );
        assert_eq!(shape.bottom(), window.height);
        // Both seats stand on that one shape; there is no per-seat circle.
        for key in ["dock-seat-a", "dock-seat-b"] {
            let seat = cx.debug_bounds(key).unwrap();
            assert!(shape.contains(&seat.origin) && shape.contains(&seat.bottom_right()));
        }
        let outline = look::shape_outline(
            shape.size.width.as_f32(),
            shape.size.height.as_f32(),
            look::SHAPE_RADIUS,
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
            Edge::Left,
        );
        assert!(outline.iter().any(|p| p[0] == 0.));
        assert!(!outline.iter().any(|p| p[0] < 0.));
        // The open indicator is on the inner side, which is the right here, in
        // the padding beside the seat.
        let seat = cx.debug_bounds("dock-seat-a").unwrap();
        let indicator = cx.debug_bounds("dock-open-indicator").unwrap();
        assert!(indicator.origin.x >= seat.right());
        assert!(indicator.right() <= shape.right());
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
    fn the_open_seat_is_drawn_at_scale_1_12_and_carries_an_indicator(cx: &mut TestAppContext) {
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
        let seat = cx.debug_bounds("dock-seat-b").unwrap();
        let avatar = cx.debug_bounds("dock-avatar-b").unwrap();
        let indicator = cx.debug_bounds("dock-open-indicator").unwrap();
        // Right dock: the inner side is the left; the indicator is in the pad,
        // clear of the seat and of the larger avatar.
        assert!(indicator.right() <= seat.origin.x);
        assert!(indicator.right() <= avatar.origin.x);
        assert!(indicator.origin.x.as_f32() >= 0.);
        assert!((indicator.center().y.as_f32() - seat.center().y.as_f32()).abs() <= 1.);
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
    fn the_handle_sits_above_the_shape_and_the_marker_only_on_the_first_temporary_seat(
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
        let shape = cx.debug_bounds("dock-shape").unwrap();
        assert_eq!(handle.origin.y.as_f32(), 0.);
        assert_eq!(handle.bottom(), shape.origin.y);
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
        let at = cx.debug_bounds("dock-handle").unwrap().center();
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
