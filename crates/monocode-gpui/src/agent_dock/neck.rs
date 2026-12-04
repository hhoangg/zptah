//! The neck (spec D7, phase 2): a smooth tapered bridge between a dock seat
//! and the panel (or the ghost frame while it moves). Pure geometry: the ghost
//! window paints what is computed here and nothing in this module reads the
//! clock, the OS or a window.
//!
//! `edge` is the dock's edge, as everywhere else in the dock: the panel sits on
//! the opposite side, towards the screen centre. The neck is anchored on the
//! dock shape's inner edge (the seat plus its side padding), not on the seat,
//! and its thickness there is capped so it stays on the straight part of that
//! edge: it never fills the shape's rounded inner corner, never reaches up into
//! the handle zone and never reaches the seat or its open-seat indicator. It
//! runs to just inside the seat-facing side of the target, so the dock and the
//! shape read as one piece with no seam.
//! It exists only while there is a gap to bridge, and its thickness grows with
//! that gap, so it is gone (`None`) when the ghost is the seat or overlaps it.
//! Under reduced motion there is no ghost frame and so no neck (spec 8.2, 9).
use super::look::SHAPE_RADIUS;
use super::placement::{Edge, MARGIN, Point, Rect, SHAPE_PAD, SLOT, side_pad};

/// The neck is not drawn while the gap to bridge is smaller than this, in px.
pub(crate) const MIN_GAP_PX: f32 = 0.5;
/// The gap at which the neck has its full thickness; below it the thickness
/// scales with the gap, so the neck grows out of nothing and never pops in.
pub(crate) const FULL_GAP_PX: f32 = MARGIN;
/// Thickness at the shape edge, as a fraction of the seat's height (before the
/// cap that keeps it off the rounded corner, see `edge_half_thickness`).
const SEAT_THICKNESS: f32 = 0.5;
/// How far the dock end reaches into the shape, in px, under the dock window.
pub(crate) const SHAPE_OVERLAP_PX: f32 = 2.;
/// Thickness at the target, as a fraction of its height, and its cap in px.
const TARGET_THICKNESS: f32 = 0.3;
const TARGET_THICKNESS_MAX: f32 = 96.;
/// The target is at least this much thicker than the seat end (the taper).
const MIN_TAPER: f32 = 1.5;
/// Keeps the target end off the rounded corners of the panel.
const CORNER_CLEARANCE: f32 = 12.;
/// How far the target end reaches into the target's body, in px, so the two
/// fills overlap and no hairline shows between them.
pub(crate) const BODY_OVERLAP_PX: f32 = 2.;
/// Extra room around the drawn shapes in the window, for antialiasing.
const WINDOW_MARGIN: f32 = 4.;

fn pt(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// The x of the dock shape's inner edge for `seat`: the seat plus its side
/// padding, on the side facing the screen centre.
pub(crate) fn shape_edge_x(seat: Rect, edge: Edge) -> f32 {
    match edge {
        Edge::Right => seat.x - side_pad(seat),
        Edge::Left => seat.right() + side_pad(seat),
    }
}

/// Half of the neck's full thickness at the shape edge, kept on the straight
/// part of the edge. With the shape's vertical extent `span` known, the neck
/// stays `SHAPE_RADIUS` clear of both ends around the seat's centre, which
/// holds for a seat the column scrolled out and clamped to an end. Without it
/// the seat is taken to be the first one, `SHAPE_PAD` below the shape's top.
fn edge_half_thickness(seat: Rect, span: Option<(f32, f32)>) -> f32 {
    let scale = seat.w / SLOT;
    let full = seat.h * SEAT_THICKNESS / 2.;
    let clear = match span {
        Some((top, bottom)) => {
            let r = SHAPE_RADIUS * scale;
            (seat.center().y - (top + r)).min(bottom - r - seat.center().y)
        }
        None => seat.h / 2. + (SHAPE_PAD - SHAPE_RADIUS) * scale,
    };
    full.min(clear).max(0.)
}

/// The neck's outline. The top and bottom edges are cubic beziers from the seat
/// to the target; both end on the seat and target edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Neck {
    pub seat_top: Point,
    pub seat_bottom: Point,
    pub target_top: Point,
    pub target_bottom: Point,
    /// The x of both control points of both curves, half way along.
    pub mid_x: f32,
}

impl Neck {
    /// The top curve as `[start, control, control, end]`, seat to target.
    pub(crate) fn top_curve(&self) -> [Point; 4] {
        [
            self.seat_top,
            pt(self.mid_x, self.seat_top.y),
            pt(self.mid_x, self.target_top.y),
            self.target_top,
        ]
    }

    /// The bottom curve as `[start, control, control, end]`, seat to target.
    pub(crate) fn bottom_curve(&self) -> [Point; 4] {
        [
            self.seat_bottom,
            pt(self.mid_x, self.seat_bottom.y),
            pt(self.mid_x, self.target_bottom.y),
            self.target_bottom,
        ]
    }

    /// The thickness at the seat and at the target.
    pub(crate) fn thickness(&self) -> (f32, f32) {
        (
            self.seat_bottom.y - self.seat_top.y,
            self.target_bottom.y - self.target_top.y,
        )
    }

    /// A rect that contains the whole path (a bezier stays inside the hull of
    /// its control points).
    pub(crate) fn bounds(&self) -> Rect {
        let points = self
            .top_curve()
            .into_iter()
            .chain(self.bottom_curve())
            .collect::<Vec<_>>();
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in points {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

/// The neck between `seat` and `target` (the ghost frame while it moves, the
/// panel's rect once it rests), at spring progress `progress`. `None` when
/// there is nothing to draw: the panel is closed (`progress <= 0`), motion is
/// reduced, or the target still overlaps the seat so there is no gap.
pub(crate) fn neck(
    seat: Rect,
    target: Rect,
    edge: Edge,
    progress: f32,
    reduce_motion: bool,
    shape_span: Option<(f32, f32)>,
) -> Option<Neck> {
    if reduce_motion || progress <= 0. {
        return None;
    }
    // The gap is the visible distance between the shape's inner edge and the
    // target; the ends sit just inside the shape and inside the target.
    let shape_x = shape_edge_x(seat, edge);
    let (seat_x, target_x, gap) = match edge {
        Edge::Right => (
            shape_x + SHAPE_OVERLAP_PX,
            target.right() - BODY_OVERLAP_PX,
            shape_x - target.right(),
        ),
        Edge::Left => (
            shape_x - SHAPE_OVERLAP_PX,
            target.x + BODY_OVERLAP_PX,
            target.x - shape_x,
        ),
    };
    if gap < MIN_GAP_PX {
        return None;
    }
    let grow = (gap / FULL_GAP_PX).min(1.);
    let seat_half = edge_half_thickness(seat, shape_span) * grow;
    let full_target = (target.h * TARGET_THICKNESS)
        .min(TARGET_THICKNESS_MAX)
        .min(target.h - 2. * CORNER_CLEARANCE)
        .max(seat.h * SEAT_THICKNESS * MIN_TAPER);
    let target_half = full_target / 2. * grow;
    let seat_y = seat.center().y;
    // Aim at the seat's height, kept clear of the target's corners.
    let reach = target_half + CORNER_CLEARANCE;
    let (lo, hi) = (target.y + reach, target.bottom() - reach);
    let target_y = if lo <= hi {
        seat_y.clamp(lo, hi)
    } else {
        target.center().y
    };
    Some(Neck {
        seat_top: pt(seat_x, seat_y - seat_half),
        seat_bottom: pt(seat_x, seat_y + seat_half),
        target_top: pt(target_x, target_y - target_half),
        target_bottom: pt(target_x, target_y + target_half),
        mid_x: (seat_x + target_x) / 2.,
    })
}

/// What the ghost window shows at one moment, in display coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scene {
    /// The window's frame: the bounding box of the body, the neck and the
    /// seat, plus a small margin. Never the whole screen.
    pub window: Rect,
    /// The ghost's rounded rectangle; `None` once the real panel is there.
    pub body: Option<Rect>,
    pub neck: Option<Neck>,
}

/// Builds the scene, or `None` when the window has nothing to show (the neck
/// is absent and so is the body).
pub(crate) fn scene(seat: Rect, target: Rect, body: bool, neck: Option<Neck>) -> Option<Scene> {
    if !body && neck.is_none() {
        return None;
    }
    let mut window = seat;
    if body {
        window = union(window, target);
    }
    if let Some(neck) = &neck {
        window = union(window, neck.bounds());
    }
    Some(Scene {
        window: inflate(window, WINDOW_MARGIN),
        body: body.then_some(target),
        neck,
    })
}

fn union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect::new(
        x,
        y,
        a.right().max(b.right()) - x,
        a.bottom().max(b.bottom()) - y,
    )
}

fn inflate(r: Rect, by: f32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2. * by, r.h + 2. * by)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seat_right() -> Rect {
        Rect::new(956., 300., 44., 44.)
    }

    fn panel_for(seat: Rect, edge: Edge) -> Rect {
        let y = seat.center().y - 280.;
        match edge {
            Edge::Right => Rect::new(seat.x - side_pad(seat) - MARGIN - 440., y, 440., 560.),
            Edge::Left => Rect::new(seat.right() + side_pad(seat) + MARGIN, y, 440., 560.),
        }
    }

    fn seat_for(edge: Edge) -> Rect {
        match edge {
            Edge::Right => seat_right(),
            Edge::Left => Rect::new(0., 300., 44., 44.),
        }
    }

    fn rest(edge: Edge) -> (Rect, Rect, Neck) {
        let seat = seat_for(edge);
        let panel = panel_for(seat, edge);
        let n = neck(seat, panel, edge, 1., false, None).expect("a resting panel has a neck");
        (seat, panel, n)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn the_neck_starts_at_the_shape_edge_and_ends_just_inside_the_body_for_each_edge() {
        // The seat is 44 px wide with 10 px of shape padding at 100 percent, so
        // the shape's inner edge is 10 px from the seat, not at the seat.
        let (seat, panel, n) = rest(Edge::Right);
        let edge_x = seat.x - 10.;
        assert!(near(shape_edge_x(seat, Edge::Right), edge_x));
        let start = edge_x + SHAPE_OVERLAP_PX;
        assert!(near(n.seat_top.x, start) && near(n.seat_bottom.x, start));
        assert!(n.seat_top.x < seat.x, "the neck must not reach the seat");
        let inside = panel.right() - BODY_OVERLAP_PX;
        assert!(near(n.target_top.x, inside) && near(n.target_bottom.x, inside));
        let (seat, panel, n) = rest(Edge::Left);
        let edge_x = seat.right() + 10.;
        assert!(near(shape_edge_x(seat, Edge::Left), edge_x));
        let start = edge_x - SHAPE_OVERLAP_PX;
        assert!(near(n.seat_top.x, start) && near(n.seat_bottom.x, start));
        assert!(
            n.seat_top.x > seat.right(),
            "the neck must not reach the seat"
        );
        let inside = panel.x + BODY_OVERLAP_PX;
        assert!(near(n.target_top.x, inside) && near(n.target_bottom.x, inside));
    }

    #[test]
    fn the_neck_never_covers_the_seat_or_the_rounded_corner_of_the_shape() {
        // First seat of a dock whose shape top is SHAPE_PAD above the seat.
        for edge in [Edge::Left, Edge::Right] {
            for scale in [0.7_f32, 1., 1.4] {
                let seat0 = seat_for(edge);
                let seat = Rect::new(seat0.x, seat0.y, 44. * scale, 44. * scale);
                let seat = match edge {
                    Edge::Right => Rect::new(1000. - 10. * scale - seat.w, seat.y, seat.w, seat.h),
                    Edge::Left => Rect::new(10. * scale, seat.y, seat.w, seat.h),
                };
                let panel = panel_for(seat, edge);
                let n = neck(seat, panel, edge, 1., false, None).unwrap();
                let shape_top = seat.y - SHAPE_PAD * scale;
                // The neck's dock end stays on the straight part of the edge.
                assert!(
                    n.seat_top.y >= shape_top + SHAPE_RADIUS * scale - 1e-3,
                    "{edge:?} {scale}: neck top {} reaches the corner (shape top {shape_top})",
                    n.seat_top.y
                );
                assert!(n.seat_bottom.y <= seat.bottom() + 1e-3);
                // And it never reaches the seat's own x range.
                let b = n.bounds();
                match edge {
                    Edge::Right => assert!(b.right() < seat.x),
                    Edge::Left => assert!(b.x > seat.right()),
                }
            }
        }
    }

    #[test]
    fn a_seat_clamped_to_either_end_of_the_shape_keeps_the_neck_off_the_corners() {
        // The column scrolled a seat out: it sits at the shape's top (just
        // below the handle zone) or flush with its bottom, with no `SHAPE_PAD`.
        let (shape_top, shape_bottom) = (316., 916.);
        let r = SHAPE_RADIUS;
        for edge in [Edge::Left, Edge::Right] {
            for seat_y in [shape_top, shape_bottom - 44.] {
                let base = seat_for(edge);
                let seat = Rect::new(base.x, seat_y, 44., 44.);
                let panel = panel_for(seat, edge);
                let n = neck(
                    seat,
                    panel,
                    edge,
                    1.,
                    false,
                    Some((shape_top, shape_bottom)),
                )
                .expect("a resting panel has a neck");
                assert!(
                    n.seat_top.y >= shape_top + r - 1e-3,
                    "{edge:?} {seat_y}: top {} in the top corner",
                    n.seat_top.y
                );
                assert!(
                    n.seat_bottom.y <= shape_bottom - r + 1e-3,
                    "{edge:?} {seat_y}: bottom {} in the bottom corner",
                    n.seat_bottom.y
                );
            }
        }
    }

    #[test]
    fn the_neck_crosses_the_whole_gap_between_the_shape_edge_and_the_body_edge() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel, n) = rest(edge);
            let b = n.bounds();
            match edge {
                Edge::Right => {
                    assert!(b.x <= panel.right() && b.right() >= shape_edge_x(seat, edge))
                }
                Edge::Left => assert!(b.x <= shape_edge_x(seat, edge) && b.right() >= panel.x),
            }
        }
    }

    #[test]
    fn the_ends_stay_inside_the_seat_and_panel_edges() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel, n) = rest(edge);
            assert!(n.seat_top.y >= seat.y && n.seat_bottom.y <= seat.bottom());
            assert!(n.target_top.y >= panel.y && n.target_bottom.y <= panel.bottom());
        }
    }

    #[test]
    fn the_path_stays_within_its_bounds_and_the_bounds_within_the_window() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel, n) = rest(edge);
            let b = n.bounds();
            // Sample both curves.
            for curve in [n.top_curve(), n.bottom_curve()] {
                for i in 0..=50 {
                    let t = i as f32 / 50.;
                    let u = 1. - t;
                    let x = u * u * u * curve[0].x
                        + 3. * u * u * t * curve[1].x
                        + 3. * u * t * t * curve[2].x
                        + t * t * t * curve[3].x;
                    let y = u * u * u * curve[0].y
                        + 3. * u * u * t * curve[1].y
                        + 3. * u * t * t * curve[2].y
                        + t * t * t * curve[3].y;
                    assert!(x >= b.x - 1e-3 && x <= b.right() + 1e-3, "{edge:?} x {x}");
                    assert!(y >= b.y - 1e-3 && y <= b.bottom() + 1e-3, "{edge:?} y {y}");
                }
            }
            let s = scene(seat, panel, true, Some(n)).unwrap();
            assert!(s.window.contains_rect(&b));
        }
    }

    #[test]
    fn the_neck_is_thicker_at_the_panel_than_at_the_seat() {
        for edge in [Edge::Left, Edge::Right] {
            let (_, _, n) = rest(edge);
            let (at_seat, at_panel) = n.thickness();
            assert!(at_seat > 0., "{at_seat}");
            assert!(at_panel > at_seat, "{at_seat} vs {at_panel}");
        }
    }

    #[test]
    fn the_neck_is_gone_at_progress_zero_and_while_the_ghost_overlaps_the_seat() {
        let seat = seat_right();
        let panel = panel_for(seat, Edge::Right);
        assert!(neck(seat, seat, Edge::Right, 0., false, None).is_none());
        // Even with a target past the seat, progress 0 means closed.
        assert!(neck(seat, panel, Edge::Right, 0., false, None).is_none());
        for step in 0..=20 {
            let p = step as f32 / 20. * 0.7;
            let ghost = super::super::placement::ghost_rect(seat, panel, p);
            assert!(
                neck(seat, ghost, Edge::Right, p, false, None).is_none(),
                "p {p} ghost {ghost:?} still overlaps the seat"
            );
        }
    }

    #[test]
    fn the_neck_grows_from_nothing_with_the_gap() {
        let seat = seat_right();
        let mut last = 0.;
        for tenth in 1..=30 {
            let gap = tenth as f32 / 2.;
            let target = Rect::new(
                shape_edge_x(seat, Edge::Right) - gap - 440.,
                20.,
                440.,
                560.,
            );
            let Some(n) = neck(seat, target, Edge::Right, 1., false, None) else {
                assert!(gap < MIN_GAP_PX + 0.5, "no neck at a gap of {gap}");
                continue;
            };
            let (_, at_panel) = n.thickness();
            assert!(at_panel >= last - 1e-4, "thickness shrank at gap {gap}");
            last = at_panel;
        }
        assert!(last > 0.);
    }

    #[test]
    fn nothing_is_drawn_under_reduced_motion() {
        let seat = seat_right();
        let panel = panel_for(seat, Edge::Right);
        assert!(neck(seat, panel, Edge::Right, 1., true, None).is_none());
        assert!(neck(seat, panel, Edge::Left, 0.5, true, None).is_none());
    }

    #[test]
    fn the_window_contains_the_seat_the_target_and_the_neck_and_is_not_huge() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel, n) = rest(edge);
            let s = scene(seat, panel, true, Some(n)).unwrap();
            assert!(s.window.contains_rect(&seat));
            assert!(s.window.contains_rect(&panel));
            assert!(s.window.contains_rect(&n.bounds()));
            // The seat, its padding, the panel and the gap, plus the margin: no more.
            assert!(s.window.w <= 440. + 12. + 10. + 44. + 2. * WINDOW_MARGIN + 1e-3);
            assert!(s.window.h <= 560. + 2. * WINDOW_MARGIN + 1e-3);
        }
    }

    #[test]
    fn a_resting_scene_has_the_neck_and_no_body_and_a_closed_one_has_nothing() {
        let (seat, panel, n) = rest(Edge::Right);
        let s = scene(seat, panel, false, Some(n)).unwrap();
        assert!(s.body.is_none() && s.neck.is_some());
        assert!(s.window.contains_rect(&seat) && s.window.contains_rect(&n.bounds()));
        assert!(scene(seat, panel, false, None).is_none());
    }

    #[test]
    fn the_neck_is_continuous_in_progress() {
        for edge in [Edge::Left, Edge::Right] {
            let seat = seat_for(edge);
            let panel = panel_for(seat, edge);
            let mut prev: Option<Neck> = None;
            for step in 0..=1000 {
                let p = step as f32 / 1000. * 1.05;
                let ghost = super::super::placement::ghost_rect(seat, panel, p);
                let now = neck(seat, ghost, edge, p, false, None);
                if let (Some(a), Some(b)) = (prev, now) {
                    // 0.1 percent of progress moves a point a few px at most.
                    for (p, q) in [
                        (a.seat_top, b.seat_top),
                        (a.seat_bottom, b.seat_bottom),
                        (a.target_top, b.target_top),
                        (a.target_bottom, b.target_bottom),
                    ] {
                        assert!(
                            (p.x - q.x).abs() < 3. && (p.y - q.y).abs() < 3.,
                            "{edge:?} jump at p {p:?} -> {q:?}"
                        );
                    }
                }
                prev = now;
            }
        }
    }

    #[test]
    fn a_seat_switch_keeps_the_neck_anchored_to_the_current_seat() {
        let seat_a = seat_right();
        let seat_b = Rect::new(956., 500., 44., 44.);
        let panel_a = panel_for(seat_a, Edge::Right);
        let panel_b = panel_for(seat_b, Edge::Right);
        // Shrinking into A, then growing from B at the same progress: each end
        // sits on its own seat's centre height and shape edge, and the
        // thickness at that progress is the same for both.
        let p = 0.9;
        let a = neck(
            seat_a,
            super::super::placement::ghost_rect(seat_a, panel_a, p),
            Edge::Right,
            p,
            false,
            None,
        )
        .unwrap();
        let b = neck(
            seat_b,
            super::super::placement::ghost_rect(seat_b, panel_b, p),
            Edge::Right,
            p,
            false,
            None,
        )
        .unwrap();
        assert!(near(
            a.seat_top.x,
            shape_edge_x(seat_a, Edge::Right) + SHAPE_OVERLAP_PX
        ));
        assert!(near(
            b.seat_top.x,
            shape_edge_x(seat_b, Edge::Right) + SHAPE_OVERLAP_PX
        ));
        assert!(near(
            (a.seat_top.y + a.seat_bottom.y) / 2.,
            seat_a.center().y
        ));
        assert!(near(
            (b.seat_top.y + b.seat_bottom.y) / 2.,
            seat_b.center().y
        ));
        assert!(near(a.thickness().0, b.thickness().0));
        assert!(near(a.thickness().1, b.thickness().1));
    }
}
