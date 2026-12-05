//! Pure geometry (spec 7.2, 8.1, 8.2, 10.6). Own small types so the tests do
//! not depend on gpui. All values are in logical points, y grows downward.
use serde::{Deserialize, Serialize};

/// One seat button (the slot) and its avatar at 100 percent.
pub(crate) const SLOT: f32 = 44.;
pub(crate) const AVATAR: f32 = 40.;
/// The flare zone above the band's top end, at 100 percent: the concave
/// fillet that melts the band into the screen edge, meeting it this far
/// beyond the band end (the rail follows openbot's profile, see `look`).
pub(crate) const FLARE: f32 = 24.;
/// The strip below the band's bottom end, at 100 percent. It holds the bottom
/// flare (`FLARE` of it) and the drag handle arc, which reaches 35 px below the
/// band end (`look::HANDLE_CENTER_BELOW`) plus half of its widest stroke.
pub(crate) const HANDLE_ZONE: f32 = 38.;
/// Padding inside the band above the first seat and below the last one.
pub(crate) const SHAPE_PAD: f32 = 10.;
/// Space on each side of a seat inside the shape. It leaves room
/// for the open avatar's 1.12 scale.
pub(crate) const SIDE_PAD: f32 = 10.;
/// The dock window's width at 100 percent.
pub(crate) const DOCK_W: f32 = SLOT + 2. * SIDE_PAD;
/// Space between two seats; the temporary-start marker falls in it.
pub(crate) const SEAT_GAP: f32 = 10.;
/// Distance from one seat's top to the next one's.
pub(crate) const PITCH: f32 = SLOT + SEAT_GAP;
/// Where the first seat starts, from the top of the dock window.
pub(crate) const SEAT_TOP: f32 = FLARE + SHAPE_PAD;
/// The dock's height is `seats * PITCH + PADDING`: the top flare zone, the
/// padding of the band top and bottom, and the bottom handle zone, minus the
/// gap after the last seat.
pub(crate) const PADDING: f32 = FLARE + 2. * SHAPE_PAD + HANDLE_ZONE - SEAT_GAP;
/// The dock panel: the chat card only (the tray panel adds a 56 pt Mono rail
/// to its 384 pt, the dock panel has none: the dock is the rail), as in
/// `monos/floating.rs`. 380 by 560 with a 24 radius, like openbot's agent dock
/// (the owner asked on 2026-12-05 for the dock to look and feel like it); the
/// panel window's 370 pt minimum width does not force more.
pub(crate) const PANEL_WIDTH: f32 = 380.;
pub(crate) const PANEL_HEIGHT: f32 = 560.;
pub(crate) const PANEL_RADIUS: f32 = 24.;
/// Gap between the rail's inner edge and the panel, which the neck bridges.
pub(crate) const PANEL_GAP: f32 = 18.;
/// The inset kept from the work area.
pub(crate) const MARGIN: f32 = 12.;
/// The first part of the open progress in which the droplet leaves the seat
/// and slides to the panel's rail-facing edge; the rest grows it to full size.
pub(crate) const SLIDE_END: f32 = 0.42;
/// Gap between a seat and the hover card's window (the card itself sits
/// `hover_card::CARD_PAD` further in, where its shadow is).
pub(crate) const HOVER_GAP: f32 = 4.;
/// The default dock offset along the edge.
pub(crate) const DEFAULT_OFFSET: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Size {
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub(crate) fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub(crate) fn right(&self) -> f32 {
        self.x + self.w
    }
    pub(crate) fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub(crate) fn center(&self) -> Point {
        Point {
            x: self.x + self.w / 2.,
            y: self.y + self.h / 2.,
        }
    }
    /// Whether `other` lies fully inside this rect.
    pub(crate) fn contains_rect(&self, other: &Rect) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right()
            && other.bottom() <= self.bottom()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Edge {
    Left,
    Right,
}

/// Clamps an offset into `0..=1`; a NaN becomes the default.
pub(crate) fn clamp_offset(offset: f32) -> f32 {
    if offset.is_nan() {
        DEFAULT_OFFSET
    } else {
        offset.clamp(0., 1.)
    }
}

/// How far the window is moved down from the middle at the default offset, so
/// the band (not the window) is centred there: the window has a flare zone
/// above the band and a taller handle zone below it.
pub(crate) fn centre_lean(scale: f32) -> f32 {
    (HANDLE_ZONE - FLARE) / 2. * scale
}

/// The y of a dock of height `dock_h` for `offset`. With no travel room (the
/// dock fills the work area, or is taller) the offset is ignored. The offset
/// still runs `0..=1` from the work area's top to its bottom, but `0.5` lands
/// `lean` px below the middle (see `centre_lean`): the two halves are linear.
pub(crate) fn offset_to_y(work: Rect, dock_h: f32, lean: f32, offset: f32) -> f32 {
    let travel = work.h - dock_h;
    if travel <= 0. {
        return work.y;
    }
    let mid = travel / 2. + lean.clamp(0., travel / 2.);
    let o = clamp_offset(offset);
    work.y
        + if o <= 0.5 {
            2. * o * mid
        } else {
            mid + (2. * o - 1.) * (travel - mid)
        }
}

/// The inverse of `offset_to_y`, clamped to `0..=1`. Used when a drag ends.
pub(crate) fn y_to_offset(work: Rect, dock_h: f32, lean: f32, y: f32) -> f32 {
    let travel = work.h - dock_h;
    if travel <= 0. {
        return DEFAULT_OFFSET;
    }
    let mid = travel / 2. + lean.clamp(0., travel / 2.);
    let d = y - work.y;
    clamp_offset(if d <= mid {
        if mid <= 0. { 0. } else { d / mid / 2. }
    } else if travel - mid <= 0. {
        1.
    } else {
        0.5 + (d - mid) / (travel - mid) / 2.
    })
}

/// How far the seat column fades out at an end it can still scroll past, at
/// 100 percent (openbot's `SEAT_FADE`). Also the margin kept around a seat that
/// is scrolled into view.
pub(crate) const SEAT_FADE: f32 = 24.;

/// The dock window's height: `seats * PITCH + PADDING`, scaled, at most the
/// height of the panel that opens for a seat (`PANEL_HEIGHT`, not scaled: the
/// panel does not follow the dock's size setting) and at most the work area's
/// height (the seat column scrolls beyond that).
pub(crate) fn dock_height(seat_count: usize, scale: f32, work_h: f32) -> f32 {
    ((seat_count as f32 * PITCH + PADDING) * scale)
        .min(PANEL_HEIGHT)
        .min(work_h)
}

/// The full height of the seat column's content: every seat and the shape
/// padding above the first and below the last one, scaled.
pub(crate) fn seat_content_height(seat_count: usize, scale: f32) -> f32 {
    (seat_count as f32 * PITCH + PADDING - FLARE - HANDLE_ZONE).max(0.) * scale
}

/// The height of the visible part of the seat column in a dock window of height
/// `dock_h`: the window minus the top flare zone and the bottom handle zone.
pub(crate) fn seat_view_height(dock_h: f32, scale: f32) -> f32 {
    (dock_h - (FLARE + HANDLE_ZONE) * scale).max(0.)
}

/// The largest scroll of a column of `content_h` seen through `view_h`.
pub(crate) fn max_scroll(content_h: f32, view_h: f32) -> f32 {
    (content_h - view_h).max(0.)
}

/// `scroll` clamped to `0..=max` (an empty range gives 0).
pub(crate) fn clamp_scroll(scroll: f32, max: f32) -> f32 {
    if scroll.is_nan() {
        return 0.;
    }
    scroll.clamp(0., max.max(0.))
}

/// The scroll that shows the seat at slot `index`: the smallest change from
/// `current` that leaves the seat plus a `SEAT_FADE` margin visible on both
/// sides, clamped to `0..=max` (openbot's `revealScroll`). The seat's top in
/// the column is `SHAPE_PAD + index * PITCH`.
pub(crate) fn scroll_to_reveal(
    current: f32,
    index: usize,
    scale: f32,
    view_h: f32,
    max: f32,
) -> f32 {
    let top = (SHAPE_PAD + index as f32 * PITCH) * scale;
    let fade = SEAT_FADE * scale;
    let target = (top - fade).min(current.max(top + SLOT * scale + fade - view_h));
    clamp_scroll(target, max)
}

/// Scroll distances below this many px do not count as scrollable.
const FADE_EPSILON: f32 = 0.5;

/// Whether the top and the bottom of the seat column fade: the top while it
/// can scroll up, the bottom while it can scroll down (by more than half a px).
pub(crate) fn fade_ends(scroll: f32, max: f32) -> (bool, bool) {
    (scroll > FADE_EPSILON, scroll < max - FADE_EPSILON)
}

/// The dock window rect (height: see `dock_height`).
pub(crate) fn dock_rect(
    work: Rect,
    edge: Edge,
    offset: f32,
    seat_count: usize,
    scale: f32,
) -> Rect {
    // On the right edge the width is a whole number of points, rounded up: a
    // fractional width (76.8 at 120 percent) puts the window's origin between
    // pixels and leaves the fill short of the screen edge. The extra is on the
    // screen side (the seats are placed from the window's left side), so the
    // distance from the seats to the panel does not change. On the left edge
    // the origin is the work area's, so the exact width is kept.
    let exact = DOCK_W * scale;
    let w = match edge {
        Edge::Right => exact.ceil(),
        Edge::Left => exact,
    }
    .min(work.w);
    let h = dock_height(seat_count, scale, work.h);
    let x = match edge {
        Edge::Left => work.x,
        Edge::Right => work.right() - w,
    };
    Rect::new(x, offset_to_y(work, h, centre_lean(scale), offset), w, h)
}

/// The rect of the seat at `index` in the dock window `dock`: the view puts the
/// first seat `SEAT_TOP` below the top (handle zone plus shape padding), one
/// `PITCH` per seat, minus how far the column is scrolled (`scroll`, px, 0 at
/// the top; negative is treated as 0), and `SIDE_PAD` in from the side.
/// `index` is fractional while a seat moves. A seat that the column has
/// scrolled out of view is clamped to the band, so the ghost still leaves
/// from the band's end and never from the flare or handle zone beyond it.
pub(crate) fn seat_rect(dock: Rect, index: f32, scale: f32, scroll: f32) -> Rect {
    let slot = SLOT * scale;
    let y = dock.y + SEAT_TOP * scale + index * PITCH * scale - scroll.max(0.);
    let y = clamp_lo(
        y,
        dock.y + FLARE * scale,
        dock.bottom() - HANDLE_ZONE * scale - slot,
    );
    Rect::new(
        dock.x + SIDE_PAD * scale,
        y,
        (dock.w - 2. * SIDE_PAD * scale).clamp(0., slot),
        slot.min(dock.h),
    )
}

/// `value` clamped to `lo..=hi`; when the range is empty, `lo` wins.
fn clamp_lo(value: f32, lo: f32, hi: f32) -> f32 {
    value.min(hi).max(lo)
}

/// The side padding of the shape around a seat rect (it is `SIDE_PAD` at the
/// seat's own scale, and a seat is `SLOT` wide at 100 percent).
pub(crate) fn side_pad(seat: Rect) -> f32 {
    SIDE_PAD * seat.w / SLOT
}

/// The real panel's rect. `edge` is the dock's edge; the panel sits on the side
/// facing the screen centre, `PANEL_GAP` from the shape's inner edge (the seat
/// plus its side padding), centred vertically on the rail (`rail` is the
/// shape's `(top, bottom)`), not on the seat: switching seats never moves it.
/// It is kept inside the work area with `MARGIN`.
pub(crate) fn panel_rect(work: Rect, rail: (f32, f32), seat: Rect, edge: Edge) -> Rect {
    let pad = side_pad(seat);
    let x = match edge {
        Edge::Left => seat.right() + pad + PANEL_GAP,
        Edge::Right => seat.x - pad - PANEL_GAP - PANEL_WIDTH,
    };
    let y = (rail.0 + rail.1) / 2. - PANEL_HEIGHT / 2.;
    Rect::new(
        clamp_lo(x, work.x + MARGIN, work.right() - MARGIN - PANEL_WIDTH),
        clamp_lo(y, work.y + MARGIN, work.bottom() - MARGIN - PANEL_HEIGHT),
        PANEL_WIDTH,
        PANEL_HEIGHT,
    )
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// The shape's body while the panel opens or closes, and its corner radius.
/// `p` is the spring progress (0 closed, 1 open, not clamped: a wobbly spring
/// overshoots) and `mode` blends the open path (0) into the close path (1).
///
/// Two phases, like openbot's agent dock. Until `SLIDE_END` the droplet leaves
/// the seat: its screen-side edge slides from the seat's to the panel's
/// rail-facing edge with an ease-out, while the height grows from the seat's
/// to the rail's `room` (the closing droplet stops at a seat-sized zone around
/// the seat instead). After it the height grows to the full panel. The width
/// is `seat + (panel - seat) * p^(1 + 0.7 * mode)`: linear when opening, and
/// narrowing sooner when closing. The radius goes from the seat's half height
/// (22) to `PANEL_RADIUS` as the height grows. At `p = 0` the body is the seat.
pub(crate) fn drop_rect(
    seat: Rect,
    panel: Rect,
    edge: Edge,
    room: (f32, f32),
    p: f32,
    mode: f32,
) -> (Rect, f32) {
    let mode = mode.clamp(0., 1.);
    let slide = (p / SLIDE_END).clamp(0., 1.);
    let eased = 1. - (1. - slide) * (1. - slide);
    let width = seat.w + (panel.w - seat.w) * p.max(0.).powf(1. + 0.7 * mode);
    let (start, end) = match edge {
        Edge::Right => (seat.right(), panel.right()),
        Edge::Left => (seat.x, panel.x),
    };
    let screen_side = lerp(start, end, eased);
    let x = match edge {
        Edge::Right => screen_side - width,
        Edge::Left => screen_side,
    };
    // The rail's room, never smaller than the seat, and the seat-sized zone.
    let room_top = room.0.min(seat.y);
    let room_bottom = room.1.max(seat.bottom());
    let drop = seat.h * 1.1;
    let drop_top = room_top.max(seat.center().y - drop);
    let drop_bottom = room_bottom.min(seat.center().y + drop);
    let middle_top = lerp(room_top, drop_top, mode);
    let middle_bottom = lerp(room_bottom, drop_bottom, mode);
    let staged = |from: f32, middle: f32, to: f32| {
        if p <= SLIDE_END {
            lerp(from, middle, eased)
        } else {
            let t = ((p - SLIDE_END) / (1. - SLIDE_END)).clamp(0., 1.);
            lerp(middle, to, t * t * (3. - 2. * t))
        }
    };
    let top = staged(seat.y, middle_top, panel.y);
    let bottom = staged(seat.bottom(), middle_bottom, panel.bottom());
    let grown = if panel.h > seat.h {
        ((bottom - top - seat.h) / (panel.h - seat.h)).clamp(0., 1.)
    } else {
        1.
    };
    let radius = lerp(seat.h / 2., PANEL_RADIUS, grown);
    (
        Rect::new(x, top, width.max(0.), (bottom - top).max(0.)),
        radius,
    )
}

/// The hover card of a seat: beside the shape toward the screen centre,
/// `HOVER_GAP` from its inner edge, centred on the seat, clamped to the work
/// area.
pub(crate) fn hover_card_rect(work: Rect, seat: Rect, edge: Edge, card: Size) -> Rect {
    let pad = side_pad(seat);
    let x = match edge {
        Edge::Left => seat.right() + pad + HOVER_GAP,
        Edge::Right => seat.x - pad - HOVER_GAP - card.w,
    };
    let y = seat.center().y - card.h / 2.;
    Rect::new(
        clamp_lo(x, work.x, work.right() - card.w),
        clamp_lo(y, work.y, work.bottom() - card.h),
        card.w,
        card.h,
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn seat_rect_follows_the_view_layout_and_stays_in_the_dock() {
        let dock = Rect::new(956., 100., DOCK_W, 3. * PITCH + PADDING);
        let first = seat_rect(dock, 0., 1., 0.);
        assert_eq!((first.x, first.y), (956. + SIDE_PAD, 100. + SEAT_TOP));
        assert_eq!((first.w, first.h), (SLOT, SLOT));
        assert_eq!(seat_rect(dock, 2., 1., 0.).y, 100. + SEAT_TOP + 2. * PITCH);
        // The seat sits centered in the dock's width.
        assert_eq!(first.x - dock.x, dock.right() - first.right());
        // A seat scrolled below the dock sits at the band's bottom end.
        let far = seat_rect(dock, 50., 1., 0.);
        assert_eq!(far.bottom(), dock.bottom() - HANDLE_ZONE);
        assert!(dock.contains_rect(&far));
        // Scaled.
        let big = Rect::new(900., 0., DOCK_W * 1.4, (3. * PITCH + PADDING) * 1.4);
        let seat = seat_rect(big, 1., 1.4, 0.);
        assert!((seat.y - (SEAT_TOP * 1.4 + PITCH * 1.4)).abs() < 1e-3);
        assert!((seat.x - (900. + SIDE_PAD * 1.4)).abs() < 1e-3);
    }

    #[test]
    fn seat_rect_follows_the_scroll_offset() {
        // Regression: the ghost opened beside the wrong seat in a scrolled column.
        let dock = Rect::new(956., 100., DOCK_W, 800.);
        let top = seat_rect(dock, 5., 1., 0.);
        let scrolled = seat_rect(dock, 5., 1., 2. * PITCH);
        assert_eq!(top.y - scrolled.y, 2. * PITCH);
        // The seat that scrolled to the top is the one that was two below it.
        assert_eq!(
            seat_rect(dock, 2., 1., 2. * PITCH).y,
            seat_rect(dock, 0., 1., 0.).y
        );
        // Scrolled above the dock: clamped to the band's top, not the flare zone.
        assert_eq!(seat_rect(dock, 0., 1., 3. * PITCH).y, dock.y + FLARE);
        let big = Rect::new(900., 0., DOCK_W * 1.4, 800.);
        assert!(
            (seat_rect(big, 0., 1.4, 1000.).y - FLARE * 1.4).abs() < 1e-3,
            "scaled band top"
        );
        // Below: clamped to the band's bottom end.
        assert_eq!(
            seat_rect(dock, 40., 1., 0.).bottom(),
            dock.bottom() - HANDLE_ZONE
        );
        // Scaled.
        let got = seat_rect(big, 3., 1.4, 40.).y;
        assert!((got - (SEAT_TOP * 1.4 + 3. * PITCH * 1.4 - 40.)).abs() < 1e-3);
        // A negative scroll (overscroll) counts as 0.
        assert_eq!(seat_rect(dock, 1., 1., -10.), seat_rect(dock, 1., 1., 0.));
    }

    #[test]
    fn the_rail_has_openbots_numbers_at_100_percent() {
        // Pad 10, seat 44, pitch 54, width 64; the band is 54n + 10 tall and a
        // 24 px flare zone sits above it, the handle zone below it.
        assert_eq!((SHAPE_PAD, SLOT, PITCH, DOCK_W), (10., 44., 54., 64.));
        assert_eq!(SEAT_TOP, FLARE + SHAPE_PAD);
        for n in [1_usize, 3, 5] {
            let dock = dock_rect(Rect::new(0., 0., 1440., 2000.), Edge::Right, 0., n, 1.);
            let band = dock.h - FLARE - HANDLE_ZONE;
            assert_eq!(band, 54. * n as f32 + 10.);
            // The first seat is 10 below the band's top, the last 10 above its end.
            let first = seat_rect(dock, 0., 1., 0.);
            let last = seat_rect(dock, (n - 1) as f32, 1., 0.);
            assert_eq!(first.y - (dock.y + FLARE), 10.);
            assert_eq!(dock.bottom() - HANDLE_ZONE - last.bottom(), 10.);
        }
    }

    #[test]
    fn a_marker_fits_in_the_gap_between_two_seats() {
        const { assert!(SEAT_GAP >= crate::agent_dock::look::MARKER_RISE + 2.) };
    }

    use super::*;

    /// A 1440x900 display with a 25 px menu bar on top and a 70 px Dock below.
    const WORK: Rect = Rect {
        x: 0.,
        y: 25.,
        w: 1440.,
        h: 805.,
    };

    #[test]
    fn dock_sits_on_the_left_edge() {
        let r = dock_rect(WORK, Edge::Left, 0., 3, 1.);
        assert_eq!((r.x, r.w, r.h), (0., DOCK_W, 3. * PITCH + PADDING));
    }

    #[test]
    fn the_right_window_is_a_whole_number_of_points_wide_and_touches_the_screen_edge() {
        for scale in [0.7_f32, 1., 1.2, 1.4] {
            let r = dock_rect(WORK, Edge::Right, 0.5, 3, scale);
            assert_eq!(r.w, (DOCK_W * scale).ceil(), "{scale}");
            assert_eq!(r.w.fract(), 0.);
            assert_eq!(r.right(), WORK.right());
            assert_eq!(r.x.fract(), 0., "an origin on a whole point");
            // The seat keeps its pad from the inner side.
            let seat = seat_rect(r, 0., scale, 0.);
            assert!((seat.x - r.x - SIDE_PAD * scale).abs() < 1e-3);
            let left = dock_rect(WORK, Edge::Left, 0.5, 3, scale);
            assert_eq!((left.x, left.w), (WORK.x, DOCK_W * scale));
        }
        assert_eq!(dock_rect(WORK, Edge::Right, 0.5, 3, 1.2).w, 77.);
    }

    #[test]
    fn dock_sits_on_the_right_edge() {
        let r = dock_rect(WORK, Edge::Right, 0., 3, 1.);
        assert_eq!((r.x, r.right()), (1440. - DOCK_W, 1440.));
    }

    #[test]
    fn the_window_outer_edge_is_the_work_area_edge_at_every_scale_and_edge() {
        let work = Rect::new(1440., 25., 1920., 1055.);
        for scale in [0.7_f32, 1., 1.15, 1.2, 1.4] {
            for offset in [0., 0.5, 1.] {
                let right = dock_rect(work, Edge::Right, offset, 3, scale);
                assert_eq!(right.right(), work.right(), "right {scale} {offset}");
                assert!(right.w >= DOCK_W * scale, "never narrower than the shape");
                let left = dock_rect(work, Edge::Left, offset, 3, scale);
                assert_eq!(left.x, work.x, "left {scale} {offset}");
            }
        }
    }

    #[test]
    fn an_offset_of_0_is_the_top_of_the_work_area() {
        let r = dock_rect(WORK, Edge::Right, 0., 3, 1.);
        assert_eq!(r.y, 25.);
    }

    #[test]
    fn an_offset_of_1_is_the_bottom_of_the_work_area() {
        let r = dock_rect(WORK, Edge::Right, 1., 3, 1.);
        assert_eq!(r.bottom(), WORK.bottom());
    }

    #[test]
    fn an_offset_of_half_centres_the_band_not_the_window() {
        for scale in [0.7_f32, 1., 1.2, 1.4] {
            let r = dock_rect(WORK, Edge::Right, 0.5, 3, scale);
            let band_top = r.y + FLARE * scale;
            let band_bottom = r.bottom() - HANDLE_ZONE * scale;
            let centre = (band_top + band_bottom) / 2.;
            assert!((centre - WORK.center().y).abs() < 1e-3, "{scale}: {centre}");
            // The ends of the range are unchanged.
            assert_eq!(dock_rect(WORK, Edge::Right, 0., 3, scale).y, WORK.y);
            assert!(
                (dock_rect(WORK, Edge::Right, 1., 3, scale).bottom() - WORK.bottom()).abs() < 1e-3
            );
        }
    }

    #[test]
    fn an_out_of_range_offset_is_clamped() {
        let top = dock_rect(WORK, Edge::Left, -3., 3, 1.);
        let bottom = dock_rect(WORK, Edge::Left, 7., 3, 1.);
        assert_eq!(top.y, WORK.y);
        assert_eq!(bottom.bottom(), WORK.bottom());
        assert_eq!(clamp_offset(f32::NAN), 0.5);
        assert_eq!(clamp_offset(-0.1), 0.);
        assert_eq!(clamp_offset(1.1), 1.);
    }

    #[test]
    fn the_dock_scales_with_the_size_setting() {
        let small = dock_rect(WORK, Edge::Right, 0.5, 4, 0.7);
        let big = dock_rect(WORK, Edge::Right, 0.5, 4, 1.4);
        assert_eq!(small.w, (DOCK_W * 0.7).ceil());
        assert!((small.h - (4. * PITCH + PADDING) * 0.7).abs() < 1e-3);
        assert_eq!(big.w, (DOCK_W * 1.4).ceil());
        assert!((big.h - (4. * PITCH + PADDING) * 1.4).abs() < 1e-3);
    }

    #[test]
    fn height_is_capped_at_the_panel_height_at_every_scale() {
        for scale in [0.7, 1.0, 1.4] {
            let r = dock_rect(WORK, Edge::Right, 0.3, 17, scale);
            assert_eq!(r.h, PANEL_HEIGHT, "scale {scale}");
            assert!(WORK.contains_rect(&r), "scale {scale}");
            let few = dock_rect(WORK, Edge::Right, 0.3, 3, scale);
            assert!((few.h - (3. * PITCH + PADDING) * scale).abs() < 1e-3);
        }
    }

    #[test]
    fn the_dock_height_is_capped_by_the_panel_height_then_the_work_area() {
        assert_eq!(dock_height(17, 1., 2000.), PANEL_HEIGHT);
        assert_eq!(dock_height(3, 1., 2000.), 3. * PITCH + PADDING);
        // The largest count that still fits uncapped.
        assert_eq!(dock_height(9, 1., 2000.), 9. * PITCH + PADDING);
        assert_eq!(dock_height(10, 1., 2000.), PANEL_HEIGHT);
        // A small work area wins over the panel height.
        assert_eq!(dock_height(17, 1., 300.), 300.);
        assert_eq!(dock_height(17, 1.5, 400.), 400.);
        // The cap does not follow the size setting: the panel does not.
        assert_eq!(dock_height(17, 0.7, 2000.), PANEL_HEIGHT);
        assert_eq!(dock_height(17, 1.4, 2000.), PANEL_HEIGHT);
    }

    #[test]
    fn the_seat_view_and_the_scroll_range_follow_the_capped_height() {
        let h = dock_height(17, 1., 2000.);
        let view = seat_view_height(h, 1.);
        assert_eq!(view, PANEL_HEIGHT - FLARE - HANDLE_ZONE);
        let content = seat_content_height(17, 1.);
        assert_eq!(content, 17. * PITCH + 2. * SHAPE_PAD - SEAT_GAP);
        let max = max_scroll(content, view);
        assert_eq!(max, content - view);
        assert!(max > 0.);
        // The seats fit: nothing to scroll.
        let few = dock_height(3, 1., 2000.);
        assert_eq!(
            max_scroll(seat_content_height(3, 1.), seat_view_height(few, 1.)),
            0.
        );
    }

    #[test]
    fn scroll_is_clamped_to_zero_and_the_maximum() {
        assert_eq!(clamp_scroll(-5., 100.), 0.);
        assert_eq!(clamp_scroll(40., 100.), 40.);
        assert_eq!(clamp_scroll(150., 100.), 100.);
        assert_eq!(clamp_scroll(10., 0.), 0.);
        assert_eq!(clamp_scroll(10., -3.), 0.);
        assert_eq!(clamp_scroll(f32::NAN, 100.), 0.);
    }

    #[test]
    fn a_seat_below_the_view_scrolls_in_with_the_fade_margin() {
        let (view, max) = (400., 600.);
        // Seat 12 sits at 130 + 12 * 54 = 778 .. 822 from the content's top.
        let got = scroll_to_reveal(0., 12, 1., view, max);
        assert_eq!(got, SHAPE_PAD + 12. * PITCH + SLOT + SEAT_FADE - view);
        // The seat's bottom plus the margin now sits at the view's bottom.
        assert!(got <= max);
    }

    #[test]
    fn a_seat_above_the_view_scrolls_in_with_the_fade_margin() {
        let (view, max) = (400., 600.);
        let got = scroll_to_reveal(500., 3, 1., view, max);
        assert_eq!(got, SHAPE_PAD + 3. * PITCH - SEAT_FADE);
        // The first seat cannot go below 0.
        assert_eq!(scroll_to_reveal(500., 0, 1., view, max), 0.);
    }

    #[test]
    fn a_seat_already_in_view_does_not_scroll() {
        let (view, max) = (400., 600.);
        // Seat 5: top 280, bottom 324, inside 100..500 with a 24 margin.
        assert_eq!(scroll_to_reveal(100., 5, 1., view, max), 100.);
        // The last seat at the end clamps to the maximum.
        assert_eq!(scroll_to_reveal(0., 100, 1., view, max), max);
    }

    #[test]
    fn the_reveal_scroll_scales_with_the_dock() {
        let got = scroll_to_reveal(0., 12, 1.5, 600., 900.);
        let want = (SHAPE_PAD + 12. * PITCH + SLOT + SEAT_FADE) * 1.5 - 600.;
        assert!((got - want).abs() < 1e-3);
    }

    #[test]
    fn the_column_fades_only_at_an_end_it_can_scroll_past() {
        assert_eq!(fade_ends(0., 200.), (false, true));
        assert_eq!(fade_ends(80., 200.), (true, true));
        assert_eq!(fade_ends(200., 200.), (true, false));
        // Nothing to scroll: no fade at all.
        assert_eq!(fade_ends(0., 0.), (false, false));
        // Under half a px from an end is that end.
        assert_eq!(fade_ends(0.4, 200.), (false, true));
        assert_eq!(fade_ends(199.6, 200.), (true, false));
    }

    #[test]
    fn a_seat_in_a_capped_dock_follows_the_scroll_on_screen() {
        let dock = dock_rect(WORK, Edge::Right, 0.5, 17, 1.);
        let scroll = scroll_to_reveal(0., 12, 1., seat_view_height(dock.h, 1.), 1000.);
        assert!(scroll > 0.);
        let shown = seat_rect(dock, 12., 1., scroll);
        assert_eq!(shown.y, dock.y + SEAT_TOP + 12. * PITCH - scroll);
        // After revealing, the seat lies inside the band with its margin.
        assert!(shown.bottom() + SEAT_FADE <= dock.bottom() - HANDLE_ZONE + 1e-3);
        assert!(shown.y >= dock.y + FLARE);
    }

    #[test]
    fn offset_moves_a_capped_dock_along_the_work_area() {
        let top = dock_rect(WORK, Edge::Left, 0., 100, 1.);
        let bottom = dock_rect(WORK, Edge::Left, 1., 100, 1.);
        assert_eq!(top.y, WORK.y);
        assert_eq!(bottom.bottom(), WORK.bottom());
        let short = Rect::new(0., 25., 1440., 300.);
        for offset in [0., 0.5, 1.] {
            let r = dock_rect(short, Edge::Left, offset, 100, 1.);
            assert_eq!((r.y, r.h), (25., 300.), "offset {offset}");
        }
    }

    #[test]
    fn a_work_area_shorter_than_the_dock_keeps_the_dock_inside() {
        let short = Rect::new(0., 25., 1440., 120.);
        let r = dock_rect(short, Edge::Left, 0.5, 10, 1.);
        assert_eq!((r.y, r.h), (25., 120.));
    }

    #[test]
    fn the_work_area_top_inset_is_respected_with_a_bottom_inset_too() {
        let r = dock_rect(WORK, Edge::Right, 0., 2, 1.);
        assert!(r.y >= 25.);
        let r = dock_rect(WORK, Edge::Right, 1., 2, 1.);
        assert!(r.bottom() <= 25. + 805.);
    }

    #[test]
    fn a_second_display_origin_is_respected() {
        let work = Rect::new(1440., 0., 1920., 1055.);
        let left = dock_rect(work, Edge::Left, 0.5, 3, 1.);
        let right = dock_rect(work, Edge::Right, 0.5, 3, 1.);
        assert_eq!(left.x, 1440.);
        assert_eq!(right.right(), 3360.);
    }

    #[test]
    fn y_and_offset_round_trip() {
        let h = 140.;
        for offset in [0., 0.25, 0.5, 1.] {
            let y = offset_to_y(WORK, h, 0., offset);
            assert!((y_to_offset(WORK, h, 0., y) - offset).abs() < 1e-5);
            let lean = centre_lean(1.);
            let y = offset_to_y(WORK, h, lean, offset);
            assert!((y_to_offset(WORK, h, lean, y) - offset).abs() < 1e-5);
        }
        assert_eq!(y_to_offset(WORK, h, 0., -500.), 0.);
        assert_eq!(y_to_offset(WORK, h, 0., 5000.), 1.);
        assert_eq!(y_to_offset(WORK, WORK.h, 0., 100.), 0.5);
    }

    fn seat_of(dock: Rect, index: usize) -> Rect {
        seat_rect(dock, index as f32, 1., 0.)
    }

    /// The rail's `(top, bottom)` in these tests: the dock window.
    fn rail_of(dock: Rect) -> (f32, f32) {
        (dock.y, dock.bottom())
    }

    #[test]
    fn panel_opens_toward_the_centre_from_the_right_edge() {
        let dock = dock_rect(WORK, Edge::Right, 0.5, 3, 1.);
        let seat = seat_of(dock, 1);
        let p = panel_rect(WORK, rail_of(dock), seat, Edge::Right);
        assert_eq!((p.w, p.h), (380., 560.));
        assert_eq!(
            p.right(),
            dock.x - PANEL_GAP,
            "PANEL_GAP from the shape's inner edge"
        );
        assert!(WORK.contains_rect(&p));
    }

    #[test]
    fn panel_opens_toward_the_centre_from_the_left_edge() {
        let dock = dock_rect(WORK, Edge::Left, 0.5, 3, 1.);
        let seat = seat_of(dock, 1);
        let p = panel_rect(WORK, rail_of(dock), seat, Edge::Left);
        assert_eq!(
            p.x,
            dock.right() + PANEL_GAP,
            "PANEL_GAP from the shape's inner edge"
        );
        assert!(WORK.contains_rect(&p));
    }

    #[test]
    fn the_panel_and_the_hover_card_keep_their_gap_to_the_shape_at_every_scale() {
        for scale in [0.7, 1., 1.4] {
            for edge in [Edge::Left, Edge::Right] {
                let dock = dock_rect(WORK, edge, 0.5, 3, scale);
                let seat = seat_rect(dock, 1., scale, 0.);
                let p = panel_rect(WORK, rail_of(dock), seat, edge);
                let c = hover_card_rect(WORK, seat, edge, CARD);
                let (panel_gap, card_gap) = match edge {
                    Edge::Right => (dock.x - p.right(), dock.x - c.right()),
                    Edge::Left => (p.x - dock.right(), c.x - dock.right()),
                };
                assert!((panel_gap - PANEL_GAP).abs() < 1e-3, "{edge:?} {scale}");
                assert!((card_gap - HOVER_GAP).abs() < 1e-3, "{edge:?} {scale}");
            }
        }
    }

    #[test]
    fn panel_is_centred_on_the_rail_not_on_the_seat() {
        let dock = dock_rect(WORK, Edge::Right, 0.5, 3, 1.);
        let rail = rail_of(dock);
        let rail_centre = (rail.0 + rail.1) / 2.;
        // Every seat gets the very same panel, so switching seats never moves it.
        let first = panel_rect(WORK, rail, seat_of(dock, 0), Edge::Right);
        assert!((first.center().y - rail_centre).abs() < 1e-3);
        for i in 1..3 {
            assert_eq!(panel_rect(WORK, rail, seat_of(dock, i), Edge::Right), first);
        }
    }

    #[test]
    fn panel_is_clamped_near_the_top_corners() {
        for edge in [Edge::Left, Edge::Right] {
            let dock = dock_rect(WORK, edge, 0., 3, 1.);
            let p = panel_rect(WORK, rail_of(dock), seat_of(dock, 0), edge);
            assert_eq!(p.y, WORK.y + MARGIN, "{edge:?}");
            assert!(WORK.contains_rect(&p), "{edge:?}");
        }
    }

    #[test]
    fn panel_is_clamped_near_the_bottom_corners() {
        for edge in [Edge::Left, Edge::Right] {
            let dock = dock_rect(WORK, edge, 1., 3, 1.);
            let p = panel_rect(WORK, rail_of(dock), seat_of(dock, 2), edge);
            assert_eq!(p.bottom(), WORK.bottom() - MARGIN, "{edge:?}");
            assert!(WORK.contains_rect(&p), "{edge:?}");
        }
    }

    #[test]
    fn panel_is_clamped_horizontally_in_a_narrow_work_area() {
        let narrow = Rect::new(0., 0., 440., 800.);
        let seat = Rect::new(396., 100., AVATAR, AVATAR);
        let p = panel_rect(narrow, (80., 380.), seat, Edge::Right);
        // The natural x is outside the inset, so it is pushed to the inset.
        assert_eq!(p.x, MARGIN);
        assert!(narrow.contains_rect(&p));
    }

    #[test]
    fn panel_in_a_tiny_work_area_anchors_to_the_top_left_inset() {
        let tiny = Rect::new(0., 0., 300., 300.);
        let seat = Rect::new(250., 100., AVATAR, AVATAR);
        let p = panel_rect(tiny, (80., 380.), seat, Edge::Right);
        assert_eq!((p.x, p.y), (MARGIN, MARGIN));
    }

    fn drop_fixture(edge: Edge) -> (Rect, Rect, (f32, f32)) {
        let dock = dock_rect(WORK, edge, 0.5, 3, 1.);
        let seat = seat_of(dock, 1);
        let rail = rail_of(dock);
        let room = (rail.0 + SIDE_PAD, rail.1 - SIDE_PAD);
        (seat, panel_rect(WORK, rail, seat, edge), room)
    }

    #[test]
    fn the_droplet_starts_as_the_seat_and_ends_as_the_panel() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel, room) = drop_fixture(edge);
            let (start, r0) = drop_rect(seat, panel, edge, room, 0., 0.);
            assert!(rect_close(start, seat), "{edge:?} {start:?}");
            assert!((r0 - SLOT / 2.).abs() < 1e-3, "{r0}");
            let (end, r1) = drop_rect(seat, panel, edge, room, 1., 0.);
            assert!(rect_close(end, panel), "{edge:?} {end:?}");
            assert!((r1 - PANEL_RADIUS).abs() < 1e-3, "{r1}");
            // A closing droplet also ends at the seat.
            let (shut, _) = drop_rect(seat, panel, edge, room, 0., 1.);
            assert!(rect_close(shut, seat), "{edge:?} {shut:?}");
        }
    }

    fn rect_close(a: Rect, b: Rect) -> bool {
        (a.x - b.x).abs() < 1e-3
            && (a.y - b.y).abs() < 1e-3
            && (a.w - b.w).abs() < 1e-3
            && (a.h - b.h).abs() < 1e-3
    }

    #[test]
    fn the_droplet_reaches_the_panels_rail_side_edge_at_the_end_of_the_slide() {
        let (seat, panel, room) = drop_fixture(Edge::Right);
        let (g, _) = drop_rect(seat, panel, Edge::Right, room, SLIDE_END, 0.);
        assert!((g.right() - panel.right()).abs() < 1e-3, "{g:?}");
        // The height has reached the rail's room by then, not the panel's.
        assert!((g.y - room.0).abs() < 1e-3 && (g.bottom() - room.1).abs() < 1e-3);
        let (seat, panel, room) = drop_fixture(Edge::Left);
        let (g, _) = drop_rect(seat, panel, Edge::Left, room, SLIDE_END, 0.);
        assert!((g.x - panel.x).abs() < 1e-3, "{g:?}");
    }

    #[test]
    fn the_droplet_grows_monotonically_while_opening() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel, room) = drop_fixture(edge);
            let mut prev = drop_rect(seat, panel, edge, room, 0., 0.).0;
            for i in 1..=40 {
                let (g, r) = drop_rect(seat, panel, edge, room, i as f32 / 40., 0.);
                assert!(g.w >= prev.w - 1e-3 && g.h >= prev.h - 1e-3, "{edge:?} {i}");
                assert!((SLOT / 2. - 1e-3..=PANEL_RADIUS + 1e-3).contains(&r), "{r}");
                prev = g;
            }
        }
    }

    #[test]
    fn the_closing_droplet_stops_at_a_seat_sized_zone_and_narrows_sooner() {
        let (seat, panel, room) = drop_fixture(Edge::Right);
        let (open, _) = drop_rect(seat, panel, Edge::Right, room, SLIDE_END, 0.);
        let (shut, _) = drop_rect(seat, panel, Edge::Right, room, SLIDE_END, 1.);
        assert!((shut.h - 2.2 * seat.h).abs() < 1e-3, "{shut:?}");
        assert!(shut.h < open.h);
        assert!(shut.w < open.w, "p^1.7 narrows sooner than p");
    }

    #[test]
    fn the_droplet_keeps_the_screen_side_edge_between_seat_and_panel() {
        let (seat, panel, room) = drop_fixture(Edge::Right);
        let (g, _) = drop_rect(seat, panel, Edge::Right, room, 0.2, 0.);
        assert!(g.right() <= seat.right() && g.right() >= panel.right());
        let (seat, panel, room) = drop_fixture(Edge::Left);
        let (g, _) = drop_rect(seat, panel, Edge::Left, room, 0.2, 0.);
        assert!(g.x >= seat.x && g.x <= panel.x);
    }

    const CARD: Size = Size { w: 160., h: 48. };

    #[test]
    fn hover_card_is_beside_the_seat_toward_the_centre() {
        let dock = dock_rect(WORK, Edge::Right, 0.5, 3, 1.);
        let seat = seat_of(dock, 1);
        let c = hover_card_rect(WORK, seat, Edge::Right, CARD);
        assert_eq!(c.right(), dock.x - HOVER_GAP);
        assert!((c.center().y - seat.center().y).abs() < 1e-3);
        let dock = dock_rect(WORK, Edge::Left, 0.5, 3, 1.);
        let seat = seat_of(dock, 1);
        let c = hover_card_rect(WORK, seat, Edge::Left, CARD);
        assert_eq!(c.x, dock.right() + HOVER_GAP);
    }

    #[test]
    fn hover_card_stays_in_the_work_area_on_both_edges() {
        for edge in [Edge::Left, Edge::Right] {
            for offset in [0., 1.] {
                let dock = dock_rect(WORK, edge, offset, 3, 1.);
                for i in 0..3 {
                    let c = hover_card_rect(WORK, seat_of(dock, i), edge, CARD);
                    assert!(WORK.contains_rect(&c), "{edge:?} {offset} {i}");
                }
            }
        }
    }
}
