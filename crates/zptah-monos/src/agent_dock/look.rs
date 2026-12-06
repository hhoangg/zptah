//! The look of the dock (spec 6, 9): ONE solid shape in the dock fill, flush
//! against the screen edge, with the seats on it. Its ends follow openbot's
//! profile (behaviour and numbers only, no code): a convex shoulder of radius
//! 20 on the inner side, then a concave reverse fillet that flares into the
//! screen edge, meeting it 24 px beyond the band's end, at the top and at the
//! bottom. The drag handle is a quarter-circle arc under the bottom flare. A
//! short marker sits above the first temporary seat (after the saved ones).
//!
//! Everything here is pure, so the tests need no window and no clock. Values
//! are in px of the dock window, y grows down. A function that takes `scale`
//! returns scaled px.
pub use super::model::Seat;
use super::placement::{Edge, FLARE, HANDLE_ZONE, Rect};
use gpui::{CursorStyle, Hsla, rgb};

/// Stroke width of the handle arc at rest, on hover and while dragging.
pub(crate) const HANDLE_STROKE: f32 = 4.;
pub(crate) const HANDLE_STROKE_HOVER: f32 = 5.5;
pub(crate) const HANDLE_STROKE_DRAG: f32 = 6.;
/// How far the arc moves toward the rail (up, the handle is below it) on
/// hover and while dragging.
const HANDLE_LIFT_HOVER: f32 = 2.;
const HANDLE_LIFT_DRAG: f32 = 3.;
/// The handle arc is a quarter of a circle of this radius ...
pub(crate) const HANDLE_RADIUS: f32 = 24.;
/// ... whose centre is this far in from the screen edge and this far below the
/// band's end. The arc runs from the circle's top to its screen-side point.
pub(crate) const HANDLE_CENTER_IN: f32 = 34.5;
pub(crate) const HANDLE_CENTER_BELOW: f32 = 35.;
/// The width of the invisible band around the arc that takes the pointer.
pub(crate) const HANDLE_HIT: f32 = 20.;

/// The temporary-start marker: a pill above the seat, centered on it.
pub(crate) const MARKER_W: f32 = 24.;
pub(crate) const MARKER_H: f32 = 2.;
/// How far its top sits above the seat's top.
pub(crate) const MARKER_RISE: f32 = 6.;
/// Distance from the seat's left side (the seat is 44 wide, so it is centered).
pub(crate) const MARKER_INSET: f32 = 10.;

/// Radius of the convex shoulder on the band's inner corners.
pub(crate) const SHAPE_RADIUS: f32 = 20.;
/// Points per quarter circle when the outline is flattened.
const ARC_STEPS: usize = 10;
/// Points of the flattened handle arc.
const HANDLE_STEPS: usize = 16;

/// The dock fill in a dark and in a light theme (openbot's two values).
pub(crate) const DOCK_FILL_DARK: u32 = 0x0d0d0d;
pub(crate) const DOCK_FILL_LIGHT: u32 = 0xe8e8eb;

/// The fill of the dock shape, of the badge cut-outs and of the handle: one
/// opaque color per theme kind.
pub(crate) fn dock_fill() -> Hsla {
    fill_for(crate::theme::is_light())
}

/// The dock fill for a light or a dark theme.
pub(crate) fn fill_for(light: bool) -> Hsla {
    rgb(if light {
        DOCK_FILL_LIGHT
    } else {
        DOCK_FILL_DARK
    })
    .into()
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

/// How far the arc moves toward the rail (up) in px at 100 percent.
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

/// The handle's strip in the dock window of `width` by `height` px: the zone
/// below the band's bottom end. Its y is where the band ends; `handle_polyline`
/// and `handle_hit_rect` are in this strip's coordinates.
pub(crate) fn handle_zone(width: f32, height: f32, scale: f32) -> Rect {
    let h = (HANDLE_ZONE * scale).min(height);
    Rect::new(0., height - h, width, h)
}

/// The shape in a dock window of `width` by `height` px: the band and a flare
/// zone at each end, so it touches the screen edge on its whole side. Below
/// it lies the rest of the handle zone.
pub(crate) fn shape_rect(width: f32, height: f32, scale: f32) -> Rect {
    let below = ((HANDLE_ZONE - FLARE) * scale).min(height);
    Rect::new(0., 0., width, height - below)
}

fn mirror(x: f32, width: f32, edge: Edge) -> f32 {
    match edge {
        Edge::Right => x,
        Edge::Left => width - x,
    }
}

/// The outline of a shape `width` by `height` px that includes a `flare` zone
/// at each end: from the screen edge a concave quarter circle of radius
/// `flare` curves in to the band's end line, the line runs to the inner side,
/// a convex quarter circle of `radius` turns down the inner side, and the
/// bottom end mirrors the top. Points run around the shape, in local
/// coordinates; the path closes by itself along the screen edge.
pub(crate) fn shape_outline(
    width: f32,
    height: f32,
    radius: f32,
    flare: f32,
    edge: Edge,
) -> Vec<[f32; 2]> {
    let f = flare.min(width).min(height / 2.).max(0.);
    let r = radius.min(width - f).min((height - 2. * f) / 2.).max(0.);
    // Built for the right edge (inner side on the left), then mirrored.
    let mut points = Vec::new();
    // A quarter circle around (cx, cy) of `rad`, from `from_deg` by `sweep`.
    let arc =
        |points: &mut Vec<[f32; 2]>, cx: f32, cy: f32, rad: f32, from_deg: f32, sweep: f32| {
            for i in 0..=ARC_STEPS {
                let a = (from_deg + sweep * i as f32 / ARC_STEPS as f32).to_radians();
                points.push([cx + rad * a.cos(), cy + rad * a.sin()]);
            }
        };
    // Top flare: from the screen edge at the window's top to the band's end.
    arc(&mut points, width - f, 0., f, 0., 90.);
    // Top shoulder: from the band's end line round to the inner side.
    arc(&mut points, r, f + r, r, 270., -90.);
    // Bottom shoulder: from the inner side round to the band's end line.
    arc(&mut points, r, height - f - r, r, 180., -90.);
    // Bottom flare: from the band's end line out to the screen edge.
    arc(&mut points, width - f, height, f, 270., 90.);
    if edge == Edge::Left {
        for p in &mut points {
            p[0] = mirror(p[0], width, edge);
        }
    }
    points
}

/// The handle arc flattened into a polyline for stroking, in the handle
/// strip's coordinates (origin at the band's end line, see `handle_zone`), for
/// a window `width` px wide. A quarter circle from its top to its screen-side
/// point; `lift` (px at 100 percent) moves it toward the rail.
pub(crate) fn handle_polyline(width: f32, scale: f32, lift: f32, edge: Edge) -> Vec<[f32; 2]> {
    let (r, cy) = (HANDLE_RADIUS * scale, (HANDLE_CENTER_BELOW - lift) * scale);
    let cx = width - HANDLE_CENTER_IN * scale;
    (0..=HANDLE_STEPS)
        .map(|i| {
            let a = (-90. + 90. * i as f32 / HANDLE_STEPS as f32).to_radians();
            [mirror(cx + r * a.cos(), width, edge), cy + r * a.sin()]
        })
        .collect()
}

/// The pointer's hit area of the handle in the strip's coordinates: the box
/// of the resting arc widened by half of `HANDLE_HIT` on every side, kept
/// inside the strip.
pub(crate) fn handle_hit_rect(width: f32, zone_h: f32, scale: f32, edge: Edge) -> Rect {
    let line = handle_polyline(width, scale, 0., edge);
    let fold =
        |k: usize, f: fn(f32, f32) -> f32, init: f32| line.iter().map(|p| p[k]).fold(init, f);
    let pad = HANDLE_HIT / 2. * scale;
    let x0 = (fold(0, f32::min, f32::MAX) - pad).max(0.);
    let x1 = (fold(0, f32::max, f32::MIN) + pad).min(width);
    let y0 = (fold(1, f32::min, f32::MAX) - pad).max(0.);
    let y1 = (fold(1, f32::max, f32::MIN) + pad).min(zone_h);
    Rect::new(x0, y0, (x1 - x0).max(0.), (y1 - y0).max(0.))
}

/// Whether `p` (strip coordinates, see `handle_polyline`) is within the
/// handle's hit band: `HANDLE_HIT / 2` px of the arc on each side.
pub(crate) fn handle_hit(width: f32, scale: f32, edge: Edge, p: [f32; 2]) -> bool {
    let line = handle_polyline(width, scale, 0., edge);
    let reach = HANDLE_HIT / 2. * scale;
    line.windows(2)
        .any(|seg| segment_distance(seg[0], seg[1], p) <= reach)
}

/// Distance from `p` to the segment `a`-`b`.
fn segment_distance(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= 0. {
        0.
    } else {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / len2).clamp(0., 1.)
    };
    let (cx, cy) = (a[0] + t * dx, a[1] + t * dy);
    ((p[0] - cx).powi(2) + (p[1] - cy).powi(2)).sqrt()
}

/// Whether `p` is inside the closed polygon `points` (even-odd rule).
pub(crate) fn in_polygon(points: &[[f32; 2]], p: [f32; 2]) -> bool {
    let mut inside = false;
    let mut j = points.len().saturating_sub(1);
    for i in 0..points.len() {
        let (a, b) = (points[i], points[j]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Whether a press at `p` (window coordinates) in a dock window `width` by
/// `height` px lands on the dock: on the drawn shape or on the handle's hit
/// band. The corners of the window the shape does not cover are click-through
/// for drags.
pub(crate) fn hits_dock(width: f32, height: f32, scale: f32, edge: Edge, p: [f32; 2]) -> bool {
    let shape = shape_rect(width, height, scale);
    let outline = shape_outline(shape.w, shape.h, SHAPE_RADIUS * scale, FLARE * scale, edge);
    let zone = handle_zone(width, height, scale);
    in_polygon(&outline, p) || handle_hit(width, scale, edge, [p[0], p[1] - zone.y])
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
    fn the_shape_is_the_window_above_the_bottom_handle_strip() {
        let h = 3. * PITCH + PADDING;
        let r = shape_rect(DOCK_W, h, 1.);
        assert_eq!((r.x, r.y, r.w), (0., 0., DOCK_W));
        assert_eq!(r.bottom(), h - (HANDLE_ZONE - FLARE));
        // Band plus a flare at each end.
        assert_eq!(r.h, 3. * PITCH + 10. + 2. * FLARE);
        let big = shape_rect(DOCK_W * 1.4, h * 1.4, 1.4);
        assert!((big.bottom() - (h - (HANDLE_ZONE - FLARE)) * 1.4).abs() < 1e-3);
        let zone = handle_zone(DOCK_W, h, 1.);
        assert_eq!((zone.y, zone.h), (h - HANDLE_ZONE, HANDLE_ZONE));
    }

    #[test]
    fn the_outline_has_a_convex_shoulder_then_a_concave_flare_into_the_right_edge() {
        let (w, h) = (DOCK_W, 3. * PITCH + 10. + 2. * FLARE);
        let points = shape_outline(w, h, SHAPE_RADIUS, FLARE, Edge::Right);
        let (lo, hi) = xs(&points);
        assert_eq!(hi, w, "touches the screen edge");
        assert!(lo.abs() < 1e-3, "reaches the inner side");
        assert!(points.iter().all(|p| p[1] >= -1e-3 && p[1] <= h + 1e-3));
        // It meets the screen edge exactly at the window's top and bottom, 24
        // beyond the band's ends, and nowhere above or below.
        let first = points.first().unwrap();
        let last = points.last().unwrap();
        assert!((first[0] - w).abs() < 1e-3 && first[1].abs() < 1e-3);
        assert!((last[0] - w).abs() < 1e-3 && (last[1] - h).abs() < 1e-3);
        // The band's end lines run at y = FLARE and y = h - FLARE; the inner
        // side is straight between the shoulders.
        let end_top = points
            .iter()
            .find(|p| (p[1] - FLARE).abs() < 1e-3 && p[0] < w - FLARE - 1.)
            .unwrap();
        assert!((end_top[0] - SHAPE_RADIUS).abs() < 1e-3, "shoulder r 20");
        assert!(points.contains(&[0., FLARE + SHAPE_RADIUS]));
        let near_bottom = points
            .iter()
            .find(|p| p[0].abs() < 1e-3 && p[1] > h / 2.)
            .unwrap();
        assert!((near_bottom[1] - (h - FLARE - SHAPE_RADIUS)).abs() < 1e-3);
        // The flare is a concave quarter circle of 24 centred on the screen
        // edge's side of the band end: every flare point is 24 from (w - 24, 0).
        for p in points.iter().take(ARC_STEPS + 1) {
            let d = ((p[0] - (w - FLARE)).powi(2) + p[1].powi(2)).sqrt();
            assert!(
                (d - FLARE).abs() < 1e-2,
                "{p:?} is {d} from the flare centre"
            );
        }
        // Concave: the empty side is a quarter disc, so the curve's midpoint
        // bows into the band, past the chord between its two ends.
        let mid = points[ARC_STEPS / 2];
        let chord_mid = [(w + w - FLARE) / 2., FLARE / 2.];
        assert!(
            mid[0] > chord_mid[0] && mid[1] > chord_mid[1],
            "{mid:?} bows into the band"
        );
    }

    #[test]
    fn the_outline_mirrors_for_the_left_edge() {
        let (w, h) = (DOCK_W, 200.);
        let left = shape_outline(w, h, SHAPE_RADIUS, FLARE, Edge::Left);
        let right = shape_outline(w, h, SHAPE_RADIUS, FLARE, Edge::Right);
        let (lo, hi) = xs(&left);
        assert_eq!(lo, 0., "touches the screen edge");
        assert!((hi - w).abs() < 1e-3);
        assert!(left.first().unwrap()[0].abs() < 1e-3);
        for (l, r) in left.iter().zip(&right) {
            assert_eq!(l[0], w - r[0]);
            assert_eq!(l[1], r[1]);
        }
    }

    #[test]
    fn both_flare_ends_lie_on_the_screen_edge_and_leave_it_tangentially_at_every_scale() {
        for edge in [Edge::Right, Edge::Left] {
            for scale in [0.7_f32, 1., 1.15, 1.4] {
                let w = (DOCK_W * scale).ceil();
                let h = (3. * PITCH + 10. + 2. * FLARE) * scale;
                let f = FLARE * scale;
                let points = shape_outline(w, h, SHAPE_RADIUS * scale, f, edge);
                let edge_x = match edge {
                    Edge::Right => w,
                    Edge::Left => 0.,
                };
                let inward = match edge {
                    Edge::Right => -1.,
                    Edge::Left => 1.,
                };
                let n = points.len();
                let (first, last) = (points[0], points[n - 1]);
                let ctx = format!("{edge:?} {scale}");
                assert_eq!((first[0], first[1]), (edge_x, 0.), "{ctx}: top end");
                assert_eq!((last[0], last[1]), (edge_x, h), "{ctx}: bottom end");
                // Tangent: the next point is on the inner side and the end
                // segment is near parallel to the edge (a 9 degree step).
                for (end, next, down) in [(first, points[1], 1.), (last, points[n - 2], -1.)] {
                    let (dx, dy) = ((next[0] - end[0]) * inward, (next[1] - end[1]) * down);
                    assert!(
                        dx > 0. && dy > 0.,
                        "{ctx}: leaves inward and along the edge"
                    );
                    assert!(dx < 0.1 * dy, "{ctx}: near parallel to the edge, {dx} {dy}");
                }
                // No point passes the edge.
                assert!(points.iter().all(|p| (p[0] - edge_x) * inward >= -1e-3));
            }
        }
    }

    #[test]
    fn a_tiny_shape_keeps_its_outline_inside_its_box() {
        let points = shape_outline(10., 12., SHAPE_RADIUS, FLARE, Edge::Right);
        assert!(
            points
                .iter()
                .all(|p| (-1e-3..=10. + 1e-3).contains(&p[0])
                    && (-1e-3..=12. + 1e-3).contains(&p[1]))
        );
    }

    #[test]
    fn the_fill_is_0d0d0d_dark_and_e8e8eb_light() {
        assert_eq!(fill_for(false), Hsla::from(rgb(0x0d0d0d)));
        assert_eq!(fill_for(true), Hsla::from(rgb(0xe8e8eb)));
        // No theme is loaded in a unit test, which is the dark case.
        assert_eq!(dock_fill(), fill_for(false));
    }

    #[test]
    fn a_press_on_the_transparent_corners_misses_the_dock() {
        let (w, h) = (DOCK_W, 3. * PITCH + PADDING);
        for edge in [Edge::Right, Edge::Left] {
            let at = |x: f32, y: f32| hits_dock(w, h, 1., edge, [mirror(x, w, edge), y]);
            // On the band and on the flare near the screen edge.
            assert!(at(32., h / 2.));
            assert!(at(w - 2., FLARE - 4.), "inside the top flare");
            assert!(at(w - 2., h - HANDLE_ZONE + 4.), "inside the bottom flare");
            // Above the shoulder, beside the flare: outside the drawn shape.
            assert!(!at(2., 2.), "top inner corner");
            assert!(!at(20., 10.), "above the shoulder");
            assert!(!at(2., FLARE + 2.), "outside the rounded shoulder");
            // Below the band, away from the flare and the handle.
            assert!(!at(2., h - 2.), "bottom inner corner");
            assert!(!at(5., h - HANDLE_ZONE + 20.));
            // The handle's arc takes presses.
            let line = handle_polyline(w, 1., 0., Edge::Right);
            let mid = line[line.len() / 2];
            assert!(at(mid[0], h - HANDLE_ZONE + mid[1]), "{edge:?} on the arc");
        }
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
    fn the_handle_is_a_quarter_arc_of_24_under_the_bottom_flare_and_mirrors() {
        let w = DOCK_W;
        let line = handle_polyline(w, 1., 0., Edge::Right);
        // From the circle's top (11 below the band end) to its screen-side
        // point (35 below), centre 34.5 in from the screen edge.
        let (cx, cy) = (w - 34.5, 35.);
        let (top, end) = (line[0], *line.last().unwrap());
        assert!((top[0] - cx).abs() < 1e-3 && (top[1] - (cy - 24.)).abs() < 1e-3);
        assert!((end[0] - (cx + 24.)).abs() < 1e-3 && (end[1] - cy).abs() < 1e-3);
        for p in &line {
            let d = ((p[0] - cx).powi(2) + (p[1] - cy).powi(2)).sqrt();
            assert!((d - HANDLE_RADIUS).abs() < 1e-3, "{p:?} is off the circle");
        }
        // Every stroke state keeps the arc and its round caps inside the strip.
        for state in [HandleState::Rest, HandleState::Hover, HandleState::Dragging] {
            let half = handle_stroke(state) / 2.;
            for p in handle_polyline(w, 1., handle_lift(state), Edge::Right) {
                assert!(p[1] - half >= 0., "{state:?} {p:?} leaves the top");
                assert!(
                    p[1] + half <= HANDLE_ZONE,
                    "{state:?} {p:?} leaves the strip"
                );
                assert!(p[0] - half >= 0. && p[0] + half <= w, "{state:?} {p:?}");
            }
        }
        // Hover and drag move it toward the rail: up by 2 and 3.
        let up = |state| handle_polyline(w, 1., handle_lift(state), Edge::Right)[0][1];
        assert_eq!(up(HandleState::Rest) - up(HandleState::Hover), 2.);
        assert_eq!(up(HandleState::Rest) - up(HandleState::Dragging), 3.);
        // Mirrored for the left edge, and scaled.
        let left = handle_polyline(w, 1., 0., Edge::Left);
        for (a, b) in line.iter().zip(&left) {
            assert_eq!(b[0], w - a[0]);
            assert_eq!(b[1], a[1]);
        }
        let big = handle_polyline(w * 1.4, 1.4, 0., Edge::Right);
        assert!((big[0][1] - (cy - 24.) * 1.4).abs() < 1e-3);
    }

    #[test]
    fn the_handle_hit_area_is_a_10_px_band_around_the_arc() {
        let w = DOCK_W;
        for edge in [Edge::Right, Edge::Left] {
            let line = handle_polyline(w, 1., 0., edge);
            // The arc itself and points 9 px off it (outward along the radius).
            let (cx, cy) = (mirror(w - HANDLE_CENTER_IN, w, edge), HANDLE_CENTER_BELOW);
            let out = |from: [f32; 2], d: f32| {
                let (dx, dy) = (from[0] - cx, from[1] - cy);
                let len = (dx * dx + dy * dy).sqrt();
                [from[0] + dx / len * d, from[1] + dy / len * d]
            };
            for p in &line[1..line.len() - 1] {
                assert!(handle_hit(w, 1., edge, *p), "{edge:?} {p:?} on the arc");
                assert!(handle_hit(w, 1., edge, out(*p, 9.)), "{edge:?} 9 out");
                assert!(handle_hit(w, 1., edge, out(*p, -9.)), "{edge:?} 9 in");
                assert!(!handle_hit(w, 1., edge, out(*p, 11.)), "{edge:?} 11 out");
                assert!(!handle_hit(w, 1., edge, out(*p, -11.)), "{edge:?} 11 in");
            }
            // The bounding box used to place the element holds the whole band
            // and is exactly the arc's box widened by 10 and kept in the strip.
            let hit = handle_hit_rect(w, HANDLE_ZONE, 1., edge);
            let (x0, x1) = xs(&line);
            let ys: Vec<f32> = line.iter().map(|p| p[1]).collect();
            let (y0, y1) = (
                ys.iter().cloned().fold(f32::MAX, f32::min),
                ys.iter().cloned().fold(f32::MIN, f32::max),
            );
            let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
            assert!(near(hit.x, (x0 - 10.).max(0.)), "{edge:?} {hit:?}");
            assert!(near(hit.right(), (x1 + 10.).min(w)), "{edge:?} {hit:?}");
            assert!(near(hit.y, (y0 - 10.).max(0.)), "{edge:?} {hit:?}");
            assert!(
                near(hit.bottom(), (y1 + 10.).min(HANDLE_ZONE)),
                "{edge:?} {hit:?}"
            );
        }
        // Scaled: the reach scales too.
        let w = DOCK_W * 1.4;
        let p = handle_polyline(w, 1.4, 0., Edge::Right)[8];
        assert!(handle_hit(w, 1.4, Edge::Right, p));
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

    #[test]
    fn a_marker_fits_in_the_gap_between_two_seats() {
        const { assert!(crate::agent_dock::placement::SEAT_GAP >= MARKER_RISE + 2.) };
    }
}
