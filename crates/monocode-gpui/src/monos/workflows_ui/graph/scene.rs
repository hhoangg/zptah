//! What the canvas draws, laid out in graph space: the cards and frames at their place on the
//! canvas, the edges already routed from handle to handle, and the strips (lane titles, item
//! tabs, round selector) that sit above a run's lanes. Built from the pure board and run models,
//! so the board editor draws from the same thing.
use super::geometry::{Curve, Rect, bounds_of, flatten_all};
use monocode_core::mono::workflows::{
    board_edit::{shared_by_all_triggers, trigger_ids},
    board_model::{
        EdgeKind, FlowEdge, FlowKind, FlowNode, Point, absolute, out_handles, trigger_frame,
    },
    model::{LoopSpec, Node},
    ordered::js_number_text,
    run_graph_model::{RunEdgeState, RunNodeStatus},
    template::js_trim,
};
use std::collections::HashMap;

/// Arrowhead of the edges: the closed 12 x 12 marker at the edge's stroke width.
const ARROW_LENGTH: f32 = 5.;
const ARROW_HALF: f32 = 3.5;
/// Where the true and false outs of an If leave its right side (a share of the card's height),
/// and where the loop handles sit on the bottom (a share of its width).
pub(super) const TRUE_AT: f32 = 0.28;
pub(super) const FALSE_AT: f32 = 0.72;
/// Where the first and last of three or more outs (a Switch) leave its right side.
const FIRST_OF_MANY_AT: f32 = 0.12;
const LAST_OF_MANY_AT: f32 = 0.88;
pub(super) const LOOP_OUT_AT: f32 = 0.7;
pub(super) const LOOP_IN_AT: f32 = 0.3;
/// The loop label is a pill this tall, and about this wide per character.
pub(in crate::monos) const LABEL_H: f32 = 16.;
const LABEL_CHAR: f32 = 6.2;
const LABEL_PAD: f32 = 12.;

/// Where, as a share of the card's height, the out number `index` of `count` leaves its right: a
/// lone one in the middle, two at the places of an If's true and false, more spread evenly.
pub(super) fn out_at(index: usize, count: usize) -> f32 {
    match count {
        0 | 1 => 0.5,
        2 => [TRUE_AT, FALSE_AT][index.min(1)],
        _ => {
            let step = (LAST_OF_MANY_AT - FIRST_OF_MANY_AT) / (count - 1) as f32;
            FIRST_OF_MANY_AT + step * index.min(count - 1) as f32
        }
    }
}

/// Where the out of `node` named `handle` leaves its right side, as a share of the card's height.
fn out_at_of(node: &Node, handle: Option<&str>) -> f32 {
    let outs = out_handles(node);
    handle
        .and_then(|name| outs.iter().position(|o| o == name))
        .map_or(0.5, |index| out_at(index, outs.len()))
}

/// A card or a For each frame at its place on the canvas.
#[derive(Clone, Debug)]
pub(in crate::monos) struct SceneNode {
    /// The flow node; its `position` stays relative to its frame, `rect` is the canvas place.
    pub flow: FlowNode,
    pub rect: Rect,
    /// The key that picks it in a run (`<nodeId>|<branch>`).
    pub key: Option<String>,
    /// A card of a lane shown alone while other items wait behind it: drawn with cards stacked
    /// behind it.
    pub stacked: bool,
    /// Which sides of the card its loops leave and enter by (a loop that arcs over the cards uses
    /// the top, the others the bottom).
    pub loops: LoopSides,
}

/// The sides of a card its loops are attached to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::monos) struct LoopSides {
    pub out_top: bool,
    pub out_bottom: bool,
    pub in_top: bool,
    pub in_bottom: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::monos) struct EdgeLabel {
    /// The left edge of the pill, at its vertical middle: centred on the top of the loop's arc
    /// under the cards, so it never covers a card.
    pub at: Point,
    pub text: String,
    /// The text with the whole condition.
    pub full: String,
    /// An estimate of the width, for the bounds only: the pill itself follows its text.
    pub width: f32,
}

/// An edge as drawn: its path on the canvas, its arrowhead and the state of the run.
#[derive(Clone, Debug)]
pub(in crate::monos) struct RoutedEdge {
    pub id: String,
    pub is_loop: bool,
    /// A loop that arcs over the cards (it leaves and enters their top, not their bottom).
    pub above: bool,
    pub state: Option<RunEdgeState>,
    /// The path flattened into straight pieces, once per route: what a click is tested against.
    pub poly: Vec<Point>,
    pub arrow: Option<[Point; 3]>,
    pub label: Option<EdgeLabel>,
    /// The edge picked on the board.
    pub selected: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::monos) struct TabItem {
    pub index: usize,
    pub title: String,
    pub status: Option<RunNodeStatus>,
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::monos) enum BarKind {
    /// The title above one lane.
    Lane {
        title: String,
        status: RunNodeStatus,
    },
    /// The item tabs of a For each shown one lane at a time.
    Tabs {
        group: String,
        items: Vec<TabItem>,
        selected: usize,
    },
    /// The round selector of a For each a loop ran again.
    Rounds {
        group: String,
        rounds: Vec<u32>,
        selected: u32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::monos) struct Bar {
    pub id: String,
    pub rect: Rect,
    pub kind: BarKind,
}

#[derive(Clone, Debug, Default)]
pub(in crate::monos) struct Scene {
    /// Frames first, then cards, in the order they are drawn.
    pub nodes: Vec<SceneNode>,
    pub edges: Vec<RoutedEdge>,
    pub bars: Vec<Bar>,
    /// The frame the triggers sit in, drawn behind them.
    pub trigger_frame: Option<Rect>,
    /// A new key means a new picture: the canvas fits its view again.
    pub fit_key: String,
}

/// The pill on a loop edge, "\u{2264} 3 rounds". With `full` it also names who decides: "AI
/// decides \u{b7} max 3", or "If <condition> \u{b7} max 3" (a long condition is cut unless `full`).
pub(in crate::monos) fn loop_label(spec: &LoopSpec, full: bool) -> String {
    if !full {
        let rounds = js_number_text(spec.max_rounds);
        let unit = if rounds == "1" { "round" } else { "rounds" };
        return format!("\u{2264} {rounds} {unit}");
    }
    let condition = js_trim(&spec.decide);
    let who = if monocode_core::mono::workflows::parse::is_ai_decide(&spec.decide) {
        "AI decides".to_string()
    } else {
        format!("If {condition}")
    };
    format!("{who} \u{b7} max {}", js_number_text(spec.max_rounds))
}

/// Where a For each takes and gives its lines: the middle of its frame.
pub(super) fn group_anchor(rect: &Rect) -> f32 {
    rect.y + rect.h / 2.
}

/// The x range one loop covers, from its in to its out.
struct LoopSpan {
    id: String,
    lo: f32,
    hi: f32,
}

/// The spans of every loop, in the order of the edges, found once per routing so each loop is
/// routed without looking at the others again.
fn loop_spans(edges: &[FlowEdge], placed: &[SceneNode]) -> Vec<LoopSpan> {
    let find = |id: &str| placed.iter().find(|n| n.flow.id == id).map(|n| n.rect);
    edges
        .iter()
        .filter(|e| e.kind == EdgeKind::Loop)
        .filter_map(|e| {
            let (s, t) = (find(&e.source)?, find(&e.target)?);
            let (a, b) = (s.x + s.w * LOOP_OUT_AT, t.x + t.w * LOOP_IN_AT);
            Some(LoopSpan {
                id: e.id.clone(),
                lo: a.min(b),
                hi: a.max(b),
            })
        })
        .collect()
}

/// Whether the loop `id` arcs over the cards instead of under them: the loops nest like the
/// mockup's, the outer one (the one whose span holds another loop's) above and the inner ones
/// below. Loops with the very same span alternate in the order of the edges (the first below, the
/// next above), so they never lie on one another.
fn loop_above(id: &str, spans: &[LoopSpan]) -> bool {
    const EPS: f32 = 1e-3;
    let Some(me) = spans.iter().position(|s| s.id == id) else {
        return false;
    };
    let (lo, hi) = (spans[me].lo, spans[me].hi);
    let mut same = 0;
    for (i, o) in spans.iter().enumerate().filter(|(i, _)| *i != me) {
        if (o.lo - lo).abs() < EPS && (o.hi - hi).abs() < EPS {
            same += usize::from(i < me);
        } else if o.lo >= lo - EPS && o.hi <= hi + EPS {
            return true;
        }
    }
    same % 2 == 1
}

fn route(
    edge: &FlowEdge,
    source: &SceneNode,
    target: &SceneNode,
    spans: &[LoopSpan],
) -> RoutedEdge {
    let (s, t) = (source.rect, target.rect);
    let is_loop = edge.kind == EdgeKind::Loop;
    let above = is_loop && loop_above(&edge.id, spans);
    let curves = if is_loop {
        let edge_of = |r: Rect| if above { r.y } else { r.bottom() };
        vec![Curve::loop_back(
            Point {
                x: s.x + s.w * LOOP_OUT_AT,
                y: edge_of(s),
            },
            Point {
                x: t.x + t.w * LOOP_IN_AT,
                y: edge_of(t),
            },
            above,
        )]
    } else {
        let y = |n: &SceneNode, at: f32| {
            if n.flow.kind == FlowKind::Group {
                group_anchor(&n.rect)
            } else {
                n.rect.y + n.rect.h * at
            }
        };
        let out = out_at_of(&source.flow.data.node, edge.source_handle.as_deref());
        let (from, to) = (
            Point {
                x: s.right(),
                y: y(source, out),
            },
            Point {
                x: t.x,
                y: y(target, 0.5),
            },
        );
        if to.x < from.x {
            Curve::back_link(from, s, to, t)
        } else {
            vec![Curve::link(from, to)]
        }
    };
    let label = is_loop
        .then_some(edge.loop_spec.as_ref())
        .flatten()
        .map(|spec| {
            let text = loop_label(spec, false);
            let width = text.chars().count() as f32 * LABEL_CHAR + LABEL_PAD;
            // On the arc, where it is lowest.
            let top = curves[0].at(0.5);
            EdgeLabel {
                at: Point {
                    x: top.x - width / 2.,
                    y: top.y,
                },
                text,
                full: loop_label(spec, true),
                width,
            }
        });
    RoutedEdge {
        id: edge.id.clone(),
        is_loop,
        above,
        state: edge.run,
        poly: flatten_all(&curves),
        arrow: curves
            .last()
            .and_then(|c| c.arrow(ARROW_LENGTH, ARROW_HALF)),
        label,
        selected: edge.selected,
    }
}

/// Sets, on every card, the sides its loops are attached to, from the routed loops.
fn mark_loop_sides(nodes: &mut [SceneNode], edges: &[FlowEdge], routed: &[RoutedEdge]) {
    for n in nodes.iter_mut() {
        n.loops = LoopSides::default();
    }
    let index: HashMap<&str, usize> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.flow.id.as_str(), i))
        .collect();
    let above: HashMap<&str, bool> = routed
        .iter()
        .filter(|r| r.is_loop)
        .map(|r| (r.id.as_str(), r.above))
        .collect();
    let mut marks: Vec<(usize, bool, bool)> = Vec::new();
    for e in edges.iter().filter(|e| e.kind == EdgeKind::Loop) {
        let (Some(&top), Some(&from), Some(&to)) = (
            above.get(e.id.as_str()),
            index.get(e.source.as_str()),
            index.get(e.target.as_str()),
        ) else {
            continue;
        };
        marks.push((from, true, top));
        marks.push((to, false, top));
    }
    for (i, leaves, top) in marks {
        let sides = &mut nodes[i].loops;
        match (leaves, top) {
            (true, true) => sides.out_top = true,
            (true, false) => sides.out_bottom = true,
            (false, true) => sides.in_top = true,
            (false, false) => sides.in_bottom = true,
        }
    }
}

/// How far along a run an edge is, for choosing which of several edges a merged one shows.
fn progress(state: Option<RunEdgeState>) -> u8 {
    match state {
        Some(RunEdgeState::Taken) => 3,
        Some(RunEdgeState::Active) => 2,
        Some(RunEdgeState::Idle) => 1,
        None => 0,
    }
}

/// The edges of the triggers, split in two: one merged edge from the trigger frame to each node
/// every trigger leads to (usually the first step), and, apart, the edges to a node only some of
/// the triggers lead to, which leave their own trigger. A merged edge keeps the id of the first
/// edge it stands for.
fn from_frame(edges: &[FlowEdge], nodes: &[FlowNode]) -> (Vec<FlowEdge>, Vec<FlowEdge>) {
    let triggers = trigger_ids(nodes);
    let from_trigger: Vec<&FlowEdge> = edges
        .iter()
        .filter(|e| triggers.contains(&e.source.as_str()))
        .collect();
    let shared = |target: &str| shared_by_all_triggers(nodes, edges, target);
    let mut merged: Vec<FlowEdge> = Vec::new();
    let mut own: Vec<FlowEdge> = Vec::new();
    for &e in &from_trigger {
        if !shared(&e.target) {
            own.push(e.clone());
            continue;
        }
        match merged.iter_mut().find(|m| m.target == e.target) {
            Some(m) => {
                m.selected |= e.selected;
                if progress(e.run) > progress(m.run) {
                    m.run = e.run;
                }
            }
            None => merged.push(e.clone()),
        }
    }
    (merged, own)
}

/// The edge `e` from `source` to the card it leads to, routed.
fn route_between(
    placed: &[SceneNode],
    spans: &[LoopSpan],
    e: &FlowEdge,
    source: Option<&SceneNode>,
) -> Option<RoutedEdge> {
    let source = source?;
    let target = placed.iter().find(|n| n.flow.id == e.target)?;
    Some(route(e, source, target, spans))
}

/// The edges that leave the triggers: the merged ones from the trigger `frame`, and those of a
/// card only some of the triggers lead to, from their own trigger.
fn route_from_triggers(
    placed: &[SceneNode],
    nodes: &[FlowNode],
    edges: &[FlowEdge],
    frame: Rect,
    spans: &[LoopSpan],
) -> Vec<RoutedEdge> {
    let (merged, own) = from_frame(edges, nodes);
    let mut routed = Vec::new();
    for e in &own {
        routed.extend(route_between(
            placed,
            spans,
            e,
            placed.iter().find(|n| n.flow.id == e.source),
        ));
    }
    for e in merged {
        let Some(mut stand_in) = placed.iter().find(|n| n.flow.id == e.source).cloned() else {
            continue;
        };
        stand_in.rect = frame;
        routed.extend(route_between(placed, spans, &e, Some(&stand_in)));
    }
    routed
}

impl Scene {
    /// Lays out `nodes` (a child's position is relative to its frame) and routes `edges`.
    pub(in crate::monos) fn build(
        nodes: &[FlowNode],
        edges: &[FlowEdge],
        bars: Vec<Bar>,
        fit_key: String,
    ) -> Scene {
        let mut placed: Vec<SceneNode> = nodes
            .iter()
            .map(|n| {
                let at = absolute(nodes, n);
                SceneNode {
                    rect: Rect::new(at.x, at.y, n.width, n.height),
                    key: n.data.run.as_ref().map(|r| r.node_run_key.clone()),
                    stacked: false,
                    loops: LoopSides::default(),
                    flow: n.clone(),
                }
            })
            .collect();
        // Frames under the cards, so a line over a frame is still seen above its fill.
        placed.sort_by_key(|n| n.flow.kind != FlowKind::Group);
        let frame =
            trigger_frame(nodes).map(|(at, size)| Rect::new(at.x, at.y, size.width, size.height));
        let is_trigger = |id: &str| {
            placed.iter().any(|n| {
                n.flow.id == id && n.flow.parent_id.is_none() && n.flow.data.node.is_trigger()
            })
        };
        let spans = loop_spans(edges, &placed);
        let mut routed: Vec<RoutedEdge> = edges
            .iter()
            .filter(|e| !is_trigger(&e.source))
            .filter_map(|e| {
                route_between(
                    &placed,
                    &spans,
                    e,
                    placed.iter().find(|n| n.flow.id == e.source),
                )
            })
            .collect();
        // One edge leaves the trigger frame for what every trigger leads to; the others leave
        // their own trigger.
        if let Some(frame) = frame {
            routed.extend(route_from_triggers(&placed, nodes, edges, frame, &spans));
        }
        mark_loop_sides(&mut placed, edges, &routed);
        Scene {
            nodes: placed,
            edges: routed,
            bars,
            trigger_frame: frame,
            fit_key,
        }
    }

    /// Follows a card (and the cards inside it, when it is a frame) that was moved on the board:
    /// takes their new places from `nodes` and routes again only the edges that touch them (and
    /// the lines of the triggers, which merge) instead of laying out the whole scene. False when
    /// the scene does not match `nodes` (a full `build` is needed).
    pub(in crate::monos) fn reposition(
        &mut self,
        nodes: &[FlowNode],
        edges: &[FlowEdge],
        id: &str,
    ) -> bool {
        // The card and everything nested in it, however deep.
        let mut moved: Vec<&str> = vec![id];
        let mut at = 0;
        while at < moved.len() {
            let parent = moved[at];
            at += 1;
            moved.extend(
                nodes
                    .iter()
                    .filter(|n| n.parent_id.as_deref() == Some(parent))
                    .map(|n| n.id.as_str()),
            );
        }
        // Everything that can make the scene not match `nodes` is checked before anything is
        // changed, so a false leaves the scene as it was.
        let frame =
            trigger_frame(nodes).map(|(at, size)| Rect::new(at.x, at.y, size.width, size.height));
        if frame.is_some() != self.trigger_frame.is_some() {
            return false;
        }
        let mut places = Vec::new();
        for n in nodes.iter().filter(|n| moved.contains(&n.id.as_str())) {
            let Some(index) = self.nodes.iter().position(|p| p.flow.id == n.id) else {
                return false;
            };
            places.push((index, n));
        }
        for (index, n) in places {
            let at = absolute(nodes, n);
            let placed = &mut self.nodes[index];
            placed.rect = Rect::new(at.x, at.y, n.width, n.height);
            placed.flow.position = n.position;
            placed.flow.selected = n.selected;
        }
        let triggers = trigger_ids(nodes);
        let from_trigger = |e: &FlowEdge| triggers.contains(&e.source.as_str());
        let spans = loop_spans(edges, &self.nodes);
        for e in edges
            .iter()
            // A loop is routed again whoever moved: which side it arcs on depends on the other
            // loops it nests with.
            .filter(|e| {
                e.kind == EdgeKind::Loop
                    || moved.contains(&e.source.as_str())
                    || moved.contains(&e.target.as_str())
            })
            .filter(|e| !from_trigger(e))
        {
            let (Some(source), Some(target)) = (
                self.nodes.iter().find(|p| p.flow.id == e.source),
                self.nodes.iter().find(|p| p.flow.id == e.target),
            ) else {
                continue;
            };
            let routed = route(e, source, target, &spans);
            if let Some(slot) = self.edges.iter_mut().find(|r| r.id == e.id) {
                *slot = routed;
            }
        }
        // The lines of the triggers hang on the trigger frame, which follows the triggers.
        self.trigger_frame = frame;
        if let Some(frame) = frame {
            let own_ids: Vec<&str> = edges
                .iter()
                .filter(|e| from_trigger(e))
                .map(|e| e.id.as_str())
                .collect();
            self.edges.retain(|r| !own_ids.contains(&r.id.as_str()));
            let routed = route_from_triggers(&self.nodes, nodes, edges, frame, &spans);
            self.edges.extend(routed);
        }
        mark_loop_sides(&mut self.nodes, edges, &self.edges);
        true
    }

    /// Everything the view fits to: the cards, the bars and the loop labels.
    pub(in crate::monos) fn bounds(&self) -> Option<Rect> {
        let labels = self
            .edges
            .iter()
            .filter_map(|e| e.label.as_ref())
            .map(|l| Rect::new(l.at.x, l.at.y - LABEL_H / 2., l.width, LABEL_H));
        bounds_of(
            self.nodes
                .iter()
                .map(|n| n.rect)
                .chain(self.bars.iter().map(|b| b.rect))
                .chain(self.trigger_frame)
                .chain(labels),
        )
    }
}
