//! The pure maths of the graph canvas: which part of the graph is in view (pan and zoom, fit),
//! and the curved paths of the edges (cubic beziers that leave an out to the right and enter an
//! in from the left, loops that dip under the cards). Nothing here touches GPUI, so it is tested directly.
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

/// The least a link's control points reach out horizontally, in graph pixels (they scale with the
/// zoom with everything else).
const MIN_REACH: f32 = 40.;
/// How far a loop dips below the cards it spans, as a share of its width, within the limits.
const LOOP_DIP_SHARE: f32 = 0.18;
const LOOP_DIP_MIN: f32 = 26.;
const LOOP_DIP_MAX: f32 = 110.;
/// A curve is cut into straight pieces no further than this (graph pixels) from it.
const FLATTEN_TOLERANCE: f32 = 0.25;
const MAX_PIECES: usize = 64;
/// How far a link back runs clear of the cards it goes round.
const BACK_CLEARANCE: f32 = 30.;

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
    /// A link from an out on the right of a card to the in on the left of the next: it leaves
    /// horizontally to the right and arrives horizontally from the left, its control points
    /// reaching out half the way across (at least `MIN_REACH`).
    pub(in crate::monos) fn link(source: Point, target: Point) -> Curve {
        let reach = MIN_REACH.max((target.x - source.x).abs() * 0.5);
        Curve {
            from: source,
            c1: Point {
                x: source.x + reach,
                y: source.y,
            },
            c2: Point {
                x: target.x - reach,
                y: target.y,
            },
            to: target,
        }
    }

    /// A loop from a later card back to an earlier one, `above` or under the cards: it leaves
    /// the first straight up (or down), arcs over (or under) everything between and comes back
    /// into the second.
    pub(in crate::monos) fn loop_back(source: Point, target: Point, above: bool) -> Curve {
        let span = (source.x - target.x).abs();
        let dip = (span * LOOP_DIP_SHARE).clamp(LOOP_DIP_MIN, LOOP_DIP_MAX);
        // The middle of the curve is at `(from + to) / 2 + 3/4 k`: pick `k` so that it is `dip`
        // beyond the farther end.
        let k = if above {
            (source.y.min(target.y) - dip - (source.y + target.y) / 2.) / 0.75
        } else {
            (source.y.max(target.y) + dip - (source.y + target.y) / 2.) / 0.75
        };
        Curve {
            from: source,
            c1: Point {
                x: source.x,
                y: source.y + k,
            },
            c2: Point {
                x: target.x,
                y: target.y + k,
            },
            to: target,
        }
    }

    /// A link back to a card that is not to the right of its source: it leaves the source to the
    /// right, runs round both cards under them and comes into the target from the left, so it
    /// never crosses either. Two curves that meet at the middle of the run under the cards.
    pub(in crate::monos) fn back_link(
        source: Point,
        source_card: Rect,
        target: Point,
        target_card: Rect,
    ) -> Vec<Curve> {
        let low = source_card.bottom().max(target_card.bottom()) + BACK_CLEARANCE;
        let right = source.x.max(target_card.right()) + BACK_CLEARANCE;
        let left = target.x.min(source_card.x) - BACK_CLEARANCE;
        let mid = Point {
            x: (source.x + target.x) / 2.,
            y: low,
        };
        // The control points of a curve that bulges to `edge` reach a third further.
        let out = (right - source.x) * 4. / 3. + MIN_REACH / 2.;
        let into = (target.x - left) * 4. / 3. + MIN_REACH / 2.;
        let hold = MIN_REACH.max((source.x - target.x).abs() / 2.);
        vec![
            Curve {
                from: source,
                c1: Point {
                    x: source.x + out,
                    y: source.y,
                },
                c2: Point {
                    x: mid.x + hold,
                    y: low,
                },
                to: mid,
            },
            Curve {
                from: mid,
                c1: Point {
                    x: mid.x - hold,
                    y: low,
                },
                c2: Point {
                    x: target.x - into,
                    y: target.y,
                },
                to: target,
            },
        ]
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
