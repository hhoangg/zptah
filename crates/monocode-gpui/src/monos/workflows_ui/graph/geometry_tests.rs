//! The pure maths of the graph canvas: fit view, zoom, and the curved edge paths (a link from the
//! right of one card to the left of the next, and the loop that dips under the cards).
use super::geometry::*;
use monocode_core::mono::workflows::board_model::{Point, Size};

fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.001
}

fn same(a: Point, b: Point) -> bool {
    close(a.x, b.x) && close(a.y, b.y)
}

// --- viewport ---------------------------------------------------------------------------------

#[test]
fn fit_view_centres_content_that_is_smaller_than_the_view_at_zoom_one() {
    let v = fit_view(
        Rect::new(0., 0., 100., 100.),
        Size {
            width: 200.,
            height: 400.,
        },
        FIT_PADDING,
        FIT_MIN_ZOOM,
        FIT_MAX_ZOOM,
        None,
    );
    assert!(close(v.zoom, 1.));
    assert!(same(v.to_screen(at(50., 50.)), at(100., 200.)));
}

#[test]
fn fit_view_shrinks_big_content_to_the_view_with_the_padding() {
    let v = fit_view(
        Rect::new(100., 50., 1000., 500.),
        Size {
            width: 800.,
            height: 800.,
        },
        FIT_PADDING,
        FIT_MIN_ZOOM,
        FIT_MAX_ZOOM,
        None,
    );
    // The width is the tight side: 800 / (1000 * 1.12), above the floor.
    assert!(close(v.zoom, 800. / 1120.));
    assert!(same(v.to_screen(at(600., 300.)), at(400., 400.)));
}

#[test]
fn fit_view_never_goes_below_seventy_percent_or_above_its_own_maximum() {
    let size = Size {
        width: 400.,
        height: 400.,
    };
    let huge = fit_view(
        Rect::new(0., 0., 10_000., 10_000.),
        size,
        FIT_PADDING,
        FIT_MIN_ZOOM,
        FIT_MAX_ZOOM,
        None,
    );
    assert!(close(huge.zoom, 0.7));
    assert!(close(FIT_MIN_ZOOM, 0.7));
    let tiny = fit_view(
        Rect::new(0., 0., 10., 10.),
        size,
        FIT_PADDING,
        FIT_MIN_ZOOM,
        1.0,
        None,
    );
    assert!(close(tiny.zoom, 1.));
    let capped = fit_view(
        Rect::new(0., 0., 10., 10.),
        size,
        FIT_PADDING,
        FIT_MIN_ZOOM,
        1.5,
        None,
    );
    assert!(close(capped.zoom, 1.5));
}

#[test]
fn a_graph_too_big_for_the_floor_is_centred_on_the_picked_card() {
    let size = Size {
        width: 400.,
        height: 400.,
    };
    let content = Rect::new(0., 0., 5_000., 600.);
    let card = Rect::new(3_000., 200., 232., 48.);
    let v = fit_view(
        content,
        size,
        FIT_PADDING,
        FIT_MIN_ZOOM,
        FIT_MAX_ZOOM,
        Some(card),
    );
    assert!(close(v.zoom, 0.7));
    assert!(same(v.to_screen(at(3_116., 224.)), at(200., 200.)));
    // Without a picked card it is the middle of the graph.
    let plain = fit_view(content, size, FIT_PADDING, FIT_MIN_ZOOM, FIT_MAX_ZOOM, None);
    assert!(same(plain.to_screen(at(2_500., 300.)), at(200., 200.)));
}

#[test]
fn a_graph_that_fits_is_shown_whole_whatever_is_picked() {
    let size = Size {
        width: 1_000.,
        height: 600.,
    };
    let content = Rect::new(0., 0., 800., 200.);
    let card = Rect::new(600., 100., 232., 48.);
    let v = fit_view(
        content,
        size,
        FIT_PADDING,
        FIT_MIN_ZOOM,
        FIT_MAX_ZOOM,
        Some(card),
    );
    assert!(v.zoom >= 0.7);
    assert!(same(v.to_screen(at(400., 100.)), at(500., 300.)));
}

#[test]
fn a_canvas_without_room_is_not_fitted() {
    let content = Some(Rect::new(0., 0., 100., 100.));
    let none = Size {
        width: 0.,
        height: 300.,
    };
    assert_eq!(fit_scene(content, none, None), None);
    assert_eq!(
        fit_scene(
            content,
            Size {
                width: 300.,
                height: 0.
            },
            None
        ),
        None
    );
    let room = Size {
        width: 300.,
        height: 300.,
    };
    assert!(fit_scene(content, room, None).is_some());
    // Nothing to show still fits, to the origin.
    assert_eq!(fit_scene(None, room, None), Some(Viewport::default()));
}

#[test]
fn zoom_keeps_the_point_under_the_pointer_where_it_is() {
    let v = Viewport {
        x: 30.,
        y: -20.,
        zoom: 0.8,
    };
    let anchor = at(120., 90.);
    let before = v.to_graph(anchor);
    let z = zoom_about(v, 1.3, anchor);
    assert!(close(z.zoom, 1.3));
    assert!(same(z.to_screen(before), anchor));
}

#[test]
fn zoom_stays_between_the_limits() {
    let v = Viewport::default();
    assert!(close(zoom_about(v, 9., at(0., 0.)).zoom, MAX_ZOOM));
    assert!(close(zoom_about(v, 0.01, at(0., 0.)).zoom, MIN_ZOOM));
    assert!(close(clamp_zoom(f32::NAN), 1.));
}

#[test]
fn the_buttons_zoom_by_a_fifth_each_press() {
    assert!(close(zoom_in(1.), 1.2));
    assert!(close(zoom_out(1.2), 1.));
    assert!(close(zoom_in(1.4), MAX_ZOOM));
    assert!(close(zoom_out(0.31), MIN_ZOOM));
}

#[test]
fn bounds_cover_every_rect_and_nothing_gives_none() {
    assert_eq!(bounds_of([]), None);
    let all = bounds_of([
        Rect::new(10., 20., 30., 40.),
        Rect::new(-5., 50., 10., 100.),
    ])
    .unwrap();
    assert_eq!(all, Rect::new(-5., 20., 45., 130.));
}

// --- edge paths -------------------------------------------------------------------------------

#[test]
fn a_link_leaves_to_the_right_and_arrives_from_the_left_with_horizontal_tangents() {
    for (a, b) in [
        (at(0., 0.), at(300., 120.)),
        (at(0., 100.), at(30., 100.)),
        (at(300., 0.), at(0., 90.)),
    ] {
        let curve = Curve::link(a, b);
        assert_eq!((curve.from, curve.to), (a, b));
        // The control points sit on the ends' rows, ahead of the source and behind the target.
        assert!(close(curve.c1.y, a.y) && curve.c1.x >= a.x + 40. - 0.001);
        assert!(close(curve.c2.y, b.y) && curve.c2.x <= b.x - 40. + 0.001);
        let flat = curve.flatten();
        assert_eq!((flat[0], *flat.last().unwrap()), (a, b));
    }
    // Far apart the reach is half the way across.
    let far = Curve::link(at(0., 0.), at(400., 50.));
    assert!(close(far.c1.x, 200.) && close(far.c2.x, 200.));
}

#[test]
fn a_link_across_and_down_bends_between_its_ends_and_away_from_the_straight_chord() {
    let curve = Curve::link(at(0., 0.), at(200., 100.));
    let middle = curve.at(0.5);
    assert!(close(middle.x, 100.) && close(middle.y, 50.));
    // A point on the chord a quarter of the way is off the curve.
    let flat = curve.flatten();
    let gap = |p: Point| {
        flat.windows(2)
            .map(|w| {
                let (d, e) = (w[1].x - w[0].x, w[1].y - w[0].y);
                let t = (((p.x - w[0].x) * d + (p.y - w[0].y) * e) / (d * d + e * e)).clamp(0., 1.);
                ((p.x - w[0].x - t * d).powi(2) + (p.y - w[0].y - t * e).powi(2)).sqrt()
            })
            .fold(f32::INFINITY, f32::min)
    };
    assert!(gap(at(50., 25.)) > 6.);
    assert!(gap(middle) < 0.01);
}

#[test]
fn flattening_stays_within_the_tolerance_of_the_curve() {
    let curve = Curve::link(at(0., 0.), at(500., 300.));
    let flat = curve.flatten();
    assert!(flat.len() > 4 && flat.len() <= 66, "{}", flat.len());
    // The middle of every piece is within the tolerance of the true curve (checked on a fine
    // sample of it).
    let fine: Vec<Point> = (0..=2000).map(|i| curve.at(i as f32 / 2000.)).collect();
    for w in flat.windows(2) {
        let mid = at((w[0].x + w[1].x) / 2., (w[0].y + w[1].y) / 2.);
        let gap = fine
            .iter()
            .map(|p| ((p.x - mid.x).powi(2) + (p.y - mid.y).powi(2)).sqrt())
            .fold(f32::INFINITY, f32::min);
        assert!(gap < 0.3, "{gap}");
    }
    // The middle of a curve is always one of the points.
    assert!(flat.iter().any(|p| same(*p, curve.at(0.5))));
}

#[test]
fn a_loop_dips_under_both_ends_and_its_lowest_point_is_half_way_between_them() {
    let curve = Curve::loop_back(at(500., 48.), at(100., 48.), false);
    assert_eq!((curve.from, curve.to), (at(500., 48.), at(100., 48.)));
    let low = curve.at(0.5);
    assert!(close(low.x, 300.));
    // Dips 18% of its width (72), within the limits.
    assert!(close(low.y, 48. + 72.), "{}", low.y);
    for p in curve.flatten() {
        assert!(p.y >= 48. - 0.001 && p.y <= low.y + 0.001, "{p:?}");
    }
    // A short loop still dips at least the minimum, from the lower end when they differ.
    let short = Curve::loop_back(at(150., 120.), at(100., 48.), false);
    assert!(close(short.at(0.5).y, 120. + 26.));
}

#[test]
fn the_arrowhead_follows_the_end_tangent_of_the_curve() {
    let curve = Curve::link(at(0., 0.), at(200., 100.));
    let [tip, a, b] = curve.arrow(5., 3.5).unwrap();
    assert!(same(tip, at(200., 100.)));
    // The curve arrives horizontally: the head's back corners are left of the tip, level.
    assert!(close(a.x, 195.) && close(b.x, 195.));
    assert!(close(a.y + b.y, 200.));
    // A loop comes back up into the card: the head points up.
    let up = Curve::loop_back(at(300., 48.), at(0., 48.), false)
        .arrow(5., 3.5)
        .unwrap();
    assert!(up[1].y > 48. && up[2].y > 48.);
}

#[test]
fn an_arrowhead_points_the_way_the_last_segment_goes() {
    let down = arrow_head(&[at(0., 0.), at(0., 50.)], 5., 3.5).unwrap();
    assert!(same(down[0], at(0., 50.)));
    assert!(same(down[1], at(-3.5, 45.)) || same(down[1], at(3.5, 45.)));
    assert!(close(down[1].y, 45.) && close(down[2].y, 45.));
    assert!(close(down[1].x, -down[2].x));
    let left = arrow_head(&[at(50., 10.), at(0., 10.)], 5., 3.5).unwrap();
    assert!(same(left[0], at(0., 10.)));
    assert!(close(left[1].x, 5.) && close(left[2].x, 5.));
    assert!(arrow_head(&[at(1., 1.)], 5., 3.5).is_none());
    assert!(arrow_head(&[at(1., 1.), at(1., 1.)], 5., 3.5).is_none());
}

#[test]
fn a_loop_above_mirrors_the_one_below() {
    let above = Curve::loop_back(at(500., 0.), at(100., 0.), true);
    let low = above.at(0.5);
    assert!(close(low.x, 300.) && close(low.y, -72.), "{low:?}");
    assert!(above.flatten().iter().all(|p| p.y <= 0.001));
    // It comes down into the card: the head points down.
    let head = above.arrow(5., 3.5).unwrap();
    assert!(head[1].y < 0. && head[2].y < 0.);
}
