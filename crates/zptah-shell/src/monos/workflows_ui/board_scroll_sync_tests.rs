//! The board canvas must draw cards, frames, lines and labels through one view, whatever the
//! gesture that moved it and whether or not the canvas was ever clicked.
use super::board_tests::{on_board, open_board, ticket};
use super::tests::settle;
use crate::monos::tests::setup;
use gpui::{
    AppContext, Bounds, PinchEvent, Pixels, ScrollDelta, ScrollWheelEvent, TestAppContext,
    VisualTestContext, point, px,
};
use serde_json::json;

fn draw(visual: &mut VisualTestContext) {
    visual.run_until_parked();
    visual.update(|_, _| {});
    visual.run_until_parked();
}

fn wheel(visual: &mut VisualTestContext, at: gpui::Point<Pixels>, dx: f32, dy: f32) {
    visual.simulate_event(ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
        ..Default::default()
    });
    draw(visual);
}

/// Where each drawn thing is, in the window.
struct Drawn {
    canvas: Bounds<Pixels>,
    cards: Vec<(String, Bounds<Pixels>)>,
    labels: Vec<(String, Bounds<Pixels>)>,
    view: View,
}

#[derive(Clone, Copy, Debug)]
struct View {
    x: f32,
    y: f32,
    zoom: f32,
}

fn drawn(s: &crate::monos::tests::Setup, visual: &mut VisualTestContext) -> Drawn {
    draw(visual);
    let canvas = on_board(s, visual, |b| b.canvas.clone());
    let (view, ids, labels) = canvas.read_with(visual, |c, _| {
        let scene = c.scene();
        (
            {
                let v = c.view();
                View {
                    x: v.x,
                    y: v.y,
                    zoom: v.zoom,
                }
            },
            scene
                .nodes
                .iter()
                .map(|n| n.flow.id.clone())
                .collect::<Vec<_>>(),
            scene
                .edges
                .iter()
                .filter_map(|e| {
                    e.label.as_ref().map(|l| {
                        let kind = if l.branch { "branch" } else { "loop" };
                        format!("wf-{kind}-label-{}", e.id)
                    })
                })
                .collect::<Vec<_>>(),
        )
    });
    Drawn {
        canvas: visual.debug_bounds("wf-graph").expect("the canvas"),
        cards: ids
            .into_iter()
            .filter_map(|id| {
                let b = visual.debug_bounds(Box::leak(format!("wf-node-{id}").into_boxed_str()))?;
                Some((id, b))
            })
            .collect(),
        labels: labels
            .into_iter()
            .filter_map(|l| {
                let b = visual.debug_bounds(Box::leak(l.clone().into_boxed_str()))?;
                Some((l, b))
            })
            .collect(),
        view,
    }
}

fn near(a: Pixels, b: Pixels) -> bool {
    (a.as_f32() - b.as_f32()).abs() < 0.51
}

/// Every card sits where the scene says through the view the canvas holds now, and the
/// labels (and so the lines they sit on) moved with it.
fn assert_in_sync(before: &Drawn, after: &Drawn, what: &str) {
    assert_eq!(before.canvas, after.canvas, "{what}: the board area moved");
    assert!(!after.cards.is_empty(), "{what}: cards are drawn");
    assert!(!after.labels.is_empty(), "{what}: labels are drawn");
    let z = after.view.zoom / before.view.zoom;
    for (id, now) in &after.cards {
        let old = &before.cards.iter().find(|(i, _)| i == id).unwrap().1;
        // Through a pan the card keeps its size; the move of its top left is the view's.
        let want = |o: Pixels, ox: f32, nx: f32| px((o.as_f32() - ox) * z + nx);
        assert!(
            near(
                now.origin.x,
                want(
                    old.origin.x,
                    before.canvas.origin.x.as_f32() + before.view.x,
                    after.canvas.origin.x.as_f32() + after.view.x
                )
            ) && near(
                now.origin.y,
                want(
                    old.origin.y,
                    before.canvas.origin.y.as_f32() + before.view.y,
                    after.canvas.origin.y.as_f32() + after.view.y
                )
            ),
            "{what}: card {id} is at {:?}, view says it moved from {:?} (view {:?} -> {:?})",
            now.origin,
            old.origin,
            before.view,
            after.view
        );
    }
    for (id, now) in &after.labels {
        let old = &before.labels.iter().find(|(i, _)| i == id).unwrap().1;
        let want = |o: Pixels, ox: f32, nx: f32| px((o.as_f32() - ox) * z + nx);
        assert!(
            near(
                now.origin.x,
                want(
                    old.origin.x,
                    before.canvas.origin.x.as_f32() + before.view.x,
                    after.canvas.origin.x.as_f32() + after.view.x
                )
            ) && near(
                now.origin.y,
                want(
                    old.origin.y,
                    before.canvas.origin.y.as_f32() + before.view.y,
                    after.canvas.origin.y.as_f32() + after.view.y
                )
            ),
            "{what}: label {id} is at {:?}, view says it moved from {:?}",
            now.origin,
            old.origin
        );
    }
}

#[gpui::test]
fn a_wheel_pan_before_any_click_moves_cards_and_lines_together(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    settle(&s, visual);
    let before = drawn(&s, visual);
    let at = before.canvas.center();
    for (dx, dy) in [(13., 7.), (-40., 22.), (5., -31.), (60., 0.)] {
        wheel(visual, at, dx, dy);
    }
    let after = drawn(&s, visual);
    assert!(
        (after.view.x - before.view.x - 38.).abs() < 0.01
            && (after.view.y - before.view.y + 2.).abs() < 0.01,
        "the view moved by the wheel: {:?} -> {:?}",
        before.view,
        after.view
    );
    assert_in_sync(&before, &after, "wheel pan");
}

fn wheel_nodraw(visual: &mut VisualTestContext, at: gpui::Point<Pixels>, dx: f32, dy: f32) {
    visual.simulate_event(ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
        ..Default::default()
    });
}

#[gpui::test]
fn several_wheel_events_per_frame_over_a_card_keep_sync(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    settle(&s, visual);
    let before = drawn(&s, visual);
    let card = before.cards.iter().find(|(i, _)| i == "fetch").unwrap().1;
    for at in [card.center(), before.canvas.center()] {
        visual.simulate_mouse_move(at, None, gpui::Modifiers::default());
        let was = drawn(&s, visual);
        for _ in 0..3 {
            for (dx, dy) in [(13., 7.), (-40., 22.), (5., -31.)] {
                wheel_nodraw(visual, at, dx, dy);
            }
            draw(visual);
        }
        let after = drawn(&s, visual);
        assert_in_sync(&was, &after, "burst");
    }
}

#[gpui::test]
fn a_pan_with_the_inspector_open_and_the_pointer_moved_keeps_sync(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    settle(&s, visual);
    super::board_tests::do_with(&s, visual, |m, cx| {
        m.board_view(Some(super::board::InspectorView::Node("review".into())), cx)
    });
    settle(&s, visual);
    let first = drawn(&s, visual);
    let card = first.cards.iter().find(|(i, _)| i == "start").unwrap().1;
    visual.simulate_mouse_move(card.center(), None, gpui::Modifiers::default());
    draw(visual);
    let before = drawn(&s, visual);
    for (dx, dy) in [(-25., 10.), (-25., 10.), (-25., 10.), (90., -30.)] {
        wheel(visual, card.center(), dx, dy);
    }
    let after = drawn(&s, visual);
    assert_in_sync(&before, &after, "pan with inspector");
}

#[gpui::test]
fn a_pan_after_a_frame_that_reused_the_layers_keeps_sync(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    settle(&s, visual);
    // Frames that draw the page again but leave the cached layers as they are.
    for _ in 0..3 {
        s.manager.update(visual, |_, cx| cx.notify());
        draw(visual);
    }
    let before = drawn(&s, visual);
    let at = before.canvas.center();
    for (dx, dy) in [(13., 7.), (-40., 22.), (5., -31.), (60., 0.)] {
        wheel(visual, at, dx, dy);
    }
    let after = drawn(&s, visual);
    assert_in_sync(&before, &after, "pan after reuse");
}

#[gpui::test]
fn events_between_two_frames_keep_sync(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    settle(&s, visual);
    let before = drawn(&s, visual);
    let at = before.canvas.center();
    for _ in 0..3 {
        visual.update(|window, cx| {
            for (dx, dy) in [(13., 7.), (-40., 22.), (5., -31.), (60., 0.)] {
                window.dispatch_event(
                    gpui::PlatformInput::ScrollWheel(ScrollWheelEvent {
                        position: at,
                        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
                        ..Default::default()
                    }),
                    cx,
                );
            }
        });
        draw(visual);
    }
    let after = drawn(&s, visual);
    assert_in_sync(&before, &after, "batched events");
}

/// The board opened as the app opens it: frames only, with no `refresh` (which draws every
/// cached view again and would hide a layer that was never invalidated).
fn open_board_like_the_app(
    cx: &mut TestAppContext,
) -> (crate::monos::tests::Setup, VisualTestContext) {
    use super::tests::{open_tab, put};
    let s = setup(cx);
    let w = ticket(json!({}));
    put(&s, vec![w.clone()]);
    open_tab(&s, cx);
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    s.manager.update(&mut visual, |m, cx| {
        m.open_workflow_route(super::WfRoute::Board(w.id.clone()), cx)
    });
    for _ in 0..6 {
        draw(&mut visual);
        s.manager.update(&mut visual, |_, cx| cx.notify());
    }
    draw(&mut visual);
    (s, visual)
}

#[gpui::test]
fn a_wheel_pan_on_the_board_as_the_app_opens_it_keeps_cards_lines_and_labels_together(
    cx: &mut TestAppContext,
) {
    let (s, mut visual) = open_board_like_the_app(cx);
    let visual = &mut visual;
    let canvas = on_board(&s, visual, |b| b.canvas.clone());
    assert_cards_follow_view(&canvas, visual, "before the wheel");
    let before = drawn(&s, visual);
    let at = before.canvas.center();
    for (dx, dy) in [(13., 7.), (-40., 22.), (5., -31.), (60., 0.)] {
        wheel(visual, at, dx, dy);
    }
    assert_cards_follow_view(&canvas, visual, "after the wheel");
    let after = drawn(&s, visual);
    assert_in_sync(&before, &after, "wheel pan, no click");
}

/// A bare canvas in a window of its own: the layers are made by the first frame that can draw
/// them and no later frame draws them again before the wheel turns.
struct Host {
    canvas: gpui::Entity<super::graph::GraphCanvas>,
}

impl gpui::Render for Host {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{IntoElement, ParentElement, Styled, div};
        div()
            .relative()
            .w(px(900.))
            .h(px(600.))
            .child(self.canvas.clone())
            .into_element()
    }
}

#[gpui::test]
fn a_pan_on_a_canvas_whose_layers_were_made_by_the_first_frame_keeps_sync(cx: &mut TestAppContext) {
    use monocode_core::mono::workflows::board_model::to_flow;
    let flow = to_flow(&ticket(json!({})));
    let scene = super::graph::Scene::build(&flow.nodes, &flow.edges, Vec::new(), "k".into());
    let (host, visual) = cx.add_window_view(|_, cx| {
        let canvas = cx.new(|_| super::graph::GraphCanvas::new(0x6366f1));
        canvas.update(cx, |c, cx| c.set_scene(scene, cx));
        Host { canvas }
    });
    let canvas = host.read_with(visual, |h, _| h.canvas.clone());
    draw(visual);
    // Frames that draw the host again and nothing in the canvas that changed.
    for _ in 0..3 {
        host.update(visual, |_, cx| cx.notify());
        draw(visual);
    }
    let snapshot = |visual: &mut VisualTestContext| {
        let canvas_bounds = visual.debug_bounds("wf-graph").expect("the canvas");
        let ids = canvas.read_with(visual, |c, _| {
            c.scene()
                .nodes
                .iter()
                .map(|n| n.flow.id.clone())
                .collect::<Vec<_>>()
        });
        let cards = ids
            .into_iter()
            .filter_map(|id| {
                let b = visual.debug_bounds(Box::leak(format!("wf-node-{id}").into_boxed_str()))?;
                Some((id, b))
            })
            .collect::<Vec<_>>();
        (canvas_bounds, cards)
    };
    let (area, before) = snapshot(visual);
    assert!(!before.is_empty());
    wheel(visual, area.center(), 40., 25.);
    let (_, after) = snapshot(visual);
    for (id, was) in &before {
        let now = &after.iter().find(|(i, _)| i == id).unwrap().1;
        assert!(
            near(now.origin.x, was.origin.x + px(40.))
                && near(now.origin.y, was.origin.y + px(25.)),
            "card {id} was at {:?} and is at {:?} after a pan of (40, 25)",
            was.origin,
            now.origin
        );
    }
}

/// Every line starts on the card it leaves and ends on a card, as drawn: the ends are placed
/// through the view and the origin of the canvas and must sit within the handle reach (14 px) of the drawn
/// card bounds (an arrowhead tip is the last point of the line).
fn assert_edges_meet_cards(
    canvas: &gpui::Entity<super::graph::GraphCanvas>,
    visual: &mut VisualTestContext,
    what: &str,
) {
    draw(visual);
    let area = visual.debug_bounds("wf-graph").expect("the canvas");
    let (view, edges, ids) = canvas.read_with(visual, |c, _| {
        let v = c.view();
        (
            (v.x, v.y, v.zoom),
            c.scene()
                .edges
                .iter()
                .map(|e| {
                    (
                        e.id.clone(),
                        e.source.clone(),
                        e.poly.first().copied(),
                        e.poly.last().copied(),
                        e.arrow.map(|a| a[0]),
                    )
                })
                .collect::<Vec<_>>(),
            c.scene()
                .nodes
                .iter()
                .map(|n| n.flow.id.clone())
                .collect::<Vec<_>>(),
        )
    });
    assert!(!edges.is_empty(), "{what}: the scene has lines");
    // Every test draws the `ticket` workflow: its edges say where each line must end.
    let targets: std::collections::HashMap<String, String> =
        monocode_core::mono::workflows::board_model::to_flow(&ticket(json!({})))
            .edges
            .into_iter()
            .map(|e| (e.id, e.target))
            .collect();
    let cards: Vec<(String, Bounds<Pixels>)> = ids
        .into_iter()
        .map(|id| {
            let b = visual
                .debug_bounds(Box::leak(format!("wf-node-{id}").into_boxed_str()))
                .unwrap_or_else(|| panic!("{what}: card {id} is not drawn"));
            (id, b)
        })
        .collect();
    let screen = |p: monocode_core::mono::workflows::board_model::Point| {
        point(
            px(area.origin.x.as_f32() + p.x * view.2 + view.0),
            px(area.origin.y.as_f32() + p.y * view.2 + view.1),
        )
    };
    let near = |b: &Bounds<Pixels>, at: gpui::Point<Pixels>| {
        let slop = px(14.);
        at.x >= b.left() - slop
            && at.x <= b.right() + slop
            && at.y >= b.top() - slop
            && at.y <= b.bottom() + slop
    };
    for (id, source, first, last, tip) in edges {
        let (first, last) = (first.unwrap(), last.unwrap());
        let from = &cards.iter().find(|(i, _)| *i == source).unwrap().1;
        assert!(
            near(from, screen(first)),
            "{what}: line {id} starts at {:?}, away from its card {source} drawn at {from:?}",
            screen(first)
        );
        let target = targets
            .get(&id)
            .unwrap_or_else(|| panic!("{what}: line {id} is not an edge of the flow"));
        let to = &cards
            .iter()
            .find(|(i, _)| i == target)
            .unwrap_or_else(|| panic!("{what}: target card {target} of line {id} is not drawn"))
            .1;
        for (name, end) in [("ends", Some(last)), ("arrow tip", tip)] {
            let Some(end) = end else { continue };
            assert!(
                near(to, screen(end)),
                "{what}: line {id} {name} at {:?}, away from its target card {target} drawn at {to:?}",
                screen(end)
            );
        }
    }
}

/// Every card is drawn where the view the canvas holds now puts it.
fn assert_cards_follow_view(
    canvas: &gpui::Entity<super::graph::GraphCanvas>,
    visual: &mut VisualTestContext,
    what: &str,
) {
    draw(visual);
    let area = visual.debug_bounds("wf-graph").expect("the canvas");
    let (view, rects) = canvas.read_with(visual, |c, _| {
        let v = c.view();
        (
            (v.x, v.y, v.zoom),
            c.scene()
                .nodes
                .iter()
                .map(|n| (n.flow.id.clone(), n.rect.x, n.rect.y, n.rect.w))
                .collect::<Vec<_>>(),
        )
    });
    assert!(!rects.is_empty());
    for (id, x, y, w) in rects {
        let drawn = visual
            .debug_bounds(Box::leak(format!("wf-node-{id}").into_boxed_str()))
            .unwrap_or_else(|| panic!("{what}: card {id} of the scene is not drawn"));
        let want = (
            area.origin.x.as_f32() + x * view.2 + view.0,
            area.origin.y.as_f32() + y * view.2 + view.1,
            w * view.2,
        );
        let got = (
            drawn.origin.x.as_f32(),
            drawn.origin.y.as_f32(),
            drawn.size.width.as_f32(),
        );
        assert!(
            (got.0 - want.0).abs() < 1.
                && (got.1 - want.1).abs() < 1.
                && (got.2 - want.2).abs() < 1.,
            "{what}: card {id} is drawn at {got:?} (x, y, width), the view {view:?} puts it at {want:?}"
        );
    }
    assert_edges_meet_cards(canvas, visual, what);
}

fn gestures_keep_cards_with_the_view(cx: &mut TestAppContext, editable: bool) {
    use monocode_core::mono::workflows::board_model::to_flow;
    let flow = to_flow(&ticket(json!({})));
    let scene = super::graph::Scene::build(&flow.nodes, &flow.edges, Vec::new(), "k".into());
    let (host, visual) = cx.add_window_view(|_, cx| {
        let canvas = cx.new(|_| super::graph::GraphCanvas::new(0x6366f1));
        canvas.update(cx, |c, cx| {
            if editable {
                c.set_editable(std::rc::Rc::new(|_, _, _| false));
            }
            c.set_scene(scene, cx);
        });
        Host { canvas }
    });
    let canvas = host.read_with(visual, |h, _| h.canvas.clone());
    draw(visual);
    for _ in 0..3 {
        host.update(visual, |_, cx| cx.notify());
        draw(visual);
    }
    assert_cards_follow_view(&canvas, visual, "after the first frames");
    let at = visual.debug_bounds("wf-graph").unwrap().center();
    wheel(visual, at, -30., 12.);
    assert_cards_follow_view(&canvas, visual, "wheel pan");
    // Ctrl and the wheel zoom about the pointer.
    visual.simulate_event(ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(-20.))),
        modifiers: gpui::Modifiers::control(),
        ..Default::default()
    });
    assert_cards_follow_view(&canvas, visual, "ctrl wheel zoom");
    visual.simulate_event(PinchEvent {
        position: at,
        delta: 0.2,
        modifiers: gpui::Modifiers::default(),
        phase: gpui::TouchPhase::Moved,
    });
    assert_cards_follow_view(&canvas, visual, "pinch");
    let zoom = |visual: &mut VisualTestContext| canvas.read_with(visual, |c, _| c.view().zoom);
    let before = zoom(visual);
    super::tests::click(visual, "wf-zoom-in");
    assert!(zoom(visual) > before);
    assert_cards_follow_view(&canvas, visual, "zoom in");
    super::tests::click(visual, "wf-zoom-out");
    assert_cards_follow_view(&canvas, visual, "zoom out");
    wheel(visual, at, 55., -40.);
    super::tests::click(visual, "wf-fit");
    assert_cards_follow_view(&canvas, visual, "fit");
    wheel(visual, at, 55., -40.);
    assert_cards_follow_view(&canvas, visual, "pan after fit");
}

#[gpui::test]
fn the_board_canvas_keeps_cards_with_the_view_through_every_gesture(cx: &mut TestAppContext) {
    gestures_keep_cards_with_the_view(cx, true);
}

#[gpui::test]
fn the_read_only_run_canvas_keeps_cards_with_the_view_through_every_gesture(
    cx: &mut TestAppContext,
) {
    gestures_keep_cards_with_the_view(cx, false);
}
