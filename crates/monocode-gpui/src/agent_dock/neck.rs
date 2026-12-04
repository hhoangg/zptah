//! The neck (spec D7, phase 2): an hourglass bridge across the gap between the
//! dock shape and the panel, at the open seat's height. Pure geometry: the
//! ghost window paints what is computed here and nothing in this module reads
//! the clock, the OS or a window.
//!
//! `edge` is the dock's edge, as everywhere else in the dock: the panel sits on
//! the opposite side, towards the screen centre. The neck is 60 pt tall where it
//! meets the rail and the panel and 20 pt at the waist, in the shape's own
//! fill, and runs 12 pt into both so the three read as one shape (the numbers
//! follow openbot's agent dock, which the owner asked for on 2026-12-05). Its
//! centre is kept on the straight part of the rail and of the panel's edge, off
//! the rounded corners. `size` (0 to 1) scales the whole neck, so it grows out
//! of nothing and shrinks back. Under reduced motion there is no shape and no
//! neck (spec 8.2, 9).
use super::look::SHAPE_RADIUS;
use super::placement::{Edge, PANEL_RADIUS, Point, Rect, SLOT, side_pad};

/// The neck is not drawn while the gap to bridge is smaller than this, in px.
pub(crate) const MIN_GAP_PX: f32 = 0.5;
/// Half the neck's height where it meets the rail and the panel, at size 1.
pub(crate) const NECK_REACH: f32 = 30.;
/// Half the neck's height at the waist, at size 1.
pub(crate) const NECK_WAIST: f32 = 10.;
/// How far the neck runs into the rail and into the panel, in px.
pub(crate) const NECK_INSET: f32 = 12.;
/// How far a curve's handle sits from the waist's centre, as a fraction of the
/// gap, and how far along the way from the waist to the end its other handle is.
const BEND_OF_GAP: f32 = 0.3;
const PULL: f32 = 0.35;
/// The neck's size while the panel opens: it is hidden until this much
/// progress, then grows over `OPEN_FREE_SPAN`; on close it stays up while the
/// progress is over `CLOSE_FREE_START`, shrinking over `CLOSE_FREE_SPAN`.
const OPEN_FREE_START: f32 = 0.336;
const OPEN_FREE_SPAN: f32 = 0.3;
const CLOSE_FREE_START: f32 = 0.16;
const CLOSE_FREE_SPAN: f32 = 0.2;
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

/// The neck's size from the open progress `p`, blended by `mode` (0 opening,
/// 1 closing) between the open and the close gate.
pub(crate) fn free(p: f32, mode: f32) -> f32 {
    let open = ((p - OPEN_FREE_START) / OPEN_FREE_SPAN).clamp(0., 1.);
    let close = ((p - CLOSE_FREE_START) / CLOSE_FREE_SPAN).clamp(0., 1.);
    let mode = mode.clamp(0., 1.);
    (open + (close - open) * mode).clamp(0., 1.)
}

/// The hourglass: its two ends sit on the panel's and the rail's inner edges,
/// `reach` either side of `y`, and it narrows to `waist` half way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Neck {
    /// The x of the panel's inner edge and of the rail's.
    pub panel_x: f32,
    pub rail_x: f32,
    /// The centre line.
    pub y: f32,
    pub reach: f32,
    pub waist: f32,
}

impl Neck {
    /// The sign of the way from the panel to the rail along x.
    fn dir(&self) -> f32 {
        if self.rail_x >= self.panel_x { 1. } else { -1. }
    }

    fn middle(&self) -> f32 {
        (self.panel_x + self.rail_x) / 2.
    }

    /// Where the neck ends inside the panel and inside the rail.
    pub(crate) fn panel_inner_x(&self) -> f32 {
        self.panel_x - self.dir() * NECK_INSET
    }

    pub(crate) fn rail_inner_x(&self) -> f32 {
        self.rail_x + self.dir() * NECK_INSET
    }

    /// One side as two cubics `[start, control, control, end]` from the panel's
    /// edge to the waist and on to the rail's edge; `sign` is -1 for the top
    /// side and 1 for the bottom one.
    fn side(&self, sign: f32) -> [[Point; 4]; 2] {
        let dir = self.dir();
        let bend = (self.rail_x - self.panel_x).abs() * BEND_OF_GAP;
        let edge = self.y + sign * self.reach;
        let narrow = self.y + sign * self.waist;
        let pull = self.y + sign * (self.waist + (self.reach - self.waist) * PULL);
        let mid = self.middle();
        [
            [
                pt(self.panel_x, edge),
                pt(self.panel_x, pull),
                pt(mid - dir * bend, narrow),
                pt(mid, narrow),
            ],
            [
                pt(mid, narrow),
                pt(mid + dir * bend, narrow),
                pt(self.rail_x, pull),
                pt(self.rail_x, edge),
            ],
        ]
    }

    /// The top side, panel to rail.
    pub(crate) fn top_curves(&self) -> [[Point; 4]; 2] {
        self.side(-1.)
    }

    /// The bottom side, panel to rail.
    pub(crate) fn bottom_curves(&self) -> [[Point; 4]; 2] {
        self.side(1.)
    }

    /// The thickness at the ends and at the waist.
    pub(crate) fn thickness(&self) -> (f32, f32) {
        (2. * self.reach, 2. * self.waist)
    }

    /// A rect that contains the whole path (a bezier stays inside the hull of
    /// its control points, and the ends run `NECK_INSET` into the shapes).
    pub(crate) fn bounds(&self) -> Rect {
        let (a, b) = (self.panel_inner_x(), self.rail_inner_x());
        let x = a.min(b);
        Rect::new(x, self.y - self.reach, (a - b).abs(), 2. * self.reach)
    }
}

/// The neck between the rail of `seat` and `panel` (its resting rect), centred
/// on `center_y` and scaled by `size`. `None` when there is nothing to draw:
/// `size` is 0, or the panel touches the rail so there is no gap. `shape_span`
/// is the rail's `(top, bottom)` when known: the centre then stays
/// `SHAPE_RADIUS` plus the neck's reach inside it, off the rounded corners,
/// and inside the panel's straight edge too.
pub(crate) fn neck(
    seat: Rect,
    panel: Rect,
    edge: Edge,
    center_y: f32,
    size: f32,
    shape_span: Option<(f32, f32)>,
) -> Option<Neck> {
    if size <= 0.001 {
        return None;
    }
    let rail_x = shape_edge_x(seat, edge);
    let panel_x = match edge {
        Edge::Right => panel.right(),
        Edge::Left => panel.x,
    };
    if (rail_x - panel_x).abs() < MIN_GAP_PX {
        return None;
    }
    // The neck scales with the dock's size setting, like the seats.
    let scale = seat.w / SLOT;
    let reach = NECK_REACH * size * scale;
    let panel_range = (
        panel.y + PANEL_RADIUS + reach,
        panel.bottom() - PANEL_RADIUS - reach,
    );
    let rail_range = shape_span.map(|(top, bottom)| {
        let r = SHAPE_RADIUS * scale;
        (top + r + reach, bottom - r - reach)
    });
    let (lo, hi) = rail_range.map_or(panel_range, |rail| {
        (panel_range.0.max(rail.0), panel_range.1.min(rail.1))
    });
    let y = if lo <= hi {
        center_y.clamp(lo, hi)
    } else if panel_range.0 <= panel_range.1 {
        // The two straight edges do not overlap (a short rail, a tall panel):
        // the panel side stays on its straight edge and the rail side may sit
        // on its shoulder, so the neck never cuts into the panel's corner.
        let rail_y = match rail_range {
            Some((a, b)) if a <= b => center_y.clamp(a, b),
            Some((a, b)) => (a + b) / 2.,
            None => center_y,
        };
        rail_y.clamp(panel_range.0, panel_range.1)
    } else {
        (lo + hi) / 2.
    };
    Some(Neck {
        panel_x,
        rail_x,
        y,
        reach,
        waist: NECK_WAIST * size * scale,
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
    /// The body's corner radius.
    pub radius: f32,
    pub neck: Option<Neck>,
}

/// Builds the scene, or `None` when the window has nothing to show (the neck
/// is absent and so is the body). `body` is the rect and its radius.
pub(crate) fn scene(seat: Rect, body: Option<(Rect, f32)>, neck: Option<Neck>) -> Option<Scene> {
    if body.is_none() && neck.is_none() {
        return None;
    }
    let mut window = seat;
    if let Some((rect, _)) = body {
        window = union(window, rect);
    }
    if let Some(neck) = &neck {
        window = union(window, neck.bounds());
    }
    Some(Scene {
        window: inflate(window, WINDOW_MARGIN),
        body: body.map(|(rect, _)| rect),
        radius: body.map_or(PANEL_RADIUS, |(_, radius)| radius),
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
    use crate::agent_dock::placement::PANEL_GAP;

    fn seat_for(edge: Edge) -> Rect {
        match edge {
            Edge::Right => Rect::new(956., 300., 44., 44.),
            Edge::Left => Rect::new(10., 300., 44., 44.),
        }
    }

    fn panel_for(seat: Rect, edge: Edge) -> Rect {
        let y = seat.center().y - 280.;
        match edge {
            Edge::Right => Rect::new(seat.x - side_pad(seat) - PANEL_GAP - 380., y, 380., 560.),
            Edge::Left => Rect::new(seat.right() + side_pad(seat) + PANEL_GAP, y, 380., 560.),
        }
    }

    fn rest(edge: Edge) -> (Rect, Rect, Neck) {
        let seat = seat_for(edge);
        let panel = panel_for(seat, edge);
        let n = neck(seat, panel, edge, seat.center().y, 1., None).expect("a neck");
        (seat, panel, n)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    #[test]
    fn the_neck_spans_the_18_pt_gap_and_runs_12_pt_into_both_shapes() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel, n) = rest(edge);
            assert!(near((n.rail_x - n.panel_x).abs(), PANEL_GAP), "{edge:?}");
            assert!(near(n.rail_x, shape_edge_x(seat, edge)));
            let into_panel = (n.panel_inner_x() - n.panel_x).abs();
            let into_rail = (n.rail_inner_x() - n.rail_x).abs();
            assert!(near(into_panel, 12.) && near(into_rail, 12.), "{edge:?}");
            // The inner ends lie inside the panel and inside the rail.
            match edge {
                Edge::Right => {
                    assert!(n.panel_inner_x() < panel.right());
                    assert!(n.rail_inner_x() > shape_edge_x(seat, edge));
                }
                Edge::Left => {
                    assert!(n.panel_inner_x() > panel.x);
                    assert!(n.rail_inner_x() < shape_edge_x(seat, edge));
                }
            }
        }
    }

    #[test]
    fn the_neck_is_an_hourglass_60_pt_at_the_ends_and_20_pt_at_the_waist() {
        for edge in [Edge::Left, Edge::Right] {
            let (_, _, n) = rest(edge);
            assert_eq!(n.thickness(), (60., 20.));
            let top = n.top_curves();
            let bottom = n.bottom_curves();
            // The ends: 60 tall on both the panel's and the rail's edge.
            assert!(near(top[0][0].y, n.y - 30.) && near(bottom[0][0].y, n.y + 30.));
            assert!(near(top[1][3].y, n.y - 30.) && near(bottom[1][3].y, n.y + 30.));
            assert!(near(top[0][0].x, n.panel_x) && near(top[1][3].x, n.rail_x));
            // The waist: 20 tall half way across, where the two cubics meet.
            assert!(near(top[0][3].y, n.y - 10.) && near(bottom[0][3].y, n.y + 10.));
            assert!(near(top[0][3].x, (n.panel_x + n.rail_x) / 2.));
            assert_eq!(top[0][3], top[1][0]);
            // It is the narrowest at the waist: sample both sides.
            for curve in top.iter().chain(bottom.iter()) {
                for i in 0..=20 {
                    let t = i as f32 / 20.;
                    let u = 1. - t;
                    let y = u * u * u * curve[0].y
                        + 3. * u * u * t * curve[1].y
                        + 3. * u * t * t * curve[2].y
                        + t * t * t * curve[3].y;
                    assert!((y - n.y).abs() >= 10. - 1e-3, "{edge:?} y {y}");
                }
            }
        }
    }

    /// The neck's outline as a polygon, in the order the ghost window paints it.
    fn flatten(n: &Neck) -> Vec<Point> {
        let cubic = |c: [Point; 4]| {
            (1..=24).map(move |i| {
                let t = i as f32 / 24.;
                let u = 1. - t;
                let f = |a: f32, b: f32, c2: f32, d: f32| {
                    u * u * u * a + 3. * u * u * t * b + 3. * u * t * t * c2 + t * t * t * d
                };
                pt(
                    f(c[0].x, c[1].x, c[2].x, c[3].x),
                    f(c[0].y, c[1].y, c[2].y, c[3].y),
                )
            })
        };
        let [top_a, top_b] = n.top_curves();
        let [bottom_a, bottom_b] = n.bottom_curves();
        let rev = |c: [Point; 4]| [c[3], c[2], c[1], c[0]];
        let mut pts = vec![pt(n.panel_inner_x(), top_a[0].y), top_a[0]];
        pts.extend(cubic(top_a));
        pts.extend(cubic(top_b));
        pts.push(pt(n.rail_inner_x(), top_b[3].y));
        pts.push(pt(n.rail_inner_x(), bottom_b[3].y));
        pts.push(bottom_b[3]);
        pts.extend(cubic(rev(bottom_b)));
        pts.extend(cubic(rev(bottom_a)));
        pts.push(pt(n.panel_inner_x(), bottom_a[0].y));
        pts
    }

    /// Even-odd point in polygon.
    fn inside(poly: &[Point], x: f32, y: f32) -> bool {
        let mut inside = false;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            if (a.y > y) != (b.y > y) && x < a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x) {
                inside = !inside;
            }
        }
        inside
    }

    #[test]
    fn the_waist_is_filled_and_the_neck_is_one_piece_across_the_gap() {
        for edge in [Edge::Left, Edge::Right] {
            for scale in [1_f32, 1.19, 1.4] {
                let seat0 = seat_for(edge);
                let seat = Rect::new(seat0.x, seat0.y, 44. * scale, 44. * scale);
                let seat = match edge {
                    Edge::Right => Rect::new(1000. - 10. * scale - seat.w, seat.y, seat.w, seat.h),
                    Edge::Left => Rect::new(10. * scale, seat.y, seat.w, seat.h),
                };
                let panel = panel_for(seat, edge);
                let n = neck(seat, panel, edge, seat.center().y, 1., None).unwrap();
                assert!(near(n.reach, 30. * scale) && near(n.waist, 10. * scale));
                let poly = flatten(&n);
                let (a, b) = (n.panel_x.min(n.rail_x), n.panel_x.max(n.rail_x));
                for i in 0..=40 {
                    let x = a + (b - a) * i as f32 / 40.;
                    // The whole centre line across the gap, and just inside the
                    // waist's width, is filled.
                    for dy in [0., 0.9 * n.waist, -0.9 * n.waist] {
                        assert!(
                            inside(&poly, x, n.y + dy),
                            "{edge:?} {scale} hole at {x} {dy}"
                        );
                    }
                    // Past the reach it is empty.
                    assert!(!inside(&poly, x, n.y + n.reach + 1.));
                    assert!(!inside(&poly, x, n.y - n.reach - 1.));
                }
                // The gap is empty right above and below the waist at mid-gap.
                let mid = (a + b) / 2.;
                assert!(!inside(&poly, mid, n.y + n.waist * 1.3));
                assert!(!inside(&poly, mid, n.y - n.waist * 1.3));
                // And it is filled out to the reach where it runs into the
                // panel and into the rail.
                let into_panel = (n.panel_x + n.panel_inner_x()) / 2.;
                let into_rail = (n.rail_x + n.rail_inner_x()) / 2.;
                for x in [into_panel, into_rail] {
                    assert!(inside(&poly, x, n.y + 0.95 * n.reach));
                    assert!(inside(&poly, x, n.y - 0.95 * n.reach));
                }
            }
        }
    }

    #[test]
    fn the_size_scales_the_whole_neck_and_zero_is_no_neck() {
        let seat = seat_for(Edge::Right);
        let panel = panel_for(seat, Edge::Right);
        let half = neck(seat, panel, Edge::Right, seat.center().y, 0.5, None).unwrap();
        assert_eq!(half.thickness(), (30., 10.));
        assert!(neck(seat, panel, Edge::Right, seat.center().y, 0., None).is_none());
        assert!(neck(seat, panel, Edge::Right, seat.center().y, -1., None).is_none());
    }

    #[test]
    fn there_is_no_neck_when_the_panel_touches_the_rail() {
        let seat = seat_for(Edge::Right);
        let mut panel = panel_for(seat, Edge::Right);
        panel.x += PANEL_GAP;
        assert!(neck(seat, panel, Edge::Right, seat.center().y, 1., None).is_none());
    }

    #[test]
    fn the_centre_follows_the_height_it_is_given_and_stays_inside_the_rail_band() {
        let (top, bottom) = (316., 916.);
        for edge in [Edge::Left, Edge::Right] {
            let seat = seat_for(edge);
            let panel = Rect::new(panel_for(seat, edge).x, 150., 380., 1100.);
            let at = |y: f32| neck(seat, panel, edge, y, 1., Some((top, bottom))).unwrap();
            // Inside the band the centre is where it was asked to be.
            assert!(near(at(600.).y, 600.));
            // Outside it, the neck stays clear of the rail's rounded corners.
            let lo = top + SHAPE_RADIUS + NECK_REACH;
            let hi = bottom - SHAPE_RADIUS - NECK_REACH;
            assert!(near(at(top).y, lo), "{edge:?}");
            assert!(near(at(bottom).y, hi), "{edge:?}");
        }
    }

    #[test]
    fn the_centre_of_a_rail_shorter_than_the_neck_is_the_middle_of_the_band() {
        let seat = seat_for(Edge::Right);
        let panel = panel_for(seat, Edge::Right);
        let n = neck(seat, panel, Edge::Right, 0., 1., Some((290., 350.))).unwrap();
        assert!(near(n.y, (290. + 350.) / 2.));
    }

    #[test]
    fn a_short_rail_at_the_panels_edge_keeps_the_neck_on_the_panels_straight_edge() {
        for edge in [Edge::Left, Edge::Right] {
            let base = seat_for(edge);
            // A one-seat rail whose seat sits at the panel's top end.
            let panel = Rect::new(panel_for(base, edge).x, 100., 380., 560.);
            let (top, bottom) = (100., 144.);
            let n = neck(base, panel, edge, 122., 1., Some((top, bottom))).unwrap();
            assert!(
                n.y >= panel.y + PANEL_RADIUS + NECK_REACH - 1e-4,
                "{edge:?}: the neck reaches into the panel's top corner at {}",
                n.y
            );
            let n = neck(base, panel, edge, 638., 1., Some((616., 660.))).unwrap();
            assert!(
                n.y <= panel.bottom() - PANEL_RADIUS - NECK_REACH + 1e-4,
                "{edge:?}: the neck reaches into the panel's bottom corner at {}",
                n.y
            );
        }
    }

    #[test]
    fn the_neck_stays_off_the_panels_rounded_corners() {
        let seat = seat_for(Edge::Right);
        let panel = panel_for(seat, Edge::Right);
        let n = neck(seat, panel, Edge::Right, panel.y - 500., 1., None).unwrap();
        assert!(near(n.y, panel.y + PANEL_RADIUS + NECK_REACH));
    }

    #[test]
    fn the_size_gate_opens_late_and_closes_early() {
        // Opening: hidden until 0.336, full at 0.636.
        assert_eq!(free(0.3, 0.), 0.);
        assert!(near(free(0.336, 0.), 0.));
        assert!(near(free(0.486, 0.), 0.5));
        assert!(near(free(0.636, 0.), 1.));
        assert_eq!(free(1., 0.), 1.);
        // Closing: up while the progress is over 0.16, full from 0.36.
        assert_eq!(free(0.16, 1.), 0.);
        assert!(near(free(0.26, 1.), 0.5));
        assert_eq!(free(0.36, 1.), 1.);
        assert_eq!(free(0.1, 1.), 0.);
        // Half way between the modes.
        assert!(near(free(0.26, 0.5), 0.5 * 0.5));
    }

    #[test]
    fn the_path_stays_within_its_bounds_and_the_bounds_within_the_window() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel, n) = rest(edge);
            let b = n.bounds();
            for curve in n.top_curves().into_iter().chain(n.bottom_curves()) {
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
            let s = scene(seat, Some((panel, PANEL_RADIUS)), Some(n)).unwrap();
            assert!(s.window.contains_rect(&b));
        }
    }

    #[test]
    fn the_window_contains_the_seat_the_body_and_the_neck_and_is_not_huge() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel, n) = rest(edge);
            let s = scene(seat, Some((panel, 24.)), Some(n)).unwrap();
            assert!(s.window.contains_rect(&seat));
            assert!(s.window.contains_rect(&panel));
            assert!(s.window.contains_rect(&n.bounds()));
            assert_eq!(s.radius, 24.);
            // The seat, its padding, the panel and the gap, plus the margin: no more.
            assert!(s.window.w <= 380. + 18. + 10. + 44. + 2. * WINDOW_MARGIN + 1e-3);
            assert!(s.window.h <= 560. + 2. * WINDOW_MARGIN + 1e-3);
        }
    }

    #[test]
    fn a_resting_scene_has_the_neck_and_no_body_and_an_empty_one_has_nothing() {
        let (seat, _, n) = rest(Edge::Right);
        let s = scene(seat, None, Some(n)).unwrap();
        assert!(s.body.is_none() && s.neck.is_some());
        assert!(s.window.contains_rect(&seat) && s.window.contains_rect(&n.bounds()));
        assert!(scene(seat, None, None).is_none());
    }
}
