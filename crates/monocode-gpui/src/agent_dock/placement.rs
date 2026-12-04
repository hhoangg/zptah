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
/// `monos/floating.rs`.
pub(crate) const PANEL_WIDTH: f32 = 384.;
pub(crate) const PANEL_HEIGHT: f32 = 560.;
/// Gap between seat and panel, and the inset kept from the work area.
pub(crate) const MARGIN: f32 = 12.;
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

/// The dock window rect. Height is `seats * PITCH + PADDING`, scaled, and at
/// most the work area's height (the seat column scrolls beyond that).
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
    let h = ((seat_count as f32 * PITCH + PADDING) * scale).min(work.h);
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

/// The real panel's rect for a seat. `edge` is the dock's edge; the panel sits
/// on the side facing the screen centre, centred on the seat vertically, with
/// `MARGIN` between it and the shape's inner edge (the seat plus its side
/// padding), and is kept inside the work area with `MARGIN`.
pub(crate) fn panel_rect(work: Rect, seat: Rect, edge: Edge) -> Rect {
    let pad = side_pad(seat);
    let x = match edge {
        Edge::Left => seat.right() + pad + MARGIN,
        Edge::Right => seat.x - pad - MARGIN - PANEL_WIDTH,
    };
    let y = seat.center().y - PANEL_HEIGHT / 2.;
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

/// The ghost frame at progress `t`: the seat rect at `t = 0` and the panel
/// rect at `t = 1`. Each side moves linearly, so the side facing the seat
/// starts on the seat and the width and height grow monotonically. `t` is not
/// clamped: a wobbly spring may overshoot the end.
pub(crate) fn ghost_rect(seat: Rect, panel: Rect, t: f32) -> Rect {
    let left = lerp(seat.x, panel.x, t);
    let top = lerp(seat.y, panel.y, t);
    let right = lerp(seat.right(), panel.right(), t);
    let bottom = lerp(seat.bottom(), panel.bottom(), t);
    Rect::new(left, top, right - left, bottom - top)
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
    fn height_is_capped_at_the_work_area_at_every_scale() {
        for scale in [0.7, 1.0, 1.4] {
            let r = dock_rect(WORK, Edge::Right, 0.3, 100, scale);
            assert_eq!(r.h, WORK.h, "scale {scale}");
            assert!(WORK.contains_rect(&r), "scale {scale}");
        }
    }

    #[test]
    fn offset_is_ignored_when_the_dock_fills_the_work_area() {
        for offset in [0., 0.5, 1.] {
            let r = dock_rect(WORK, Edge::Left, offset, 100, 1.);
            assert_eq!(r.y, WORK.y, "offset {offset}");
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

    #[test]
    fn panel_opens_toward_the_centre_from_the_right_edge() {
        let dock = dock_rect(WORK, Edge::Right, 0.5, 3, 1.);
        let seat = seat_of(dock, 1);
        let p = panel_rect(WORK, seat, Edge::Right);
        assert_eq!((p.w, p.h), (384., 560.));
        assert_eq!(
            p.right(),
            dock.x - MARGIN,
            "MARGIN from the shape's inner edge"
        );
        assert!(WORK.contains_rect(&p));
    }

    #[test]
    fn panel_opens_toward_the_centre_from_the_left_edge() {
        let dock = dock_rect(WORK, Edge::Left, 0.5, 3, 1.);
        let seat = seat_of(dock, 1);
        let p = panel_rect(WORK, seat, Edge::Left);
        assert_eq!(
            p.x,
            dock.right() + MARGIN,
            "MARGIN from the shape's inner edge"
        );
        assert!(WORK.contains_rect(&p));
    }

    #[test]
    fn the_panel_and_the_hover_card_keep_their_gap_to_the_shape_at_every_scale() {
        for scale in [0.7, 1., 1.4] {
            for edge in [Edge::Left, Edge::Right] {
                let dock = dock_rect(WORK, edge, 0.5, 3, scale);
                let seat = seat_rect(dock, 1., scale, 0.);
                let p = panel_rect(WORK, seat, edge);
                let c = hover_card_rect(WORK, seat, edge, CARD);
                let (panel_gap, card_gap) = match edge {
                    Edge::Right => (dock.x - p.right(), dock.x - c.right()),
                    Edge::Left => (p.x - dock.right(), c.x - dock.right()),
                };
                assert!((panel_gap - MARGIN).abs() < 1e-3, "{edge:?} {scale}");
                assert!((card_gap - HOVER_GAP).abs() < 1e-3, "{edge:?} {scale}");
            }
        }
    }

    #[test]
    fn panel_is_centred_on_the_seat_when_there_is_room() {
        let dock = dock_rect(WORK, Edge::Right, 0.5, 3, 1.);
        let seat = seat_of(dock, 1);
        let p = panel_rect(WORK, seat, Edge::Right);
        assert!((p.center().y - seat.center().y).abs() < 1e-3);
    }

    #[test]
    fn panel_is_clamped_near_the_top_corners() {
        for edge in [Edge::Left, Edge::Right] {
            let dock = dock_rect(WORK, edge, 0., 3, 1.);
            let p = panel_rect(WORK, seat_of(dock, 0), edge);
            assert_eq!(p.y, WORK.y + MARGIN, "{edge:?}");
            assert!(WORK.contains_rect(&p), "{edge:?}");
        }
    }

    #[test]
    fn panel_is_clamped_near_the_bottom_corners() {
        for edge in [Edge::Left, Edge::Right] {
            let dock = dock_rect(WORK, edge, 1., 3, 1.);
            let p = panel_rect(WORK, seat_of(dock, 2), edge);
            assert_eq!(p.bottom(), WORK.bottom() - MARGIN, "{edge:?}");
            assert!(WORK.contains_rect(&p), "{edge:?}");
        }
    }

    #[test]
    fn panel_is_clamped_horizontally_in_a_narrow_work_area() {
        let narrow = Rect::new(0., 0., 440., 800.);
        let seat = Rect::new(396., 100., AVATAR, AVATAR);
        let p = panel_rect(narrow, seat, Edge::Right);
        // The natural x (-10) is outside the inset, so it is pushed to the inset.
        assert_eq!(p.x, MARGIN);
        assert!(narrow.contains_rect(&p));
    }

    #[test]
    fn panel_in_a_tiny_work_area_anchors_to_the_top_left_inset() {
        let tiny = Rect::new(0., 0., 300., 300.);
        let p = panel_rect(tiny, Rect::new(250., 100., AVATAR, AVATAR), Edge::Right);
        assert_eq!((p.x, p.y), (MARGIN, MARGIN));
    }

    fn ghost_fixture(edge: Edge) -> (Rect, Rect) {
        let dock = dock_rect(WORK, edge, 0.5, 3, 1.);
        let seat = seat_of(dock, 1);
        (seat, panel_rect(WORK, seat, edge))
    }

    #[test]
    fn ghost_starts_at_the_seat_and_ends_at_the_panel() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel) = ghost_fixture(edge);
            assert_eq!(ghost_rect(seat, panel, 0.), seat, "{edge:?}");
            assert_eq!(ghost_rect(seat, panel, 1.), panel, "{edge:?}");
        }
    }

    #[test]
    fn ghost_grows_monotonically() {
        for edge in [Edge::Left, Edge::Right] {
            let (seat, panel) = ghost_fixture(edge);
            let mut prev = ghost_rect(seat, panel, 0.);
            for i in 1..=20 {
                let g = ghost_rect(seat, panel, i as f32 / 20.);
                assert!(g.w >= prev.w && g.h >= prev.h, "{edge:?} step {i}");
                prev = g;
            }
        }
    }

    #[test]
    fn ghost_keeps_the_seat_side_edge_between_seat_and_panel() {
        let (seat, panel) = ghost_fixture(Edge::Right);
        let g = ghost_rect(seat, panel, 0.5);
        assert!(g.right() <= seat.right() && g.right() >= panel.right());
        let (seat, panel) = ghost_fixture(Edge::Left);
        let g = ghost_rect(seat, panel, 0.5);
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
