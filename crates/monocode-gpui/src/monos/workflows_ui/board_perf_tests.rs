//! How the board behaves under a pointer: the cost of a card drag, a canvas pan and an inspector
//! scroll, and what those gestures must NOT do (validate the whole workflow, build the whole scene
//! again, rebuild the inspector, write files). The timing test is `#[ignore]` (timing must not gate
//! CI); the counter tests run everywhere.
use super::board::InspectorView;
use super::board_tests::{do_with, on_board, open_board};
use super::perf_counters::{Counter, get, reset};
use super::tests::{build, settle};
use crate::monos::tests::{Setup, setup};
use gpui::{
    Modifiers, MouseButton, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext,
    point, px,
};
use monocode_core::mono::workflows::model::Workflow;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// A trigger and `steps` sessions and commands in a grid, chained by edges.
fn wide(steps: usize) -> Workflow {
    let mut nodes = vec![json!({"id": "start", "type": "manual", "ui": {"x": 16, "y": 40}})];
    let mut edges: Vec<Value> = Vec::new();
    for i in 0..steps {
        let (col, row) = ((i % 4) as f64, (i / 4) as f64);
        let id = format!("s{i}");
        let at = json!({"x": 300. + col * 270., "y": row * 90.});
        nodes.push(if i % 2 == 0 {
            json!({"id": id, "type": "session", "title": format!("Step {i}"),
                "project": "{{inputs.project}}", "model": "claude:sonnet-5",
                "checkout": "root", "prompt": "Do step {{start.trigger}} carefully.", "ui": at,
                "output": {"result": {"type": "string"}}})
        } else {
            json!({"id": id, "type": "command", "title": format!("Run {i}"),
                "project": "{{inputs.project}}", "command": "true", "ui": at})
        });
        let from = if i == 0 {
            "start".to_string()
        } else {
            format!("s{}", i - 1)
        };
        edges.push(json!({"from": from, "to": id}));
    }
    build(
        json!({
            "inputs": {"project": {"type": "project"}},
            "inputValues": {"project": "/work/api"},
            "ui": {"direction": "lr"},
        }),
        Value::Array(nodes),
        Value::Array(edges),
    )
}

fn open_wide(cx: &mut TestAppContext) -> (Setup, VisualTestContext) {
    let s = setup(cx);
    let visual = open_board(&s, &wide(24), cx);
    (s, visual)
}

/// Lets what a gesture marked dirty draw, as the window does before the next frame.
fn frame(visual: &mut VisualTestContext) {
    visual.run_until_parked();
    visual.update(|_, _| {});
}

fn position_of(s: &Setup, visual: &mut VisualTestContext, id: &str) -> (f32, f32) {
    on_board(s, visual, |b| {
        let n = b.flow.nodes.iter().find(|n| n.id == id).unwrap();
        (n.position.x, n.position.y)
    })
}

fn scroll(visual: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, dx: f32, dy: f32) {
    visual.simulate_event(ScrollWheelEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(dx), px(dy))),
        ..Default::default()
    });
    frame(visual);
}

/// Presses on the card drawn at `selector`, returns where.
fn press(visual: &mut VisualTestContext, selector: &'static str) -> gpui::Point<gpui::Pixels> {
    frame(visual);
    let start = visual
        .debug_bounds(selector)
        .expect("the card is drawn")
        .center();
    visual.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    frame(visual);
    start
}

fn drag_to(visual: &mut VisualTestContext, start: gpui::Point<gpui::Pixels>, step: usize) {
    // A triangle wave, so the card stays inside the window however many moves there are.
    let phase = (step % 40) as f32;
    let off = if phase < 20. { phase } else { 40. - phase };
    visual.simulate_mouse_move(
        start + point(px(off * 2.), px(off)),
        MouseButton::Left,
        Modifiers::default(),
    );
    frame(visual);
}

struct Stats {
    mean: f64,
    p95: f64,
    max: f64,
}

fn stats(mut samples: Vec<Duration>) -> Stats {
    samples.sort();
    let ms = |d: &Duration| d.as_secs_f64() * 1000.;
    Stats {
        mean: samples.iter().map(ms).sum::<f64>() / samples.len() as f64,
        p95: ms(&samples[(samples.len() * 95 / 100).min(samples.len() - 1)]),
        max: ms(samples.last().unwrap()),
    }
}

fn report(name: &str, samples: Vec<Duration>) {
    let n = samples.len();
    let s = stats(samples);
    // What GPUI's own frame counters saw while the gestures ran (see `gpui::frame_stats`).
    let f = gpui::frame_stats::take();
    eprintln!(
        "PERF {name}: n={n} mean={:.3} ms p95={:.3} ms max={:.3} ms | frames={} draw_total={:.1} ms \
         max_draw={:.3} ms views_rendered={} views_reused={} by={:?}",
        s.mean,
        s.p95,
        s.max,
        f.frames,
        f.draw_time.as_secs_f64() * 1000.,
        f.max_draw.as_secs_f64() * 1000.,
        f.views_rendered,
        f.views_reused,
        f.origins
    );
}

/// Opens the inspector of a session so its long form is what the scroll moves.
fn open_inspector(s: &Setup, visual: &mut VisualTestContext) {
    do_with(s, visual, |m, cx| {
        m.board_view(Some(InspectorView::Node("s2".into())), cx)
    });
    settle(s, visual);
}

fn inspector_center(visual: &mut VisualTestContext) -> gpui::Point<gpui::Pixels> {
    visual
        .debug_bounds("wf-inspector")
        .expect("the inspector is open")
        .center()
}

fn canvas_center(visual: &mut VisualTestContext) -> gpui::Point<gpui::Pixels> {
    visual
        .debug_bounds("wf-graph")
        .expect("the canvas")
        .center()
}

const MOVES: usize = 200;

/// Baseline and after numbers: run with
/// `cargo ntest -- --ignored board_gesture_timing --nocapture`.
#[gpui::test]
#[ignore = "timing, not a gate"]
fn board_gesture_timing(cx: &mut TestAppContext) {
    let (s, mut visual) = open_wide(cx);
    let visual = &mut visual;
    // The usual state: a node picked, its form docked beside the canvas.
    open_inspector(&s, visual);
    gpui::frame_stats::enable();
    let _ = gpui::frame_stats::take();
    // Drag a card: every move is the event, the board's work for it and the frame.
    let start = press(visual, "wf-node-s0");
    let mut samples = Vec::new();
    for step in 0..MOVES {
        let t = Instant::now();
        drag_to(visual, start, step);
        samples.push(t.elapsed());
    }
    visual.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
    frame(visual);
    report("drag move (event + frame)", samples);
    // Pan the canvas.
    let at = canvas_center(visual);
    let mut samples = Vec::new();
    for i in 0..MOVES {
        let sign = if i % 2 == 0 { 1. } else { -1. };
        let t = Instant::now();
        scroll(visual, at, 3. * sign, 2. * sign);
        samples.push(t.elapsed());
    }
    report("pan event (event + frame)", samples);
    // Scroll the inspector.
    let at = inspector_center(visual);
    let mut samples = Vec::new();
    for i in 0..MOVES {
        let sign = if i % 2 == 0 { -1. } else { 1. };
        let t = Instant::now();
        scroll(visual, at, 0., 10. * sign);
        samples.push(t.elapsed());
    }
    report("inspector scroll event (event + frame)", samples);
}

#[gpui::test]
fn a_card_drag_validates_and_writes_nothing_until_the_drop(cx: &mut TestAppContext) {
    let (s, mut visual) = open_wide(cx);
    let visual = &mut visual;
    settle(&s, visual);
    let before = position_of(&s, visual, "s0");
    let start = press(visual, "wf-node-s0");
    reset();
    // The first moves pick the card and lift it out of the cards' layer.
    for step in 1..4 {
        drag_to(visual, start, step);
    }
    let built = get(Counter::CardBuild);
    for step in 4..52 {
        drag_to(visual, start, step);
    }
    // From then on a move builds the card in hand and no other card.
    assert_eq!(
        get(Counter::CardBuild) - built,
        48,
        "only the moved card is built"
    );
    assert_eq!(get(Counter::Validate), 0, "no validation per move");
    assert_eq!(get(Counter::HostTask), 0, "no file access per move");
    // The first move picks the card, which changes every card's selection: one whole scene.
    assert!(get(Counter::SceneBuild) <= 1, "no whole scene per move");
    // Likewise the page (and with it the inspector) is told once, at the first move.
    assert!(get(Counter::InspectorBuild) <= 1, "no inspector per move");
    assert_ne!(position_of(&s, visual, "s0"), before, "the card follows");
    visual.simulate_mouse_up(start, MouseButton::Left, Modifiers::default());
    frame(visual);
    // The drop validates once; the draft stays in memory until Save, so nothing is written.
    assert_eq!(get(Counter::Validate), 1, "one validation on the drop");
    assert_eq!(get(Counter::HostTask), 0, "a drop does not save");
    assert!(
        on_board(&s, visual, |b| b.changed()),
        "the draft is changed"
    );
}

#[gpui::test]
fn panning_the_canvas_touches_neither_the_scene_nor_the_inspector(cx: &mut TestAppContext) {
    let (s, mut visual) = open_wide(cx);
    let visual = &mut visual;
    open_inspector(&s, visual);
    let canvas = on_board(&s, visual, |b| b.canvas.clone());
    let before = canvas.read_with(visual, |c, _| c.view());
    let at = canvas_center(visual);
    reset();
    for i in 0..50 {
        let sign = if i % 2 == 0 { 1. } else { -1. };
        scroll(visual, at, 3. * sign, 2. * sign);
    }
    // 25 steps out and 25 back: the view is where it was.
    let after = canvas.read_with(visual, |c, _| c.view());
    assert_eq!((before.x, before.y), (after.x, after.y));
    scroll(visual, at, 30., 20.);
    let moved = canvas.read_with(visual, |c, _| c.view());
    assert_eq!((moved.x - before.x, moved.y - before.y), (30., 20.));
    assert_eq!(get(Counter::Validate), 0);
    assert_eq!(get(Counter::SceneBuild), 0);
    assert_eq!(get(Counter::InspectorBuild), 0);
    assert_eq!(get(Counter::HostTask), 0);
}

#[gpui::test]
fn scrolling_the_inspector_draws_only_the_form(cx: &mut TestAppContext) {
    let (s, mut visual) = open_wide(cx);
    let visual = &mut visual;
    open_inspector(&s, visual);
    let at = inspector_center(visual);
    let title = visual.debug_bounds("wf-inspector-title").unwrap().top();
    reset();
    scroll(visual, at, 0., -40.);
    let moved = visual.debug_bounds("wf-inspector-title").unwrap().top();
    assert!(moved < title, "the form scrolled: {title:?} -> {moved:?}");
    for i in 0..50 {
        let sign = if i % 2 == 0 { 1. } else { -1. };
        scroll(visual, at, 0., 10. * sign);
    }
    // The scroll offset lives in the view that draws the form, so each event draws the form
    // once (and only the form: the checks below are what must not run).
    assert!(get(Counter::InspectorBuild) <= 51, "one drawing per event");
    assert_eq!(get(Counter::VariablesCompute), 0, "no variables list");
    assert_eq!(get(Counter::Validate), 0);
    assert_eq!(get(Counter::SceneBuild), 0);
    assert_eq!(get(Counter::CardBuild), 0, "no card is built again");
    // The canvas is not itself a cached view (a cached view nested in another one that draws
    // again is drawn again too, and its cached frames and cards layers are inside it), so each
    // scroll event runs its render once: the lines, bars, labels and controls. The cards, its
    // heavy part, are not rebuilt (above).
    assert!(
        get(Counter::CanvasRender) <= 51,
        "the canvas draws once per event"
    );
    assert_eq!(get(Counter::HostTask), 0);
}

/// Following a moved card is the same picture as laying the whole scene out again: for a card
/// that a trigger leads to, a trigger, a frame with cards inside it, and a card in a frame that
/// carries a loop.
#[test]
fn following_a_moved_card_matches_laying_the_scene_out_again() {
    use super::graph::Scene;
    use monocode_core::mono::workflows::board_model::{Point, to_flow};
    let flow = to_flow(&super::board_tests::ticket(json!({})));
    for id in ["start", "fetch", "each", "dev", "review", "report"] {
        let mut scene = Scene::build(&flow.nodes, &flow.edges, Vec::new(), "k".into());
        let mut moved = flow.clone();
        let node = moved.nodes.iter_mut().find(|n| n.id == id).unwrap();
        node.position = Point {
            x: node.position.x + 37.,
            y: node.position.y + 91.,
        };
        assert!(scene.reposition(&moved.nodes, &moved.edges, id), "{id}");
        let whole = Scene::build(&moved.nodes, &moved.edges, Vec::new(), "k".into());
        let rects = |s: &Scene| {
            format!(
                "{:?}",
                s.nodes
                    .iter()
                    .map(|n| (&n.flow.id, n.rect))
                    .collect::<Vec<_>>()
            )
        };
        assert_eq!(rects(&scene), rects(&whole), "cards after moving {id}");
        assert_eq!(
            format!("{:?}", scene.trigger_frame),
            format!("{:?}", whole.trigger_frame),
            "trigger frame after moving {id}"
        );
        assert_eq!(
            format!("{:?}", scene.edges),
            format!("{:?}", whole.edges),
            "lines after moving {id}"
        );
    }
}
