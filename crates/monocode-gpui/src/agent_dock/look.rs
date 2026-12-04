//! The look of the dock (spec 6, owner's visual rework): ONE solid shape in the
//! window frame color, flush against the screen edge and rounded on the inner
//! side, with the seats on it; a drag handle arc above it; a short marker
//! above the first temporary seat (after the saved ones); an indicator on the open seat.
//!
//! Everything here is pure, so the tests need no window and no clock. Values
//! are in px of the dock window, y grows down. A function that takes `scale`
//! returns scaled px. The shapes are derived from circles and one cubic
//! bezier with the parameters below; the numbers (handle strokes, marker size
//! and offset, scales) are the owner's starting values to tune on the real dock.
use super::model::Seat;
use super::placement::{Edge, HANDLE_ZONE, Rect, SIDE_PAD};
use gpui::{CursorStyle, Hsla};

/// Stroke width of the handle arc at rest, on hover and while dragging.
pub(crate) const HANDLE_STROKE: f32 = 4.;
pub(crate) const HANDLE_STROKE_HOVER: f32 = 5.5;
pub(crate) const HANDLE_STROKE_DRAG: f32 = 6.;
/// How far the arc rises on hover and while dragging.
const HANDLE_LIFT_HOVER: f32 = 2.;
const HANDLE_LIFT_DRAG: f32 = 3.;

/// The temporary-start marker: a pill above the seat, centered on it.
pub(crate) const MARKER_W: f32 = 24.;
pub(crate) const MARKER_H: f32 = 2.;
/// How far its top sits above the seat's top.
pub(crate) const MARKER_RISE: f32 = 6.;
/// Distance from the seat's left side (the seat is 44 wide, so it is centered).
pub(crate) const MARKER_INSET: f32 = 10.;

/// The open-seat indicator: a thin pill centered in the side padding on the
/// inner side of the seat, so it never touches the (scaled) avatar.
pub(crate) const INDICATOR_W: f32 = 3.;
pub(crate) const INDICATOR_H: f32 = 16.;

/// Radius of the shape's rounded inner corners.
pub(crate) const SHAPE_RADIUS: f32 = 20.;
/// Points per quarter circle when the outline is flattened.
const ARC_STEPS: usize = 10;
/// Points of the flattened handle arc.
const HANDLE_STEPS: usize = 16;

/// The fill of the dock shape and of the badge cut-outs: the window frame
/// color of the theme (the shell surface, made opaque).
pub(crate) fn dock_fill() -> Hsla {
    crate::theme::background_base()
}

/// The handle's state, from the pointer and the drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HandleState {
    Rest,
    Hover,
    Dragging,
}

pub(crate) fn handle_state(hovered: bool, dragging: bool) -> HandleState {
    if dragging {
        HandleState::Dragging
    } else if hovered {
        HandleState::Hover
    } else {
        HandleState::Rest
    }
}

/// The arc's stroke width in px at 100 percent.
pub(crate) fn handle_stroke(state: HandleState) -> f32 {
    match state {
        HandleState::Rest => HANDLE_STROKE,
        HandleState::Hover => HANDLE_STROKE_HOVER,
        HandleState::Dragging => HANDLE_STROKE_DRAG,
    }
}

/// How far the arc is lifted in px at 100 percent.
pub(crate) fn handle_lift(state: HandleState) -> f32 {
    match state {
        HandleState::Rest => 0.,
        HandleState::Hover => HANDLE_LIFT_HOVER,
        HandleState::Dragging => HANDLE_LIFT_DRAG,
    }
}

/// An open hand over the handle, a closed one while the dock is dragged.
pub(crate) fn handle_cursor(dragging: bool) -> CursorStyle {
    if dragging {
        CursorStyle::ClosedHand
    } else {
        CursorStyle::OpenHand
    }
}

/// The handle's hit zone in the dock window of `width` px.
pub(crate) fn handle_rect(width: f32, scale: f32) -> Rect {
    Rect::new(0., 0., width, HANDLE_ZONE * scale)
}

/// The shape in a dock window of `width` by `height` px: the whole window
/// below the handle zone, so it touches the screen edge on its whole side.
pub(crate) fn shape_rect(width: f32, height: f32, scale: f32) -> Rect {
    let top = (HANDLE_ZONE * scale).min(height);
    Rect::new(0., top, width, height - top)
}

fn mirror(x: f32, width: f32, edge: Edge) -> f32 {
    match edge {
        Edge::Right => x,
        Edge::Left => width - x,
    }
}

/// The outline of a shape `width` by `height` px: straight and flush on the
/// screen-edge side, a quarter circle of `radius` on each inner corner. Points
/// run around the shape, in local coordinates; the path closes by itself.
pub(crate) fn shape_outline(width: f32, height: f32, radius: f32, edge: Edge) -> Vec<[f32; 2]> {
    let r = radius.min(width).min(height / 2.).max(0.);
    // Built for the right edge (inner side on the left), then mirrored.
    let mut points = vec![[width, 0.]];
    let corner = |points: &mut Vec<[f32; 2]>, cx: f32, cy: f32, from_deg: f32| {
        for i in 0..=ARC_STEPS {
            let a = (from_deg - 90. * i as f32 / ARC_STEPS as f32).to_radians();
            points.push([cx + r * a.cos(), cy + r * a.sin()]);
        }
    };
    // Top inner corner: from the top side round to the inner side.
    corner(&mut points, r, r, 270.);
    // Bottom inner corner: from the inner side round to the bottom side.
    corner(&mut points, r, height - r, 180.);
    points.push([width, height]);
    if edge == Edge::Left {
        for p in &mut points {
            p[0] = mirror(p[0], width, edge);
        }
    }
    points
}

/// Where the arch's two feet stand on the shape's top edge, as fractions of the
/// width: the inner foot is past the rounded corner, the edge foot is far enough
/// from the screen edge that its round cap is not clipped.
const ARCH_INNER_FOOT: f32 = 0.4;
const ARCH_EDGE_FOOT: f32 = 0.86;

/// The control points of the handle arc in a zone `width` by `zone_h` px: an
/// arch standing on the shape's top edge (both feet at `y = zone_h`), on the
/// straight part of that edge, with its crest in the zone. `lift` raises the
/// crest.
pub(crate) fn handle_arc(width: f32, zone_h: f32, lift: f32, edge: Edge) -> [[f32; 2]; 4] {
    let crest = zone_h * 0.25 - lift;
    let (a, b) = (width * ARCH_INNER_FOOT, width * ARCH_EDGE_FOOT);
    let pts = [[a, zone_h], [a, crest], [b, crest], [b, zone_h]];
    pts.map(|p| [mirror(p[0], width, edge), p[1]])
}

/// The arc flattened into a polyline, for stroking.
pub(crate) fn handle_polyline(arc: [[f32; 2]; 4]) -> Vec<[f32; 2]> {
    (0..=HANDLE_STEPS)
        .map(|i| {
            let t = i as f32 / HANDLE_STEPS as f32;
            let u = 1. - t;
            let w = [u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t];
            let mix = |k: usize| (0..4).map(|j| w[j] * arc[j][k]).sum::<f32>();
            [mix(0), mix(1)]
        })
        .collect()
}

/// The marker above a seat whose slot is `slot`. Its top is `MARKER_RISE` above
/// the seat's top and it is centered on the seat, so mirroring the dock leaves
/// it where it is.
pub(crate) fn marker_rect(slot: Rect, edge: Edge, scale: f32) -> Rect {
    let x = match edge {
        Edge::Right => slot.x + MARKER_INSET * scale,
        Edge::Left => slot.right() - (MARKER_INSET + MARKER_W) * scale,
    };
    Rect::new(
        x,
        slot.y - MARKER_RISE * scale,
        MARKER_W * scale,
        MARKER_H * scale,
    )
}

/// The open-seat indicator for a seat whose slot is `slot`: a thin pill
/// centered in the side padding on the inner side (the side facing the screen
/// center), centered vertically on the seat. It lies outside the slot, so
/// outside the avatar at any scale up to the open scale.
pub(crate) fn indicator_rect(slot: Rect, edge: Edge, scale: f32) -> Rect {
    let pad = SIDE_PAD * scale;
    let w = INDICATOR_W * scale;
    let x = match edge {
        Edge::Right => slot.x - pad + (pad - w) / 2.,
        Edge::Left => slot.right() + (pad - w) / 2.,
    };
    let h = INDICATOR_H * scale;
    Rect::new(x, slot.y + (slot.h - h) / 2., w, h)
}

/// Index of the seat that carries the marker: the first temporary seat that
/// follows saved seats. A temporary seat at index 0 has nothing above it to
/// mark off, so it gets none.
pub(crate) fn first_temporary(seats: &[Seat]) -> Option<usize> {
    seats
        .iter()
        .position(|seat| seat.temporary)
        .filter(|index| *index > 0)
}

/// The marker shows on the first temporary seat, and not while dragging.
pub(crate) fn shows_marker(is_first_temporary: bool, dragging: bool) -> bool {
    is_first_temporary && !dragging
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dock::model::{SeatId, SeatInput, build_presentation};
    use crate::agent_dock::motion::OPEN_SCALE;
    use crate::agent_dock::placement::{AVATAR, DOCK_W, PADDING, PITCH, SLOT};
    use crate::agent_dock::status::SeatFlags;

    fn xs(points: &[[f32; 2]]) -> (f32, f32) {
        let lo = points.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
        let hi = points.iter().map(|p| p[0]).fold(f32::MIN, f32::max);
        (lo, hi)
    }

    #[test]
    fn a_seat_is_44_with_a_40_avatar_on_the_shared_fill() {
        assert_eq!(SLOT, 44.);
        assert_eq!(AVATAR, 40.);
    }

    #[test]
    fn the_shape_is_the_window_below_the_handle_zone() {
        let r = shape_rect(DOCK_W, 3. * PITCH + PADDING, 1.);
        assert_eq!((r.x, r.y, r.w), (0., HANDLE_ZONE, DOCK_W));
        assert_eq!(r.bottom(), 3. * PITCH + PADDING);
        let big = shape_rect(DOCK_W * 1.4, (3. * PITCH + PADDING) * 1.4, 1.4);
        assert!((big.y - HANDLE_ZONE * 1.4).abs() < 1e-3);
    }

    #[test]
    fn the_outline_is_flush_on_the_right_edge_and_rounded_on_the_left() {
        let (w, h) = (44., 200.);
        let points = shape_outline(w, h, SHAPE_RADIUS, Edge::Right);
        let (lo, hi) = xs(&points);
        assert_eq!(hi, w, "touches the screen edge");
        assert!((lo - 0.).abs() < 1e-3, "reaches the inner side");
        // The edge side has square corners.
        assert!(points.contains(&[w, 0.]) && points.contains(&[w, h]));
        // The inner corners are cut: nothing at the inner top and bottom corners.
        assert!(
            !points
                .iter()
                .any(|p| p[0] < 1. && (p[1] < 1. || p[1] > h - 1.))
        );
        assert!(points.iter().all(|p| p[1] >= 0. && p[1] <= h));
    }

    #[test]
    fn the_outline_is_flush_on_the_left_edge_and_rounded_on_the_right() {
        let (w, h) = (44., 200.);
        let left = shape_outline(w, h, SHAPE_RADIUS, Edge::Left);
        let right = shape_outline(w, h, SHAPE_RADIUS, Edge::Right);
        let (lo, hi) = xs(&left);
        assert_eq!(lo, 0., "touches the screen edge");
        assert!((hi - w).abs() < 1e-3);
        assert!(left.contains(&[0., 0.]) && left.contains(&[0., h]));
        for (l, r) in left.iter().zip(&right) {
            assert_eq!(l[0], w - r[0]);
            assert_eq!(l[1], r[1]);
        }
    }

    #[test]
    fn a_tiny_shape_keeps_its_outline_inside_its_box() {
        let points = shape_outline(10., 12., SHAPE_RADIUS, Edge::Right);
        assert!(
            points
                .iter()
                .all(|p| (0. ..=10.).contains(&p[0]) && (0. ..=12.).contains(&p[1]))
        );
    }

    #[test]
    fn the_handle_thickens_on_hover_and_while_dragging() {
        assert_eq!(handle_stroke(handle_state(false, false)), 4.);
        assert_eq!(handle_stroke(handle_state(true, false)), 5.5);
        assert_eq!(handle_stroke(handle_state(false, true)), 6.);
        // Dragging wins over hover.
        assert_eq!(handle_stroke(handle_state(true, true)), 6.);
        assert!(handle_lift(HandleState::Dragging) > handle_lift(HandleState::Hover));
        assert_eq!(handle_lift(HandleState::Rest), 0.);
    }

    #[test]
    fn the_handle_cursor_is_grab_then_grabbing() {
        assert_eq!(handle_cursor(false), CursorStyle::OpenHand);
        assert_eq!(handle_cursor(true), CursorStyle::ClosedHand);
    }

    #[test]
    fn the_handle_arc_stands_on_the_shape_unclipped_and_mirrors() {
        let (w, zh) = (DOCK_W, HANDLE_ZONE);
        for state in [HandleState::Rest, HandleState::Hover, HandleState::Dragging] {
            let half = handle_stroke(state) / 2.;
            let arc = handle_arc(w, zh, handle_lift(state), Edge::Right);
            for p in handle_polyline(arc) {
                assert!(p[1] - half >= -1e-3, "{state:?} {p:?} leaves the top");
                assert!(p[1] <= zh + 1e-3, "{state:?} {p:?} sinks into the shape");
            }
            // Both feet stand on the shape's top edge, past its rounded corner,
            // and their round caps stay inside the window.
            for foot in [arc[0], arc[3]] {
                assert_eq!(foot[1], zh);
                assert!(foot[0] - half >= SHAPE_RADIUS, "{state:?} {foot:?}");
                assert!(foot[0] + half <= w, "{state:?} {foot:?}");
            }
            let left = handle_arc(w, zh, handle_lift(state), Edge::Left);
            for (a, b) in arc.iter().zip(&left) {
                assert_eq!(b[0], w - a[0]);
                assert_eq!(b[1], a[1]);
            }
        }
    }

    #[test]
    fn the_marker_is_a_24_by_2_pill_6_above_the_seat_and_centered() {
        let slot = Rect::new(956., 100., SLOT, SLOT);
        for edge in [Edge::Left, Edge::Right] {
            let m = marker_rect(slot, edge, 1.);
            assert_eq!((m.w, m.h), (24., 2.));
            assert_eq!(m.y, slot.y - 6.);
            assert_eq!(
                m.x - slot.x,
                10.,
                "{edge:?}: centered, so mirroring is a no-op"
            );
        }
        let big = marker_rect(Rect::new(0., 50., 44. * 1.5, 44. * 1.5), Edge::Right, 1.5);
        assert_eq!((big.w, big.h, big.y), (36., 3., 50. - 9.));
    }

    #[test]
    fn the_open_indicator_sits_in_the_inner_pad_outside_the_avatar_and_mirrors() {
        // The slot of a seat in a dock of `DOCK_W`, with the pad on both sides.
        let dock = Rect::new(936., 100., DOCK_W, 200.);
        let slot = Rect::new(dock.x + SIDE_PAD, 130., SLOT, SLOT);
        let open_avatar_overhang = (SLOT * OPEN_SCALE - SLOT) / 2.;
        let right = indicator_rect(slot, Edge::Right, 1.);
        assert!(
            right.x >= dock.x && right.right() <= slot.x,
            "in the left pad"
        );
        assert!(
            slot.x - right.right() > open_avatar_overhang,
            "clear of the avatar"
        );
        let left = indicator_rect(slot, Edge::Left, 1.);
        assert!(
            left.x >= slot.right() && left.right() <= dock.right(),
            "in the right pad"
        );
        assert!(left.x - slot.right() > open_avatar_overhang);
        // Mirror images around the slot.
        assert_eq!(slot.x - right.right(), left.x - slot.right());
        assert_eq!(right.y, left.y);
        assert_eq!(right.center().y, slot.center().y);
    }

    fn seats(temporary: &[bool]) -> Vec<Seat> {
        let inputs: Vec<SeatInput> = temporary
            .iter()
            .enumerate()
            .map(|(i, hidden)| SeatInput {
                id: SeatId::Mono(i.to_string()),
                name: i.to_string(),
                hidden: *hidden,
                // A hidden Mono shows only while it waits.
                flags: SeatFlags {
                    waiting: *hidden,
                    ..Default::default()
                },
                ..Default::default()
            })
            .collect();
        build_presentation(true, &inputs, None).seats
    }

    #[test]
    fn only_the_first_temporary_seat_after_saved_seats_is_found() {
        assert_eq!(first_temporary(&seats(&[false, false])), None);
        assert_eq!(first_temporary(&seats(&[false, true, true])), Some(1));
        // Temporary seats go after the saved ones, so a leading one moves down.
        assert_eq!(first_temporary(&seats(&[true, false, true])), Some(1));
        // With no saved seat the first temporary one is at index 0: no marker.
        assert_eq!(first_temporary(&seats(&[true, true])), None);
    }

    #[test]
    fn the_marker_hides_while_dragging() {
        assert!(shows_marker(true, false));
        assert!(!shows_marker(true, true));
        assert!(!shows_marker(false, false));
    }
}
