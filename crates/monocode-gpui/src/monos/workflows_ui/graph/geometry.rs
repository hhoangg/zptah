//! The pure maths of the graph canvas: which part of the graph is in view (pan and zoom, fit),
//! the curved paths of the edges (cubic beziers that leave a port along the outward normal of its
//! side) and the router that picks the sides of every link. Nothing here touches GPUI, so it is
//! tested directly.
use monocode_core::mono::workflows::board_model::{Point, Size};

pub(in crate::monos) const MIN_ZOOM: f32 = 0.3;
pub(in crate::monos) const MAX_ZOOM: f32 = 1.5;
/// `fitView({ padding: 0.12, maxZoom: 1 })`, but never below 70%: a big graph is cut off at
/// the edges and centred on the picked node instead of shrunk until the cards cannot be read.
pub(in crate::monos) const FIT_PADDING: f32 = 0.12;
pub(in crate::monos) const FIT_MIN_ZOOM: f32 = 0.7;
pub(in crate::monos) const FIT_MAX_ZOOM: f32 = 1.0;
/// One press of a zoom button.
const ZOOM_STEP: f32 = 1.2;

/// A rectangle in graph space (or on screen).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::monos) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub(in crate::monos) fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub(in crate::monos) fn right(&self) -> f32 {
        self.x + self.w
    }

    pub(in crate::monos) fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub(in crate::monos) fn union(self, other: Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Rect::new(
            x,
            y,
            self.right().max(other.right()) - x,
            self.bottom().max(other.bottom()) - y,
        )
    }
}

/// The smallest rectangle holding all of `rects`; None for none.
pub(in crate::monos) fn bounds_of(rects: impl IntoIterator<Item = Rect>) -> Option<Rect> {
    rects.into_iter().reduce(Rect::union)
}

/// Which part of the graph is in view: a graph point `p` sits at `p * zoom + (x, y)` on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::monos) struct Viewport {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            zoom: 1.,
        }
    }
}

impl Viewport {
    pub(in crate::monos) fn to_screen(self, p: Point) -> Point {
        Point {
            x: p.x * self.zoom + self.x,
            y: p.y * self.zoom + self.y,
        }
    }

    pub(in crate::monos) fn to_graph(self, p: Point) -> Point {
        Point {
            x: (p.x - self.x) / self.zoom,
            y: (p.y - self.y) / self.zoom,
        }
    }
}

pub(in crate::monos) fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_nan() {
        return 1.;
    }
    zoom.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// The view that shows all of `content` in a view of `size`, `padding` (a share of the content)
/// around it, never zoomed in past `max_zoom` nor out past `min_zoom`. When the content does not
/// fit even at `min_zoom` the view is centred on `focus` (the picked card), else on the content.
pub(in crate::monos) fn fit_view(
    content: Rect,
    size: Size,
    padding: f32,
    min_zoom: f32,
    max_zoom: f32,
    focus: Option<Rect>,
) -> Viewport {
    let across = |view: f32, content: f32| {
        if content > 0. {
            view / (content * (1. + padding))
        } else {
            f32::INFINITY
        }
    };
    let wanted = across(size.width, content.w).min(across(size.height, content.h));
    let zoom = wanted.clamp(min_zoom.max(MIN_ZOOM), max_zoom);
    let zoom = if zoom.is_finite() { zoom } else { max_zoom };
    // Cut off at the floor: show the part around the picked card.
    let around = if wanted < min_zoom { focus } else { None }.unwrap_or(content);
    Viewport {
        x: size.width / 2. - (around.x + around.w / 2.) * zoom,
        y: size.height / 2. - (around.y + around.h / 2.) * zoom,
        zoom,
    }
}

/// The view that shows a scene: None while there is no room to show it in (a canvas that has not
/// been laid out has no size), so the view is not fitted to nothing.
pub(in crate::monos) fn fit_scene(
    content: Option<Rect>,
    size: Size,
    focus: Option<Rect>,
) -> Option<Viewport> {
    if !(size.width > 0. && size.height > 0.) {
        return None;
    }
    Some(match content {
        Some(content) => fit_view(
            content,
            size,
            FIT_PADDING,
            FIT_MIN_ZOOM,
            FIT_MAX_ZOOM,
            focus,
        ),
        None => Viewport::default(),
    })
}

/// `v` zoomed to `zoom` (kept within the limits) with the graph point under `anchor` staying
/// under it.
pub(in crate::monos) fn zoom_about(v: Viewport, zoom: f32, anchor: Point) -> Viewport {
    let zoom = clamp_zoom(zoom);
    let under = v.to_graph(anchor);
    Viewport {
        x: anchor.x - under.x * zoom,
        y: anchor.y - under.y * zoom,
        zoom,
    }
}

pub(in crate::monos) fn zoom_in(zoom: f32) -> f32 {
    clamp_zoom(zoom * ZOOM_STEP)
}

pub(in crate::monos) fn zoom_out(zoom: f32) -> f32 {
    clamp_zoom(zoom / ZOOM_STEP)
}

// --- edges ------------------------------------------------------------------------------------

/// How far a link's control points reach out from a port, within these limits (graph pixels), as
/// a share of the distance between its ends.
const REACH_SHARE: f32 = 0.45;
const REACH_MIN: f32 = 36.;
const REACH_MAX: f32 = 170.;
/// A curve is cut into straight pieces no further than this (graph pixels) from it.
const FLATTEN_TOLERANCE: f32 = 0.25;
const MAX_PIECES: usize = 64;
/// Pieces of the curve the router samples to score a candidate.
const SAMPLES: usize = 48;
/// A card is grown by this much before a curve is tested against it.
const CROSS_PAD: f32 = 4.;
/// How far behind its own side a port may sit from the other end and still face it.
const FACING_SLACK: f32 = 8.;
/// The score of a candidate: its length, plus this for every card or frame it crosses...
const CROSS_COST: f32 = 3000.;
/// ... minus this for a plain right to left link, ...
const RIGHT_LEFT_BONUS: f32 = 30.;
/// ... plus this for every link already on a side beyond the first, ...
const LOAD_COST: f32 = 60.;
/// ... plus this for a loop that uses a side its forward link already uses.
const TWIN_COST: f32 = 800.;
/// Links that share a side spread over this part of it, from this far in.
const SPREAD_FROM: f32 = 0.22;
const SPREAD_SPAN: f32 = 0.56;
/// The sort keys of U links sit this far out, beyond any coordinate of the other links.
const U_BAND: f32 = 1.0e6;
/// A U between close ends dips this share of the most the room allows, growing toward all of it
/// as the ends get further apart (over about this many graph pixels).
const U_REACH_FLOOR: f32 = 0.45;
const U_REACH_SCALE: f32 = 300.;

/// One side of a card or frame, where a link leaves or arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::monos) enum Side {
    Right,
    Bottom,
    Top,
    Left,
}

impl Side {
    /// The order a link's source sides are tried in (ties keep the first).
    const FROM_ORDER: [Side; 4] = [Side::Right, Side::Bottom, Side::Top, Side::Left];
    /// The order a link's target sides are tried in.
    const TO_ORDER: [Side; 4] = [Side::Left, Side::Top, Side::Bottom, Side::Right];

    /// The way out of the card at this side, as `(x, y)`.
    pub(in crate::monos) fn normal(self) -> (f32, f32) {
        match self {
            Side::Right => (1., 0.),
            Side::Bottom => (0., 1.),
            Side::Top => (0., -1.),
            Side::Left => (-1., 0.),
        }
    }

    /// Links on this side are told apart by their x (the top and the bottom) or their y.
    fn runs_along_x(self) -> bool {
        matches!(self, Side::Top | Side::Bottom)
    }
}

/// The place on `side` of `rect`, `at` (0 to 1) of the way along it.
pub(in crate::monos) fn port(rect: Rect, side: Side, at: f32) -> Point {
    match side {
        Side::Left => Point {
            x: rect.x,
            y: rect.y + rect.h * at,
        },
        Side::Right => Point {
            x: rect.right(),
            y: rect.y + rect.h * at,
        },
        Side::Top => Point {
            x: rect.x + rect.w * at,
            y: rect.y,
        },
        Side::Bottom => Point {
            x: rect.x + rect.w * at,
            y: rect.bottom(),
        },
    }
}

/// Whether a port on `from_side` at `from` and one on `to_side` at `to` both face the other end:
/// each side's outward normal dotted with the way to the other port is at least `-FACING_SLACK`.
pub(in crate::monos) fn faces(from: Point, from_side: Side, to: Point, to_side: Side) -> bool {
    let (vx, vy) = (to.x - from.x, to.y - from.y);
    let (n1, n2) = (from_side.normal(), to_side.normal());
    n1.0 * vx + n1.1 * vy >= -FACING_SLACK && -(n2.0 * vx + n2.1 * vy) >= -FACING_SLACK
}

/// One cubic bezier: the shape of every edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::monos) struct Curve {
    pub from: Point,
    pub c1: Point,
    pub c2: Point,
    pub to: Point,
}

fn lerp(a: Point, b: Point, t: f32) -> Point {
    Point {
        x: a.x + (b.x - a.x) * t,
        y: a.y + (b.y - a.y) * t,
    }
}

impl Curve {
    /// A link from the port `from` on `from_side` to the port `to` on `to_side`: its control
    /// points leave each port along the outward normal of its side, as far as 45% of the
    /// distance between the ports (at least 36 and at most 170).
    pub(in crate::monos) fn between(
        from: Point,
        from_side: Side,
        to: Point,
        to_side: Side,
    ) -> Curve {
        Curve::between_within(from, from_side, to, to_side, f32::INFINITY)
    }

    /// `between`, with the reach at most `max_reach`: for a curve that leaves and arrives by the
    /// same side (a U), which dips three quarters of its reach.
    pub(in crate::monos) fn between_within(
        from: Point,
        from_side: Side,
        to: Point,
        to_side: Side,
        max_reach: f32,
    ) -> Curve {
        let reach = (distance(from, to) * REACH_SHARE)
            .clamp(REACH_MIN, REACH_MAX)
            .min(max_reach);
        Curve::with_reach(from, from_side, to, to_side, reach)
    }

    /// A link between two ports whose control points reach out `reach`.
    fn with_reach(from: Point, from_side: Side, to: Point, to_side: Side, reach: f32) -> Curve {
        let (n1, n2) = (from_side.normal(), to_side.normal());
        Curve {
            from,
            c1: Point {
                x: from.x + n1.0 * reach,
                y: from.y + n1.1 * reach,
            },
            c2: Point {
                x: to.x + n2.0 * reach,
                y: to.y + n2.1 * reach,
            },
            to,
        }
    }

    /// The curve at `t`, written out (it is called for every sample of every candidate).
    fn point_at(&self, t: f32) -> Point {
        let u = 1. - t;
        let (a, b, c, d) = (u * u * u, 3. * u * u * t, 3. * u * t * t, t * t * t);
        Point {
            x: a * self.from.x + b * self.c1.x + c * self.c2.x + d * self.to.x,
            y: a * self.from.y + b * self.c1.y + c * self.c2.y + d * self.to.y,
        }
    }

    /// `SAMPLES + 1` points of the curve, evenly spaced in `t`: what the router scores.
    pub(in crate::monos) fn samples(&self) -> Vec<Point> {
        (0..=SAMPLES)
            .map(|i| match i {
                0 => self.from,
                i if i == SAMPLES => self.to,
                i => self.point_at(i as f32 / SAMPLES as f32),
            })
            .collect()
    }

    pub(in crate::monos) fn at(&self, t: f32) -> Point {
        let (a, b, c) = (
            lerp(self.from, self.c1, t),
            lerp(self.c1, self.c2, t),
            lerp(self.c2, self.to, t),
        );
        lerp(lerp(a, b, t), lerp(b, c, t), t)
    }

    /// The curve as straight pieces, from `from` to `to` (both included), none of them further
    /// than `FLATTEN_TOLERANCE` from the curve.
    pub(in crate::monos) fn flatten(&self) -> Vec<Point> {
        let second = |a: Point, b: Point, c: Point| {
            ((a.x - 2. * b.x + c.x).powi(2) + (a.y - 2. * b.y + c.y).powi(2)).sqrt()
        };
        let m = second(self.from, self.c1, self.c2).max(second(self.c1, self.c2, self.to));
        // The bound of the error of `n` pieces is `0.75 * m / n^2`.
        // An even count, so the middle of the curve is always one of the points.
        let pieces = ((0.75 * m / FLATTEN_TOLERANCE).sqrt().ceil() as usize).clamp(2, MAX_PIECES);
        let pieces = pieces + pieces % 2;
        (0..=pieces)
            .map(|i| match i {
                0 => self.from,
                i if i == pieces => self.to,
                i => self.at(i as f32 / pieces as f32),
            })
            .collect()
    }

    /// The arrowhead at its end, aligned with the tangent there.
    pub(in crate::monos) fn arrow(&self, length: f32, half: f32) -> Option<[Point; 3]> {
        // The end tangent points from the second control point (the first when it sits on the end).
        let before = if same(self.c2.x, self.to.x) && same(self.c2.y, self.to.y) {
            self.c1
        } else {
            self.c2
        };
        arrow_head(&[before, self.to], length, half)
    }
}

fn same(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

fn distance(a: Point, b: Point) -> f32 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt()
}

/// The triangle of an arrowhead at the end of the path: its tip, then its two back corners.
/// None when the path has no direction yet.
pub(in crate::monos) fn arrow_head(points: &[Point], length: f32, half: f32) -> Option<[Point; 3]> {
    let tip = *points.last()?;
    let from = points
        .iter()
        .rev()
        .find(|p| !(same(p.x, tip.x) && same(p.y, tip.y)))?;
    let span = distance(*from, tip);
    let (dx, dy) = ((tip.x - from.x) / span, (tip.y - from.y) / span);
    let base = Point {
        x: tip.x - dx * length,
        y: tip.y - dy * length,
    };
    Some([
        tip,
        Point {
            x: base.x - dy * half,
            y: base.y + dx * half,
        },
        Point {
            x: base.x + dy * half,
            y: base.y - dx * half,
        },
    ])
}

/// The pieces of a path of curves that meet end to end, as one run of points.
pub(in crate::monos) fn flatten_all(curves: &[Curve]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::new();
    for curve in curves {
        let mut points = curve.flatten();
        if !out.is_empty() {
            points.remove(0);
        }
        out.extend(points);
    }
    out
}

// --- the router -------------------------------------------------------------------------------

/// The length of the path through `points`.
pub(in crate::monos) fn path_length(points: &[Point]) -> f32 {
    points.windows(2).map(|w| distance(w[0], w[1])).sum()
}

/// The point `share` (0 to 1) of the way along the path through `points`, measured by its length.
pub(in crate::monos) fn point_along(points: &[Point], share: f32) -> Option<Point> {
    let first = *points.first()?;
    let mut left = path_length(points) * share.clamp(0., 1.);
    for w in points.windows(2) {
        let piece = distance(w[0], w[1]);
        if piece > 0. && left <= piece {
            return Some(lerp(w[0], w[1], left / piece));
        }
        left -= piece;
    }
    Some(points.last().copied().unwrap_or(first))
}

/// Whether `p` is inside `r` grown by `CROSS_PAD`.
fn in_padded(r: &Rect, p: Point) -> bool {
    p.x > r.x - CROSS_PAD
        && p.x < r.right() + CROSS_PAD
        && p.y > r.y - CROSS_PAD
        && p.y < r.bottom() + CROSS_PAD
}

/// How many of `obstacles` the path through `points` crosses: those, grown by 4, that one of its
/// points is inside. The first and last three points are left out, which sit at the ends' own
/// cards. Sampled points only: a path that steps over a thin card between two samples is not seen.
pub(in crate::monos) fn crossing_count(points: &[Point], obstacles: &[Rect]) -> usize {
    if points.len() <= 6 {
        return 0;
    }
    let inner = &points[3..points.len() - 3];
    obstacles
        .iter()
        .filter(|o| inner.iter().any(|p| in_padded(o, *p)))
        .count()
}

/// A link to route: where it starts and ends, who its ends are and what it must keep clear of.
#[derive(Clone, Debug)]
pub(in crate::monos) struct LinkSpec {
    pub from: Rect,
    pub to: Rect,
    /// Who the ends are, so links on the same card are counted together and a loop finds the
    /// forward link between the same two cards. The trigger frame has a key of its own.
    pub from_key: usize,
    pub to_key: usize,
    pub is_loop: bool,
    /// How far a link that leaves and arrives by the same side (a U) may dip: the room the layout
    /// leaves under (or over) the cards. `f32::INFINITY` for no limit.
    pub u_room: f32,
    /// Where on its right side the link leaves when it leaves by that side (a branch of an If or
    /// Switch, at the place of its handle), instead of being spread with the others.
    pub from_at: Option<f32>,
    /// The cards and frames the link should not cross: everything but its two ends, the frame of
    /// an end and what sits inside an end that is a frame.
    pub obstacles: Vec<Rect>,
}

impl LinkSpec {
    /// The curve of this link between two ports: a U dips no further than `u_room`.
    fn curve(&self, from: Point, from_side: Side, to: Point, to_side: Side) -> Curve {
        if from_side != to_side || !self.u_room.is_finite() {
            return Curve::between(from, from_side, to, to_side);
        }
        // A cubic with both control points `reach` out dips three quarters of it, so the reach
        // is at most the room over 0.75. It grows with the distance but never stops: a U that
        // spans more always dips more, so U's that nest do not cross.
        let cap = self.u_room / 0.75;
        let grown = 1. - (-distance(from, to) / U_REACH_SCALE).exp();
        let reach = cap * (U_REACH_FLOOR + (1. - U_REACH_FLOOR) * grown);
        Curve::with_reach(from, from_side, to, to_side, reach)
    }
}

/// A routed link.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::monos) struct LinkRoute {
    pub from_side: Side,
    pub to_side: Side,
    /// Where on its side each end sits (0 to 1).
    pub from_at: f32,
    pub to_at: f32,
    pub curve: Curve,
    /// Every candidate crossed a card: the link still goes through one.
    pub crossed: bool,
}

/// How many links the router has already put on each side of each card.
type Load = std::collections::HashMap<(usize, Side), usize>;
/// The links on each side of each card: `(link, whether it leaves there, sort key, tie break)`.
type Slots = std::collections::HashMap<(usize, Side), Vec<(usize, bool, f32, f32)>>;

/// The sides of the best candidate of `spec`: the pair among `from_sides` x `to_sides` that
/// faces and scores lowest (shorter, crossing nothing, right to left, on quiet sides). `twin` is
/// the sides the forward link between the same two cards got, for a loop. None when no pair faces.
fn best_sides(
    spec: &LinkSpec,
    from_sides: &[Side],
    to_sides: &[Side],
    load: &Load,
    twin: Option<(Side, Side)>,
    facing: bool,
) -> Option<(Side, Side)> {
    let mut best: Option<(f32, Side, Side)> = None;
    for &ss in from_sides {
        for &ts in to_sides {
            let (p1, p2) = (port(spec.from, ss, 0.5), port(spec.to, ts, 0.5));
            if facing && !faces(p1, ss, p2, ts) {
                continue;
            }
            let curve = spec.curve(p1, ss, p2, ts);
            let points = curve.samples();
            let mut score = path_length(&points)
                + CROSS_COST * cross_of(&curve, &points, &spec.obstacles) as f32;
            if ss == Side::Right && ts == Side::Left {
                score -= RIGHT_LEFT_BONUS;
            }
            let beyond = |key: usize, side: Side| {
                load.get(&(key, side))
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(1)
            };
            score += LOAD_COST * (beyond(spec.from_key, ss) + beyond(spec.to_key, ts)) as f32;
            if spec.is_loop && twin.is_some_and(|(f_from, f_to)| f_to == ss || f_from == ts) {
                score += TWIN_COST;
            }
            // A tie (a loop under the cards or over them) goes to the first tried, not to float noise.
            if best.is_none_or(|(b, _, _)| score < b - 1e-3) {
                best = Some((score, ss, ts));
            }
        }
    }
    best.map(|(_, ss, ts)| (ss, ts))
}

/// How many obstacles `curve` (sampled as `points`) crosses. A curve lies inside the box of its
/// four points, so an obstacle off that box is skipped without looking at the samples.
fn cross_of(curve: &Curve, points: &[Point], obstacles: &[Rect]) -> usize {
    let hull = [curve.from, curve.c1, curve.c2, curve.to];
    let lo_x = hull.iter().map(|p| p.x).fold(f32::INFINITY, f32::min) - CROSS_PAD;
    let hi_x = hull.iter().map(|p| p.x).fold(f32::NEG_INFINITY, f32::max) + CROSS_PAD;
    let lo_y = hull.iter().map(|p| p.y).fold(f32::INFINITY, f32::min) - CROSS_PAD;
    let hi_y = hull.iter().map(|p| p.y).fold(f32::NEG_INFINITY, f32::max) + CROSS_PAD;
    let near: Vec<Rect> = obstacles
        .iter()
        .filter(|o| o.x < hi_x && o.right() > lo_x && o.y < hi_y && o.bottom() > lo_y)
        .copied()
        .collect();
    crossing_count(points, &near)
}

/// Routes `links` (in the order of the edges): for each, the sides its ends use, where on them,
/// and the curve. Forward links are placed before loops; a loop avoids the sides the forward link
/// between the same two cards uses. The links that share a side of a card are then spread along
/// it, in the order of where their other ends are.
pub(in crate::monos) fn route_links(links: &[LinkSpec]) -> Vec<LinkRoute> {
    let order: Vec<usize> = (0..links.len())
        .filter(|&i| !links[i].is_loop)
        .chain((0..links.len()).filter(|&i| links[i].is_loop))
        .collect();
    let mut chosen: Vec<(Side, Side)> = vec![(Side::Right, Side::Left); links.len()];
    let mut placed: Vec<bool> = vec![false; links.len()];
    let mut load = Load::new();
    for &i in &order {
        let spec = &links[i];
        let twin = spec
            .is_loop
            .then(|| {
                links.iter().enumerate().position(|(j, f)| {
                    placed[j]
                        && !f.is_loop
                        && f.from_key == spec.to_key
                        && f.to_key == spec.from_key
                })
            })
            .flatten()
            .map(|j| chosen[j]);
        let sides = best_sides(spec, &Side::FROM_ORDER, &Side::TO_ORDER, &load, twin, true)
            .unwrap_or((Side::Right, Side::Left));
        chosen[i] = sides;
        placed[i] = true;
        *load.entry((spec.from_key, sides.0)).or_insert(0) += 1;
        *load.entry((spec.to_key, sides.1)).or_insert(0) += 1;
    }
    // Spread the links that share one side of one card: sorted by where their other end is along
    // that side.
    let mut slots: Slots = Slots::new();
    let centre = |r: Rect| Point {
        x: r.x + r.w / 2.,
        y: r.y + r.h / 2.,
    };
    for (i, spec) in links.iter().enumerate() {
        let (cs, ct) = (centre(spec.from), centre(spec.to));
        let u = chosen[i].0 == chosen[i].1;
        // Where a link sits among those of its side: by where its other end is along the side.
        // A U (both ends on one side) is ordered so that U's nest and do not cross: those that
        // go toward the start of the side first, the nearer ones first, then those that go toward
        // its end, the farther ones first. Ties (the same two cards) are told apart by the order
        // of the links, opposite at the two ends.
        let key = |side: Side, own: Point, other: Point, u: bool| {
            let (own, other) = if side.runs_along_x() {
                (own.x, other.x)
            } else {
                (own.y, other.y)
            };
            match (u, other - own) {
                (false, _) => other,
                (true, rel) if rel < 0. => -U_BAND + rel.abs(),
                (true, rel) => U_BAND - rel,
            }
        };
        // A branch pinned to the place of its handle is not spread with the others.
        if !(spec.from_at.is_some() && chosen[i].0 == Side::Right) {
            slots
                .entry((spec.from_key, chosen[i].0))
                .or_default()
                .push((i, true, key(chosen[i].0, cs, ct, u), i as f32));
        }
        slots.entry((spec.to_key, chosen[i].1)).or_default().push((
            i,
            false,
            key(chosen[i].1, ct, cs, u),
            -(i as f32),
        ));
    }
    let mut at: Vec<(f32, f32)> = links
        .iter()
        .zip(&chosen)
        .map(|(l, c)| match l.from_at {
            Some(pin) if c.0 == Side::Right => (pin, 0.5),
            _ => (0.5, 0.5),
        })
        .collect();
    for list in slots.values_mut() {
        list.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.3.total_cmp(&b.3)));
        let n = list.len();
        for (rank, (i, from, _, _)) in list.iter().enumerate() {
            let share = if n == 1 {
                0.5
            } else {
                SPREAD_FROM + SPREAD_SPAN * rank as f32 / (n - 1) as f32
            };
            if *from {
                at[*i].0 = share;
            } else {
                at[*i].1 = share;
            }
        }
    }
    links
        .iter()
        .enumerate()
        .map(|(i, spec)| {
            let ((ss, ts), (fa, ta)) = (chosen[i], at[i]);
            let curve = spec.curve(port(spec.from, ss, fa), ss, port(spec.to, ts, ta), ts);
            let crossed = cross_of(&curve, &curve.samples(), &spec.obstacles) > 0;
            LinkRoute {
                from_side: ss,
                to_side: ts,
                from_at: fa,
                to_at: ta,
                curve,
                crossed,
            }
        })
        .collect()
}

/// The wire drawn while a connection is dragged: from the handle at `from` on `from_side` of the
/// card `source` toward `target` (the card under the pointer), arriving on the side of it the
/// router picks (the facing one that makes the shortest curve that keeps clear of the source;
/// when no side of the target faces the handle, the best one anyway); with no card under the
/// pointer, a curve to the pointer that arrives on the side facing the handle.
pub(in crate::monos) fn preview_curve(
    from: Point,
    from_side: Side,
    source: Rect,
    target: Option<Rect>,
    pointer: Point,
) -> Curve {
    if let Some(card) = target {
        let spec = LinkSpec {
            from: Rect::new(from.x, from.y, 0., 0.),
            to: card,
            from_key: 0,
            to_key: 1,
            is_loop: false,
            u_room: f32::INFINITY,
            from_at: None,
            obstacles: vec![source],
        };
        let sides = [from_side];
        let load = Load::new();
        if let Some((_, ts)) = best_sides(&spec, &sides, &Side::TO_ORDER, &load, None, true) {
            return Curve::between(from, from_side, port(card, ts, 0.5), ts);
        }
        // No side of the card faces the handle (it is behind it): the wire has to turn round, so
        // it reaches out further, as far as it takes to clear the source.
        let mut best: Option<(f32, Curve)> = None;
        for ts in Side::TO_ORDER {
            let to = port(card, ts, 0.5);
            let base = (distance(from, to) * REACH_SHARE).clamp(REACH_MIN, REACH_MAX);
            for times in [1., 2., 3., 4.] {
                let curve = Curve::with_reach(from, from_side, to, ts, base * times);
                let points = curve.samples();
                let score = path_length(&points)
                    + CROSS_COST * cross_of(&curve, &points, &spec.obstacles) as f32;
                if best.is_none_or(|(b, _)| score < b - 1e-3) {
                    best = Some((score, curve));
                }
            }
        }
        return best.map_or_else(
            || Curve::between(from, from_side, port(card, Side::Left, 0.5), Side::Left),
            |(_, curve)| curve,
        );
    }
    // The side whose way out points most at the handle.
    let (vx, vy) = (from.x - pointer.x, from.y - pointer.y);
    let ts = Side::TO_ORDER
        .into_iter()
        .max_by(|a, b| {
            let dot = |s: Side| s.normal().0 * vx + s.normal().1 * vy;
            dot(*a).total_cmp(&dot(*b))
        })
        .unwrap_or(Side::Left);
    Curve::between(from, from_side, pointer, ts)
}
