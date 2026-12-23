//! The gestures of the board canvas: connecting, looping, dragging, deleting and focus.
use super::board::{BoardField, BoardPick, InspectorView};
use super::board_tests::*;
use super::graph::GraphEvent;
use super::tests::{click, settle};
use super::*;
use crate::monos::tests::{Setup, setup};
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use monocode_core::mono::workflows::board_model::NodeType;
use serde_json::json;

// ---- the canvas: connect, loop, drag, delete -----------------------------------------------

pub(super) fn edges_of(s: &Setup, visual: &mut VisualTestContext) -> Vec<(String, String, bool)> {
    on_board(s, visual, |b| {
        b.flow
            .edges
            .iter()
            .map(|e| (e.source.clone(), e.target.clone(), e.loop_spec.is_some()))
            .collect()
    })
}

#[gpui::test]
fn connecting_validates_with_connection_kind(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    do_with(&s, visual, |m, cx| m.board_add(NodeType::Command, cx));
    let command = node_ids(&s, visual)
        .into_iter()
        .find(|id| id.starts_with("command"))
        .unwrap();
    let before = edges_of(&s, visual);
    // Into a trigger, and across a For each boundary: nothing happens.
    for (from, to) in [("fetch", "start"), ("fetch", "dev")] {
        event(
            &s,
            visual,
            GraphEvent::Connect {
                source: from.into(),
                handle: None,
                target: to.into(),
                at: at(),
            },
        );
    }
    assert_eq!(edges_of(&s, visual), before);
    assert!(on_board(&s, visual, |b| b.loop_ask.is_none()));
    // The canvas only lets a valid connection light up.
    let canvas = on_board(&s, visual, |b| b.canvas.clone());
    assert!(!canvas.read_with(visual, |c, _| c.may_connect("report", None, &command)));
    assert!(!canvas.read_with(visual, |c, _| c.may_connect("fetch", None, "start")));
    assert!(canvas.read_with(visual, |c, _| c.may_connect("fetch", None, &command)));
    // A forward connection adds the edge.
    event(
        &s,
        visual,
        GraphEvent::Connect {
            source: "fetch".into(),
            handle: None,
            target: command.clone(),
            at: at(),
        },
    );
    assert!(edges_of(&s, visual).contains(&("fetch".into(), command, false)));
}

#[gpui::test]
fn a_connection_back_up_a_branch_asks_for_a_loop_and_adding_it_draws_the_dashed_edge(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let mut w = ticket(json!({}));
    w.edges.retain(|e| e.loop_spec.is_none());
    let mut visual = open_board(&s, &w, cx);
    let visual = &mut visual;
    event(
        &s,
        visual,
        GraphEvent::Connect {
            source: "review".into(),
            handle: None,
            target: "dev".into(),
            at: at(),
        },
    );
    assert!(visual.debug_bounds("wf-loop-ask").is_some());
    assert!(!edges_of(&s, visual).iter().any(|e| e.2));
    // Cancel changes nothing.
    click(visual, "wf-loop-cancel");
    assert!(visual.debug_bounds("wf-loop-ask").is_none());
    assert!(!edges_of(&s, visual).iter().any(|e| e.2));
    // Ask again, change the rounds and the decider, add.
    event(
        &s,
        visual,
        GraphEvent::Connect {
            source: "review".into(),
            handle: None,
            target: "dev".into(),
            at: at(),
        },
    );
    pick(&s, visual, BoardPick::MaxRounds(None), "5");
    pick(&s, visual, BoardPick::Decider(None), "condition");
    type_in(
        &s,
        visual,
        BoardField::LoopCondition(None),
        "{{review.verdict}} != \"approve\"",
    );
    click(visual, "wf-loop-add");
    let looped = on_board(&s, visual, |b| {
        b.flow
            .edges
            .iter()
            .find(|e| e.loop_spec.is_some())
            .and_then(|e| e.loop_spec.clone())
    })
    .expect("a loop");
    assert_eq!(looped.max_rounds, 5.0);
    assert_eq!(looped.decide, "{{review.verdict}} != \"approve\"");
    assert!(edges_of(&s, visual).contains(&("review".into(), "dev".into(), true)));
}

#[gpui::test]
fn the_inspector_edits_and_removes_a_loop(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    event(&s, visual, GraphEvent::Click("review".into()));
    pick(&s, visual, BoardPick::MaxRounds(Some("review".into())), "7");
    let rounds = on_board(&s, visual, |b| {
        b.flow
            .edges
            .iter()
            .find_map(|e| e.loop_spec.clone())
            .map(|l| l.max_rounds)
    });
    assert_eq!(rounds, Some(7.0));
    click_in_inspector(visual, "wf-loop-remove");
    assert!(!edges_of(&s, visual).iter().any(|e| e.2));
}

#[gpui::test]
fn dragging_a_node_over_a_for_each_reparents_it_and_out_of_it_unparents_it(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    let each = on_board(&s, visual, |b| {
        b.flow
            .nodes
            .iter()
            .find(|n| n.id == "each")
            .map(|n| n.position)
            .unwrap()
    });
    event(
        &s,
        visual,
        GraphEvent::Drag {
            id: "fetch".into(),
            to: monocode_core::mono::workflows::board_model::Point {
                x: each.x + 40.,
                y: each.y + 40.,
            },
        },
    );
    event(&s, visual, GraphEvent::Drop("fetch".into()));
    let parent = on_board(&s, visual, |b| {
        b.flow
            .nodes
            .iter()
            .find(|n| n.id == "fetch")
            .and_then(|n| n.parent_id.clone())
    });
    assert_eq!(parent.as_deref(), Some("each"));
    // The wires across the frame went.
    assert!(
        !edges_of(&s, visual)
            .iter()
            .any(|e| e.0 == "start" && e.1 == "fetch")
    );
    // And out again.
    event(
        &s,
        visual,
        GraphEvent::Drag {
            id: "dev".into(),
            to: monocode_core::mono::workflows::board_model::Point { x: 900., y: 900. },
        },
    );
    event(&s, visual, GraphEvent::Drop("dev".into()));
    let parent = on_board(&s, visual, |b| {
        b.flow
            .nodes
            .iter()
            .find(|n| n.id == "dev")
            .and_then(|n| n.parent_id.clone())
    });
    assert_eq!(parent, None);
    assert!(on_board(&s, visual, |b| b.changed()));
}

#[gpui::test]
fn delete_removes_the_selected_node_and_closes_its_form(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    do_with(&s, visual, |m, cx| {
        m.board_graph_event(
            &GraphEvent::Drag {
                id: "fetch".into(),
                to: monocode_core::mono::workflows::board_model::Point { x: 0., y: 90. },
            },
            cx,
        )
    });
    // Selected by the drag, with its form open beside the canvas: Delete from the canvas takes
    // the node, and the form closes with it.
    do_with(&s, visual, |m, cx| {
        m.board_view(Some(InspectorView::Node("fetch".into())), cx)
    });
    event(&s, visual, GraphEvent::Delete);
    assert!(!node_ids(&s, visual).contains(&"fetch".to_string()));
    assert_eq!(on_board(&s, visual, |b| b.view.clone()), None);
    assert!(
        !edges_of(&s, visual)
            .iter()
            .any(|e| e.0 == "fetch" || e.1 == "fetch")
    );
}

#[gpui::test]
fn deleting_a_for_each_keeps_its_nodes(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    event(&s, visual, GraphEvent::Click("each".into()));
    click(visual, "wf-inspector-delete");
    let ids = node_ids(&s, visual);
    assert!(!ids.contains(&"each".to_string()));
    assert!(ids.contains(&"dev".to_string()) && ids.contains(&"review".to_string()));
    assert!(on_board(&s, visual, |b| b.view.is_none()));
    assert!(edges_of(&s, visual).contains(&("dev".into(), "review".into(), false)));
}

#[gpui::test]
fn focus_handles_of_deleted_nodes_are_pruned(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    visual.refresh().unwrap();
    let canvas = on_board(&s, visual, |b| b.canvas.clone());
    assert!(
        canvas
            .read_with(visual, |c, _| c.focus_ids())
            .contains(&"fetch".to_string())
    );
    do_with(&s, visual, |m, cx| m.board_remove("fetch", cx));
    visual.refresh().unwrap();
    assert!(
        !canvas
            .read_with(visual, |c, _| c.focus_ids())
            .contains(&"fetch".to_string())
    );
}

#[gpui::test]
fn a_shortcut_with_enter_on_a_focused_card_is_not_swallowed(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    visual.refresh().unwrap();
    let canvas = on_board(&s, visual, |b| b.canvas.clone());
    let focus = canvas
        .read_with(visual, |c, _| c.card_focus("fetch"))
        .expect("a focus handle");
    visual.update(|window, cx| window.focus(&focus, cx));
    visual.simulate_keystrokes("cmd-enter");
    assert_eq!(on_board(&s, visual, |b| b.view.clone()), None);
    visual.simulate_keystrokes("enter");
    assert_eq!(
        on_board(&s, visual, |b| b.view.clone()),
        Some(InspectorView::Node("fetch".into()))
    );
}

#[gpui::test]
fn dragging_a_card_with_the_mouse_moves_it_past_two_pixels_and_a_press_is_a_click(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    visual.refresh().unwrap();
    let bounds = visual.debug_bounds("wf-node-fetch").unwrap();
    let start = bounds.center();
    // Down, a one pixel wobble, up: a click, which opens the inspector and moves nothing.
    let before = on_board(&s, visual, |b| {
        b.flow
            .nodes
            .iter()
            .find(|n| n.id == "fetch")
            .unwrap()
            .position
    });
    visual.simulate_mouse_down(start, gpui::MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(
        start + gpui::point(px(1.), px(1.)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    visual.simulate_mouse_up(start, gpui::MouseButton::Left, Modifiers::default());
    visual.run_until_parked();
    assert_eq!(
        on_board(&s, visual, |b| b.view.clone()),
        Some(InspectorView::Node("fetch".into()))
    );
    assert_eq!(
        on_board(&s, visual, |b| b
            .flow
            .nodes
            .iter()
            .find(|n| n.id == "fetch")
            .unwrap()
            .position),
        before
    );
    do_with(&s, visual, |m, cx| m.board_view(None, cx));
    visual.refresh().unwrap();
    let canvas = on_board(&s, visual, |b| b.canvas.clone());
    let zoom = canvas.read_with(visual, |c, _| c.view().zoom);
    // A real drag.
    let bounds = visual.debug_bounds("wf-node-fetch").unwrap();
    let start = bounds.center();
    visual.simulate_mouse_down(start, gpui::MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(
        start + gpui::point(px(30.), px(0.)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    visual.simulate_mouse_move(
        start + gpui::point(px(60.), px(0.)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    assert!(canvas.read_with(visual, |c, _| c.dragging_node()));
    visual.simulate_mouse_up(
        start + gpui::point(px(60.), px(0.)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    visual.run_until_parked();
    let after = on_board(&s, visual, |b| {
        b.flow
            .nodes
            .iter()
            .find(|n| n.id == "fetch")
            .unwrap()
            .position
    });
    assert!(
        (after.x - before.x - 60. / zoom).abs() < 0.5,
        "{after:?} {before:?} {zoom}"
    );
    assert_eq!(after.y, before.y);
    assert!(!canvas.read_with(visual, |c, _| c.dragging_node()));
    // A drag does not open the inspector.
    assert_eq!(on_board(&s, visual, |b| b.view.clone()), None);
}

#[gpui::test]
fn dragging_from_a_handle_draws_a_connection_and_letting_go_on_a_card_connects(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let mut w = ticket(json!({}));
    w.edges.retain(|e| !(e.from == "start" && e.to == "fetch"));
    let mut visual = open_board(&s, &w, cx);
    let visual = &mut visual;
    visual.refresh().unwrap();
    let target = visual.debug_bounds("wf-node-fetch").unwrap().center();
    // The handle is not there (nor pressable) until the pointer is over its card; then it can be
    // pressed on its outer half, which sticks out of the card.
    let card = visual.debug_bounds("wf-node-start").unwrap();
    assert!(visual.debug_bounds("wf-handle-start-out").is_none());
    visual.simulate_mouse_move(card.center(), None, Modifiers::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    let handle = visual
        .debug_bounds("wf-handle-start-out")
        .expect("shown on hover");
    let outer = handle.center() + gpui::point(handle.size.width / 4., px(0.));
    assert!(!card.contains(&outer));
    visual.simulate_mouse_move(outer, None, Modifiers::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("wf-handle-start-out").is_some());
    visual.simulate_mouse_down(outer, gpui::MouseButton::Left, Modifiers::default());
    visual.simulate_mouse_move(target, gpui::MouseButton::Left, Modifiers::default());
    let canvas = on_board(&s, visual, |b| b.canvas.clone());
    assert!(canvas.read_with(visual, |c, _| c.connecting()));
    visual.simulate_mouse_up(target, gpui::MouseButton::Left, Modifiers::default());
    visual.run_until_parked();
    assert!(edges_of(&s, visual).contains(&("start".into(), "fetch".into(), false)));
    assert!(!canvas.read_with(visual, |c, _| c.connecting()));
}

#[gpui::test]
fn hovering_an_unpicked_card_shows_its_loop_handle_and_it_starts_a_loop_connection(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let mut w = ticket(json!({}));
    w.edges.retain(|e| e.loop_spec.is_none());
    let mut visual = open_board(&s, &w, cx);
    let visual = &mut visual;
    visual.refresh().unwrap();
    let card = visual.debug_bounds("wf-node-fetch").unwrap();
    for handle in ["wf-handle-fetch-loop-out", "wf-handle-fetch-out"] {
        assert!(visual.debug_bounds(handle).is_none(), "{handle} before");
    }
    visual.simulate_mouse_move(card.center(), None, Modifiers::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    let handle = visual
        .debug_bounds("wf-handle-fetch-loop-out")
        .expect("the loop handle shows on hover");
    assert!(visual.debug_bounds("wf-handle-fetch-out").is_some());
    // Pressed on its outer half (under the card), it starts a connection that lands on a card.
    let outer = handle.center() + gpui::point(px(0.), handle.size.height / 4.);
    assert!(!card.contains(&outer));
    visual.simulate_mouse_move(outer, None, Modifiers::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    visual.simulate_mouse_down(outer, gpui::MouseButton::Left, Modifiers::default());
    let target = visual.debug_bounds("wf-node-dev").unwrap().center();
    visual.simulate_mouse_move(target, gpui::MouseButton::Left, Modifiers::default());
    let canvas = on_board(&s, visual, |b| b.canvas.clone());
    assert!(canvas.read_with(visual, |c, _| c.connecting()));
    visual.simulate_mouse_up(target, gpui::MouseButton::Left, Modifiers::default());
    visual.run_until_parked();
    assert!(!canvas.read_with(visual, |c, _| c.connecting()));
}

#[gpui::test]
fn an_if_branch_without_a_link_shows_its_name_beside_its_handle_while_hovered(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    do_with(&s, visual, |m, cx| m.board_add(NodeType::If, cx));
    let id = on_board(&s, visual, |b| {
        b.flow
            .nodes
            .iter()
            .find(|n| {
                matches!(
                    n.data.node.kind,
                    monocode_core::mono::workflows::model::NodeKind::If { .. }
                )
            })
            .map(|n| n.id.clone())
            .unwrap()
    });
    visual.refresh().unwrap();
    // Adding picks the card: let go of it, and move the pointer away.
    let label: &'static str = Box::leak(format!("wf-port-label-{id}-true").into_boxed_str());
    event(&s, visual, GraphEvent::PaneClick);
    visual.simulate_mouse_move(gpui::point(px(2.), px(2.)), None, Modifiers::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds(label).is_none());
    let card = visual
        .debug_bounds(Box::leak(format!("wf-node-{id}").into_boxed_str()))
        .unwrap()
        .center();
    visual.simulate_mouse_move(card, None, Modifiers::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds(label).is_some());
}

fn ask_loop(s: &Setup, visual: &mut VisualTestContext) {
    event(
        s,
        visual,
        GraphEvent::Connect {
            source: "review".into(),
            handle: None,
            target: "dev".into(),
            at: at(),
        },
    );
    assert!(visual.debug_bounds("wf-loop-ask").is_some());
}

#[gpui::test]
fn a_press_outside_the_new_loop_card_closes_it(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut w = ticket(json!({}));
    w.edges.retain(|e| e.loop_spec.is_none());
    let mut visual = open_board(&s, &w, cx);
    let visual = &mut visual;
    ask_loop(&s, visual);
    let scrim = visual.debug_bounds("wf-loop-scrim").expect("a scrim");
    let card = visual.debug_bounds("wf-loop-ask").unwrap();
    let outside = gpui::point(scrim.right() - px(4.), scrim.bottom() - px(4.));
    assert!(!card.contains(&outside));
    visual.simulate_click(outside, Default::default());
    visual.run_until_parked();
    assert!(visual.debug_bounds("wf-loop-ask").is_none());
    assert!(!edges_of(&s, visual).iter().any(|e| e.2));
}

#[gpui::test]
fn add_loop_after_the_target_was_deleted_adds_no_edge(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut w = ticket(json!({}));
    w.edges.retain(|e| e.loop_spec.is_none());
    let mut visual = open_board(&s, &w, cx);
    let visual = &mut visual;
    ask_loop(&s, visual);
    do_with(&s, visual, |m, cx| m.board_remove("dev", cx));
    do_with(&s, visual, |m, cx| m.board_confirm_loop(cx));
    assert!(!edges_of(&s, visual).iter().any(|e| e.2));
    assert!(on_board(&s, visual, |b| b.loop_ask.is_none()));
}

// ---- positions survive a save --------------------------------------------------------------

fn position_on_board(
    s: &Setup,
    visual: &mut VisualTestContext,
    id: &str,
) -> monocode_core::mono::workflows::board_model::Point {
    on_board(s, visual, |b| {
        b.flow.nodes.iter().find(|n| n.id == id).unwrap().position
    })
}

fn drag_to(s: &Setup, visual: &mut VisualTestContext, id: &str, x: f32, y: f32) {
    use monocode_core::mono::workflows::board_model::Point;
    event(
        s,
        visual,
        GraphEvent::Drag {
            id: id.into(),
            to: Point { x, y },
        },
    );
    event(s, visual, GraphEvent::Drop(id.into()));
}

/// Saves, leaves the board and opens it again from the stored workflow.
fn save_and_reopen(s: &Setup, visual: &mut VisualTestContext) {
    click(visual, "wf-board-save");
    visual.run_until_parked();
    assert!(!can_save(s, visual), "the board is clean after a save");
    let id = stored_first(s).id;
    click(visual, "mono-page-back");
    visual.run_until_parked();
    assert!(visual.debug_bounds("wf-board-leave").is_none());
    do_with(s, visual, |m, cx| {
        m.open_workflow_route(WfRoute::Board(id), cx)
    });
    settle(s, visual);
    assert!(!can_save(s, visual), "the reopened board is clean");
}

#[gpui::test]
fn dropping_a_moved_card_marks_the_board_changed_and_saveable(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    assert!(!on_board(&s, visual, |b| b.changed()));
    drag_to(&s, visual, "fetch", 500., 260.);
    assert_eq!(
        position_on_board(&s, visual, "fetch"),
        monocode_core::mono::workflows::board_model::Point { x: 500., y: 260. }
    );
    assert!(on_board(&s, visual, |b| b.changed()));
    assert!(can_save(&s, visual));
}

#[gpui::test]
fn a_moved_card_keeps_its_position_after_save_and_reopen(cx: &mut TestAppContext) {
    use monocode_core::mono::workflows::board_model::{Point, to_flow};
    // No layout marker stored: the case that used to fall back to the auto layout.
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({"ui": null})), cx);
    let visual = &mut visual;
    drag_to(&s, visual, "fetch", 500., 260.);
    assert!(can_save(&s, visual));
    save_and_reopen(&s, visual);
    let stored = stored_first(&s);
    assert!(stored.is_lr());
    let flow = to_flow(&stored);
    let on_disk = flow
        .nodes
        .iter()
        .find(|n| n.id == "fetch")
        .unwrap()
        .position;
    assert_eq!(on_disk, Point { x: 500., y: 260. });
    assert_eq!(
        position_on_board(&s, visual, "fetch"),
        Point { x: 500., y: 260. }
    );
}

#[gpui::test]
fn moving_a_for_each_frame_moves_its_children_and_survives_save_and_reopen(
    cx: &mut TestAppContext,
) {
    use monocode_core::mono::workflows::board_model::Point;
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({"ui": null})), cx);
    let visual = &mut visual;
    let abs = |s: &Setup, visual: &mut VisualTestContext, id: &str| {
        let frame = position_on_board(s, visual, "each");
        let own = position_on_board(s, visual, id);
        Point {
            x: frame.x + own.x,
            y: frame.y + own.y,
        }
    };
    let rel_dev = position_on_board(&s, visual, "dev");
    let rel_review = position_on_board(&s, visual, "review");
    let (dev0, review0) = (abs(&s, visual, "dev"), abs(&s, visual, "review"));
    let frame0 = position_on_board(&s, visual, "each");
    drag_to(&s, visual, "each", frame0.x + 120., frame0.y + 80.);
    // The children are relative to the frame: unchanged, and carried along on screen.
    assert_eq!(position_on_board(&s, visual, "dev"), rel_dev);
    assert_eq!(position_on_board(&s, visual, "review"), rel_review);
    let (dev1, review1) = (abs(&s, visual, "dev"), abs(&s, visual, "review"));
    assert_eq!((dev1.x - dev0.x, dev1.y - dev0.y), (120., 80.));
    assert_eq!((review1.x - review0.x, review1.y - review0.y), (120., 80.));
    assert!(can_save(&s, visual));
    save_and_reopen(&s, visual);
    assert_eq!(
        position_on_board(&s, visual, "each"),
        Point {
            x: frame0.x + 120.,
            y: frame0.y + 80.
        }
    );
    assert_eq!(position_on_board(&s, visual, "dev"), rel_dev);
    assert_eq!(position_on_board(&s, visual, "review"), rel_review);
    assert_eq!(abs(&s, visual, "dev"), dev1);
}

#[gpui::test]
fn a_card_dragged_with_the_mouse_keeps_its_position_after_a_real_save_click_and_reopen(
    cx: &mut TestAppContext,
) {
    use monocode_core::mono::workflows::board_model::to_flow;
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({"ui": null})), cx);
    let visual = &mut visual;
    let before = position_on_board(&s, visual, "fetch");
    let canvas = on_board(&s, visual, |b| b.canvas.clone());
    let zoom = canvas.read_with(visual, |c, _| c.view().zoom);
    let start = visual.debug_bounds("wf-node-fetch").unwrap().center();
    visual.simulate_mouse_down(start, gpui::MouseButton::Left, Modifiers::default());
    for dx in [30., 60., 90.] {
        visual.simulate_mouse_move(
            start + gpui::point(px(dx), px(dx / 3.)),
            gpui::MouseButton::Left,
            Modifiers::default(),
        );
    }
    visual.simulate_mouse_up(
        start + gpui::point(px(90.), px(30.)),
        gpui::MouseButton::Left,
        Modifiers::default(),
    );
    visual.run_until_parked();
    let moved = position_on_board(&s, visual, "fetch");
    assert!((moved.x - before.x - 90. / zoom).abs() < 0.5, "{moved:?}");
    assert!((moved.y - before.y - 30. / zoom).abs() < 0.5, "{moved:?}");
    assert!(can_save(&s, visual));
    save_and_reopen(&s, visual);
    let stored = stored_first(&s);
    let on_disk = to_flow(&stored)
        .nodes
        .iter()
        .find(|n| n.id == "fetch")
        .unwrap()
        .position;
    assert_eq!(on_disk, position_on_board(&s, visual, "fetch"));
    assert!((on_disk.x - moved.x).abs() < 0.11 && (on_disk.y - moved.y).abs() < 0.11);
}
