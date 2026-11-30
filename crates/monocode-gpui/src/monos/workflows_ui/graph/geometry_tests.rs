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

fn rect(x: f32, y: f32) -> Rect {
    Rect::new(x, y, 200., 56.)
}

#[test]
fn a_curve_leaves_and_arrives_along_the_normal_of_each_side() {
    let (a, b) = (at(0., 0.), at(300., 120.));
    for (from_side, to_side) in [
        (Side::Right, Side::Left),
        (Side::Bottom, Side::Top),
        (Side::Top, Side::Bottom),
        (Side::Left, Side::Right),
    ] {
        let curve = Curve::between(a, from_side, b, to_side);
        assert_eq!((curve.from, curve.to), (a, b));
        let (n1, n2) = (from_side.normal(), to_side.normal());
        // The control points sit on the normal of their side, at the same reach.
        let reach = (curve.c1.x - a.x) * n1.0 + (curve.c1.y - a.y) * n1.1;
        assert!(reach > 35.9, "{reach}");
        assert!(close(curve.c1.x, a.x + n1.0 * reach) && close(curve.c1.y, a.y + n1.1 * reach));
        assert!(close(curve.c2.x, b.x + n2.0 * reach) && close(curve.c2.y, b.y + n2.1 * reach));
        let flat = curve.flatten();
        assert_eq!((flat[0], *flat.last().unwrap()), (a, b));
    }
}

#[test]
fn the_reach_of_a_curve_is_45_percent_of_the_distance_within_36_and_170() {
    let reach = |to: Point| Curve::between(at(0., 0.), Side::Right, to, Side::Left).c1.x;
    assert!(close(reach(at(100., 0.)), 45.));
    // Close ends still reach 36, far ones 170.
    assert!(close(reach(at(40., 0.)), 36.));
    assert!(close(reach(at(2000., 0.)), 170.));
}

#[test]
fn a_link_across_and_down_bends_between_its_ends_and_away_from_the_straight_chord() {
    let curve = Curve::between(at(0., 0.), Side::Right, at(200., 100.), Side::Left);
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
    let curve = Curve::between(at(0., 0.), Side::Right, at(500., 300.), Side::Left);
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
fn the_samples_of_a_curve_are_48_pieces_and_match_the_curve() {
    let curve = Curve::between(at(0., 0.), Side::Bottom, at(300., 200.), Side::Top);
    let points = curve.samples();
    assert_eq!(points.len(), 49);
    assert_eq!((points[0], points[48]), (curve.from, curve.to));
    for (i, p) in points.iter().enumerate() {
        assert!(same(*p, curve.at(i as f32 / 48.)), "{i}");
    }
}

#[test]
fn the_arrowhead_follows_the_end_tangent_of_the_curve() {
    let curve = Curve::between(at(0., 0.), Side::Right, at(200., 100.), Side::Left);
    let [tip, a, b] = curve.arrow(5., 3.5).unwrap();
    assert!(same(tip, at(200., 100.)));
    // The curve arrives horizontally: the head's back corners are left of the tip, level.
    assert!(close(a.x, 195.) && close(b.x, 195.));
    assert!(close(a.y + b.y, 200.));
    // Arriving on a bottom side the head points up, on a top side down.
    let up = Curve::between(at(300., 200.), Side::Bottom, at(0., 48.), Side::Bottom)
        .arrow(5., 3.5)
        .unwrap();
    assert!(up[1].y > 48. && up[2].y > 48.);
    let down = Curve::between(at(0., 0.), Side::Bottom, at(100., 200.), Side::Top)
        .arrow(5., 3.5)
        .unwrap();
    assert!(down[1].y < 200. && down[2].y < 200.);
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

// --- ports and facing -------------------------------------------------------------------------

#[test]
fn a_port_sits_on_its_side_at_the_share_along_it() {
    let r = Rect::new(100., 200., 80., 40.);
    assert_eq!(port(r, Side::Left, 0.5), at(100., 220.));
    assert_eq!(port(r, Side::Right, 0.25), at(180., 210.));
    assert_eq!(port(r, Side::Top, 0.5), at(140., 200.));
    assert_eq!(port(r, Side::Bottom, 1.), at(180., 240.));
}

#[test]
fn two_ports_face_each_other_when_the_other_end_is_not_behind_either() {
    assert!(faces(at(0., 0.), Side::Right, at(100., 0.), Side::Left));
    // The target behind the source's right side.
    assert!(!faces(at(0., 0.), Side::Right, at(-100., 0.), Side::Left));
    // Up to 8 px behind still counts.
    assert!(faces(at(0., 0.), Side::Right, at(-8., 0.), Side::Left));
    assert!(!faces(at(0., 0.), Side::Right, at(-9., 0.), Side::Left));
    // Bottom to top needs the target below.
    assert!(faces(at(0., 0.), Side::Bottom, at(10., 100.), Side::Top));
    assert!(!faces(at(0., 0.), Side::Bottom, at(10., -100.), Side::Top));
}

// --- crossings and the path helpers -----------------------------------------------------------

#[test]
fn a_path_crosses_a_card_when_a_sample_is_inside_it_grown_by_four() {
    let card = Rect::new(100., 100., 50., 50.);
    let row = |y: f32| -> Vec<Point> { (0..20).map(|i| at(i as f32 * 20., y)).collect() };
    assert_eq!(crossing_count(&row(120.), &[card]), 1);
    // 3 px above the card is inside the 4 px margin, 5 px is clear.
    assert_eq!(crossing_count(&row(97.), &[card]), 1);
    assert_eq!(crossing_count(&row(95.), &[card]), 0);
    // Two cards on the path count twice; a card the path misses counts nothing.
    let other = Rect::new(250., 100., 20., 50.);
    assert_eq!(crossing_count(&row(120.), &[card, other]), 2);
    assert_eq!(crossing_count(&row(300.), &[card, other]), 0);
    // The first and last three samples sit at the ends' own cards and are not tested.
    let inside = at(110., 120.);
    let ends = [
        inside,
        inside,
        inside,
        at(0., 0.),
        at(1., 1.),
        at(2., 2.),
        inside,
        inside,
        inside,
    ];
    assert_eq!(crossing_count(&ends, &[card]), 0);
}

#[test]
fn a_point_along_a_path_is_measured_by_length() {
    let path = [at(0., 0.), at(100., 0.), at(100., 100.)];
    assert!(close(path_length(&path), 200.));
    assert!(same(point_along(&path, 0.).unwrap(), at(0., 0.)));
    assert!(same(point_along(&path, 0.2).unwrap(), at(40., 0.)));
    assert!(same(point_along(&path, 0.75).unwrap(), at(100., 50.)));
    assert!(same(point_along(&path, 1.).unwrap(), at(100., 100.)));
    assert!(point_along(&[], 0.5).is_none());
}

// --- the router -------------------------------------------------------------------------------

fn link(from: Rect, to: Rect, obstacles: Vec<Rect>) -> LinkSpec {
    LinkSpec {
        from,
        to,
        from_key: 0,
        to_key: 1,
        is_loop: false,
        u_room: f32::INFINITY,
        from_at: None,
        obstacles,
    }
}

#[test]
fn a_plain_left_to_right_row_routes_right_to_left_and_level() {
    let routes = route_links(&[link(rect(0., 0.), rect(400., 0.), vec![])]);
    let r = &routes[0];
    assert_eq!((r.from_side, r.to_side), (Side::Right, Side::Left));
    assert_eq!((r.from_at, r.to_at), (0.5, 0.5));
    assert!(!r.crossed);
    assert_eq!(r.curve.from, at(200., 28.));
    assert_eq!(r.curve.to, at(400., 28.));
}

#[test]
fn the_sides_follow_where_the_target_is_right_left_above_or_below() {
    let source = rect(500., 500.);
    let cases = [
        (rect(900., 500.), (Side::Right, Side::Left)),
        (rect(100., 500.), (Side::Left, Side::Right)),
        (rect(500., 100.), (Side::Top, Side::Bottom)),
        (rect(500., 900.), (Side::Bottom, Side::Top)),
    ];
    for (target, sides) in cases {
        let r = &route_links(&[link(source, target, vec![])])[0];
        assert_eq!((r.from_side, r.to_side), sides, "{target:?}");
    }
}

#[test]
fn a_pair_that_crosses_no_card_is_chosen_over_a_shorter_one_that_does() {
    // A card sits right between the two on a row: going over or under it costs less than 3000.
    let (a, b) = (rect(0., 0.), rect(800., 0.));
    let wall = Rect::new(380., -40., 60., 140.);
    let r = &route_links(&[link(a, b, vec![wall])])[0];
    assert!(!r.crossed);
    assert_ne!((r.from_side, r.to_side), (Side::Right, Side::Left));
    assert_eq!(crossing_count(&r.curve.samples(), &[wall]), 0);
}

#[test]
fn a_link_whose_every_candidate_crosses_a_card_carries_the_flag() {
    // A wall as tall as the world between the two: nothing gets round it.
    let (a, b) = (rect(0., 0.), rect(800., 0.));
    let walls = vec![Rect::new(380., -20000., 60., 40000.)];
    let r = &route_links(&[link(a, b, walls.clone())])[0];
    assert!(r.crossed);
    // It still gets a route: the shortest, the plain right to left one.
    assert_eq!((r.from_side, r.to_side), (Side::Right, Side::Left));
    assert!(crossing_count(&r.curve.samples(), &walls) > 0);
}

#[test]
fn links_that_share_a_side_spread_over_it_in_the_order_of_their_other_ends() {
    let source = rect(0., 300.);
    // Three targets to the right at different heights, listed out of order.
    let targets = [rect(500., 600.), rect(500., 0.), rect(500., 300.)];
    let links: Vec<LinkSpec> = targets
        .iter()
        .enumerate()
        .map(|(i, t)| LinkSpec {
            to_key: i + 1,
            ..link(source, *t, vec![])
        })
        .collect();
    let routes = route_links(&links);
    assert!(routes.iter().all(|r| r.from_side == Side::Right));
    // The highest target first (22%), the middle one at 50%, the lowest at 78%.
    assert!(close(routes[1].from_at, 0.22), "{}", routes[1].from_at);
    assert!(close(routes[2].from_at, 0.5));
    assert!(close(routes[0].from_at, 0.78));
    // A lone link on a side sits in the middle.
    for r in &routes {
        assert_eq!(r.to_at, 0.5);
    }
    assert!(close(routes[1].curve.from.y, 300. + 56. * 0.22));
}

#[test]
fn a_loop_avoids_the_side_its_forward_link_uses() {
    let (a, b) = (rect(0., 0.), rect(400., 0.));
    let forward = link(a, b, vec![]);
    let back = LinkSpec {
        from: b,
        to: a,
        from_key: 1,
        to_key: 0,
        is_loop: true,
        u_room: f32::INFINITY,
        from_at: None,
        obstacles: vec![],
    };
    let routes = route_links(&[forward, back]);
    assert_eq!(
        (routes[0].from_side, routes[0].to_side),
        (Side::Right, Side::Left)
    );
    // The forward link leaves a's right and enters b's left, so the loop uses neither b's left
    // (its own start) nor a's right (its end): it goes under the cards instead.
    let l = &routes[1];
    assert_ne!(l.from_side, Side::Left);
    assert_ne!(l.to_side, Side::Right);
    assert_eq!((l.from_side, l.to_side), (Side::Bottom, Side::Bottom));
}

#[test]
fn forward_links_are_placed_before_loops_so_a_loop_cannot_take_their_side() {
    // The loop is listed first but the forward link still gets the plain right to left.
    let (a, b) = (rect(0., 0.), rect(400., 0.));
    let back = LinkSpec {
        from: b,
        to: a,
        from_key: 1,
        to_key: 0,
        is_loop: true,
        u_room: f32::INFINITY,
        from_at: None,
        obstacles: vec![],
    };
    let routes = route_links(&[back, link(a, b, vec![])]);
    assert_eq!(
        (routes[1].from_side, routes[1].to_side),
        (Side::Right, Side::Left)
    );
}

#[test]
fn a_busy_side_costs_so_more_links_take_another_one() {
    // Many links from one card to targets just ahead: the 60 per extra link on the right side
    // sends some of them to another side where that is only a little longer.
    let source = rect(0., 300.);
    let links: Vec<LinkSpec> = (1..=6)
        .map(|i| LinkSpec {
            to_key: i,
            ..link(source, rect(300., 400.), vec![])
        })
        .collect();
    let routes = route_links(&links);
    let on_right = routes.iter().filter(|r| r.from_side == Side::Right).count();
    assert!(on_right < 6, "{on_right}");
}

#[test]
fn the_wire_of_a_connection_goes_to_the_facing_side_of_the_card_under_the_pointer() {
    let handle = at(200., 28.);
    let ahead = preview_curve(
        handle,
        Side::Right,
        rect(0., 0.),
        Some(rect(500., 0.)),
        at(0., 0.),
    );
    assert_eq!(ahead.from, handle);
    assert_eq!(ahead.to, at(500., 28.));
    // A card above the handle is entered from below.
    let up = Rect::new(150., -300., 200., 56.);
    let above = preview_curve(handle, Side::Right, rect(0., 0.), Some(up), at(0., 0.));
    assert!(close(above.to.y, up.bottom()), "{:?}", above.to);
    // With no card the wire ends at the pointer.
    let loose = preview_curve(handle, Side::Right, rect(0., 0.), None, at(600., 400.));
    assert_eq!(loose.to, at(600., 400.));
}

#[test]
fn the_wire_to_a_card_behind_the_handle_goes_round_the_source_and_not_through_it() {
    let source = rect(400., 0.);
    let handle = at(600., 28.);
    // The card is to the left of the handle, behind the source.
    let wire = preview_curve(handle, Side::Right, source, Some(rect(0., 0.)), at(0., 0.));
    let inside = wire.samples().into_iter().any(|p| {
        p.x > source.x + 1.
            && p.x < source.right() - 1.
            && p.y > source.y + 1.
            && p.y < source.bottom() - 1.
    });
    assert!(!inside, "the wire runs through the source: {wire:?}");
}

/// Whether two polylines cross (a proper crossing of one piece of each).
fn polylines_cross(a: &[Point], b: &[Point]) -> bool {
    let side = |p: Point, q: Point, r: Point| (q.x - p.x) * (r.y - p.y) - (q.y - p.y) * (r.x - p.x);
    a.windows(2).any(|s| {
        b.windows(2).any(|t| {
            let (d1, d2) = (side(s[0], s[1], t[0]), side(s[0], s[1], t[1]));
            let (d3, d4) = (side(t[0], t[1], s[0]), side(t[0], t[1], s[1]));
            d1 * d2 < 0. && d3 * d4 < 0.
        })
    })
}

fn u_link(from: Rect, to: Rect, from_key: usize, to_key: usize) -> LinkSpec {
    LinkSpec {
        from,
        to,
        from_key,
        to_key,
        is_loop: true,
        u_room: 56.,
        from_at: None,
        obstacles: vec![],
    }
}

#[test]
fn two_nested_u_links_into_one_card_nest_and_do_not_cross() {
    // Loops from two cards (near and far) back to the first, each with its forward link: both
    // loops go round under the cards.
    let (a, near, far) = (rect(0., 0.), rect(300., 0.), rect(600., 0.));
    let routes = route_links(&[
        link(a, near, vec![]),
        LinkSpec {
            to_key: 2,
            ..link(a, far, vec![])
        },
        u_link(near, a, 1, 0),
        u_link(far, a, 2, 0),
    ]);
    for r in &routes[2..] {
        assert_eq!((r.from_side, r.to_side), (Side::Bottom, Side::Bottom));
    }
    // The far one enters further left (outside the near one).
    assert!(routes[3].to_at < routes[2].to_at);
    let (inner, outer) = (routes[2].curve.samples(), routes[3].curve.samples());
    assert!(!polylines_cross(&inner, &outer));
}

#[test]
fn two_loops_with_the_same_ends_do_not_cross() {
    let (a, b) = (rect(0., 0.), rect(400., 0.));
    for second in [u_link(b, a, 1, 0), u_link(a, b, 0, 1)] {
        let routes = route_links(&[link(a, b, vec![]), u_link(b, a, 1, 0), second]);
        let polys: Vec<Vec<Point>> = routes.iter().map(|r| r.curve.samples()).collect();
        assert!(!polylines_cross(&polys[1], &polys[2]));
        assert_ne!(routes[1].curve, routes[2].curve);
    }
}

#[test]
fn a_u_dips_no_further_than_the_room_the_layout_leaves() {
    // Far apart, a U would dip 0.75 * 170; the room caps it.
    let (a, b) = (rect(0., 0.), rect(1200., 0.));
    let r = &route_links(&[link(a, b, vec![]), u_link(b, a, 1, 0)])[1];
    let lowest = r
        .curve
        .samples()
        .iter()
        .map(|p| p.y)
        .fold(f32::MIN, f32::max);
    assert!(lowest - a.bottom() <= 56. + 0.01, "{}", lowest - a.bottom());
    assert!(lowest - a.bottom() > 30.);
}
