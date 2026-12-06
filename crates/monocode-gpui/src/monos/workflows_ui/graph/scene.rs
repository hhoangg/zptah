//! What the canvas draws, laid out in graph space: the cards and frames at their place on the
//! canvas, the edges already routed from handle to handle, and the strips (lane titles, item
//! tabs, round selector) that sit above a run's lanes. Built from the pure board and run models,
//! so the board editor draws from the same thing.
use super::cards::{port_label, port_label_width};
use super::geometry::{
    LinkSpec, Rect, Side, bounds_of, flatten_all, path_length, point_along, route_links,
};
use monocode_core::mono::workflows::{
    board_edit::{shared_by_all_triggers, trigger_ids},
    board_model::{
        EdgeKind, FlowEdge, FlowKind, FlowNode, GROUP_HEADER, GROUP_LOOP, LOOP_ROOM, Point,
        absolute, out_handles, trigger_frame,
    },
    model::LoopSpec,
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
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::monos) struct EdgeLabel {
    /// The left edge of the pill, at its vertical middle: centred on the middle of a loop's
    /// curve, or on the link of an If or Switch branch 20% of the way along it.
    pub at: Point,
    pub text: String,
    /// The text with the whole condition.
    pub full: String,
    /// An estimate of the width, for the bounds only: the pill itself follows its text.
    pub width: f32,
    /// The name of an If or Switch branch, not the rounds of a loop.
    pub branch: bool,
}

/// An edge as drawn: its path on the canvas, its arrowhead and the state of the run.
#[derive(Clone, Debug)]
pub(in crate::monos) struct RoutedEdge {
    pub id: String,
    /// The card it leaves, and the If or Switch branch (or None).
    pub source: String,
    pub handle: Option<String>,
    pub is_loop: bool,
    /// The sides of the source and of the target the link leaves and arrives by (read by the
    /// tests).
    #[cfg_attr(not(any(test, feature = "test-support")), allow(dead_code))]
    pub sides: (Side, Side),
    /// Every candidate path crosses a card: the board draws the link in the error tone.
    pub crossed: bool,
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

/// Where on its link the name of a branch sits, as a share of the link's length.
const BRANCH_LABEL_AT: f32 = 0.2;
/// The pill of a branch keeps this far (and half its width) from the end of the link it sits on.
const BRANCH_LABEL_CLEAR: f32 = 6.;

fn branch_text(name: &str) -> String {
    port_label(name, port_label_width())
}

/// An edge to route and what it leaves from.
struct Link {
    edge: FlowEdge,
    /// Where it leaves: the source card, or the trigger frame for a merged trigger edge.
    from: Rect,
    from_key: usize,
    /// The source card (None for a merged trigger edge, which leaves the frame).
    source: Option<usize>,
    target: usize,
    /// It leaves the triggers.
    from_triggers: bool,
}

/// Routes every edge of the scene: each picks the sides its ends use with the router (see
/// `geometry::route_links`), links that share a side of a card are spread along it, and the
/// results become what the canvas draws. The edges that leave the triggers are one merged edge
/// from the trigger frame for each node every trigger leads to, and, apart, the edges to a node
/// only some of the triggers lead to, which leave their own trigger.
fn route_all(
    placed: &[SceneNode],
    nodes: &[FlowNode],
    edges: &[FlowEdge],
    frame: Option<Rect>,
    bars: &[Bar],
) -> Vec<RoutedEdge> {
    let index: HashMap<&str, usize> = placed
        .iter()
        .enumerate()
        .map(|(i, n)| (n.flow.id.as_str(), i))
        .collect();
    let top_trigger =
        |i: usize| placed[i].flow.parent_id.is_none() && placed[i].flow.data.node.is_trigger();
    let (merged, own) = if frame.is_some() {
        from_frame(edges, nodes)
    } else {
        (Vec::new(), Vec::new())
    };
    // In the order of the edges.
    let mut links: Vec<Link> = Vec::new();
    for e in edges {
        let Some(&source) = index.get(e.source.as_str()) else {
            continue;
        };
        let Some(&target) = index.get(e.target.as_str()) else {
            continue;
        };
        if !top_trigger(source) {
            links.push(Link {
                edge: e.clone(),
                from: placed[source].rect,
                from_key: source,
                source: Some(source),
                target,
                from_triggers: false,
            });
        } else if own.iter().any(|o| o.id == e.id) {
            links.push(Link {
                edge: e.clone(),
                from: placed[source].rect,
                from_key: source,
                source: Some(source),
                target,
                from_triggers: true,
            });
        } else if let (Some(m), Some(frame)) = (merged.iter().find(|m| m.id == e.id), frame) {
            links.push(Link {
                edge: m.clone(),
                from: frame,
                // One past the cards: the frame is not any of them.
                from_key: placed.len(),
                source: None,
                target,
                from_triggers: true,
            });
        }
    }
    let specs: Vec<LinkSpec> = links
        .iter()
        .map(|l| {
            // What a link leaves alone: its ends, the frames around them (but their header, which
            // is no place for a line) and what sits inside an end that is a frame. The cards in
            // the trigger frame are left to the frame, except the siblings of the trigger a link
            // leaves from.
            let ends: Vec<usize> = l.source.into_iter().chain([l.target]).collect();
            let own_trigger = l.from_triggers && l.source.is_some();
            let headers = ends
                .iter()
                .flat_map(|&end| frames_around(placed, &index, end))
                .map(|f| {
                    Rect::new(
                        placed[f].rect.x,
                        placed[f].rect.y,
                        placed[f].rect.w,
                        GROUP_HEADER,
                    )
                });
            let obstacles = placed
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    (!top_trigger(*i) || own_trigger)
                        && !ends.contains(i)
                        && !encloses(placed, &index, *i, &ends)
                        && !ends.iter().any(|&end| encloses(placed, &index, end, &[*i]))
                })
                .map(|(_, n)| n.rect)
                .chain(headers)
                .chain(bars.iter().map(|b| b.rect))
                .chain(frame.filter(|_| !l.from_triggers))
                .collect();
            // A U under the cards of a For each has the room its frame leaves, else the room
            // between a card and the next.
            let in_frame = l.source.is_some_and(|s| placed[s].flow.parent_id.is_some())
                || placed[l.target].flow.parent_id.is_some();
            LinkSpec {
                from: l.from,
                to: placed[l.target].rect,
                from_key: l.from_key,
                to_key: l.target,
                is_loop: l.edge.kind == EdgeKind::Loop,
                u_room: if in_frame { GROUP_LOOP } else { LOOP_ROOM },
                // A branch of an If or Switch leaves its right side at the place of its handle,
                // so the dot is on its line.
                from_at: l
                    .source
                    .and_then(|s| out_at_of(&placed[s], l.edge.source_handle.as_deref())),
                obstacles,
            }
        })
        .collect();
    let routes = route_links(&specs);
    links
        .into_iter()
        .zip(routes)
        .map(|(l, route)| {
            let is_loop = l.edge.kind == EdgeKind::Loop;
            let poly = flatten_all(&[route.curve]);
            let label = if is_loop {
                l.edge.loop_spec.as_ref().map(|spec| {
                    let text = loop_label(spec, false);
                    let width = text.chars().count() as f32 * LABEL_CHAR + LABEL_PAD;
                    // The middle of the curve.
                    let top = route.curve.at(0.5);
                    EdgeLabel {
                        at: Point {
                            x: top.x - width / 2.,
                            y: top.y,
                        },
                        text,
                        full: loop_label(spec, true),
                        width,
                        branch: false,
                    }
                })
            } else {
                let named = l
                    .source
                    .is_some_and(|s| !out_handles(&placed[s].flow.data.node).is_empty());
                l.edge
                    .source_handle
                    .as_deref()
                    .filter(|_| named)
                    .and_then(|name| {
                        let text = branch_text(name);
                        let width = text.chars().count() as f32 * LABEL_CHAR + LABEL_PAD;
                        // A fifth of the way along, but far enough from the card the link leaves
                        // that the pill (centred on the point) clears it.
                        let length = path_length(&poly);
                        let share = if length > 0. {
                            BRANCH_LABEL_AT
                                .max((width / 2. + BRANCH_LABEL_CLEAR) / length)
                                .min(0.5)
                        } else {
                            BRANCH_LABEL_AT
                        };
                        let at = point_along(&poly, share)?;
                        Some(EdgeLabel {
                            at: Point {
                                x: at.x - width / 2.,
                                y: at.y,
                            },
                            text,
                            full: name.to_string(),
                            width,
                            branch: true,
                        })
                    })
            };
            RoutedEdge {
                id: l.edge.id.clone(),
                source: l.edge.source.clone(),
                handle: l.edge.source_handle.clone(),
                is_loop,
                sides: (route.from_side, route.to_side),
                crossed: route.crossed,
                state: l.edge.run,
                poly,
                arrow: route.curve.arrow(ARROW_LENGTH, ARROW_HALF),
                label,
                selected: l.edge.selected,
            }
        })
        .collect()
}

/// Where the out of `node` named `handle` leaves its right side, as a share of the card's height:
/// where its handle is, and where a link of that branch that leaves by the right side starts.
fn out_at_of(node: &SceneNode, handle: Option<&str>) -> Option<f32> {
    let outs = out_handles(&node.flow.data.node);
    let index = outs.iter().position(|o| Some(o.as_str()) == handle)?;
    Some(out_at(index, outs.len()))
}

/// The frames the node `at` sits in, the nearest first.
fn frames_around(placed: &[SceneNode], index: &HashMap<&str, usize>, at: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = at;
    while let Some(&p) = placed[at]
        .flow
        .parent_id
        .as_deref()
        .and_then(|parent| index.get(parent))
    {
        // A parent chain is short; the bound only guards a cycle in bad data.
        if out.contains(&p) {
            break;
        }
        out.push(p);
        at = p;
    }
    out
}

/// Whether the node `inner` sits inside one of `outer` (however deep), or is one of them.
fn encloses(
    placed: &[SceneNode],
    index: &HashMap<&str, usize>,
    inner: usize,
    outer: &[usize],
) -> bool {
    let mut at = inner;
    // A parent chain is short; the bound only guards a cycle in bad data.
    for _ in 0..placed.len() {
        let Some(parent) = placed[at].flow.parent_id.as_deref() else {
            return false;
        };
        let Some(&p) = index.get(parent) else {
            return false;
        };
        if outer.contains(&p) {
            return true;
        }
        at = p;
    }
    false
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
                    flow: n.clone(),
                }
            })
            .collect();
        // Frames under the cards, so a line over a frame is still seen above its fill.
        placed.sort_by_key(|n| n.flow.kind != FlowKind::Group);
        let frame =
            trigger_frame(nodes).map(|(at, size)| Rect::new(at.x, at.y, size.width, size.height));
        let routed = route_all(&placed, nodes, edges, frame, &bars);
        Scene {
            nodes: placed,
            edges: routed,
            bars,
            trigger_frame: frame,
            fit_key,
        }
    }

    /// Follows a card (and the cards inside it, when it is a frame) that was moved on the board:
    /// takes their new places from `nodes` and routes the edges again, without building the
    /// cards of the scene again. False when the scene does not match `nodes` (a full `build` is
    /// needed).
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
        // Every link is routed again: which sides a link takes depends on the cards around it and
        // on the other links of its cards. (The router is cheap: it skips what is nowhere near.)
        self.trigger_frame = frame;
        self.edges = route_all(&self.nodes, nodes, edges, frame, &self.bars);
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
