//! The inspector's "Available variables" list.
use super::board::BoardField;
use super::board_tests::*;
use super::graph::GraphEvent;
use super::tests::click;
use crate::monos::tests::setup;
use gpui::TestAppContext;
use monocode_core::mono::workflows::model::NodeKind;
use serde_json::json;

fn prompt_of(node: monocode_core::mono::workflows::model::Node) -> String {
    let NodeKind::Session { prompt, .. } = node.kind else {
        panic!()
    };
    prompt
}

#[gpui::test]
fn a_step_lists_its_variables_by_group_and_leaves_out_downstream_steps(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    event(&s, visual, GraphEvent::Click("dev".into()));
    for selector in [
        "wf-variables",
        "wf-variables-group:trigger",
        "wf-variables-group:inputs",
        "wf-variables-group:run",
        "wf-variables-group:loop:item",
        // The first step is upstream of the loop body; the next one is the previous round.
        "wf-variables-group:step:fetch",
        "wf-variables-group:step:review",
        "wf-var:{{inputs.project}}",
        "wf-var:{{run.round}}",
        "wf-var:{{item}}",
        "wf-var:{{fetch.tickets}}",
    ] {
        assert!(visual.debug_bounds(selector).is_some(), "{selector}");
    }
    // The first step has nothing upstream: no step group, and no output of a later step.
    event(&s, visual, GraphEvent::Click("fetch".into()));
    assert!(visual.debug_bounds("wf-variables-group:inputs").is_some());
    for selector in [
        "wf-variables-group:step:dev",
        "wf-variables-group:step:review",
        "wf-variables-group:step:report",
        "wf-variables-group:loop:item",
        "wf-var:{{dev.pr_url}}",
    ] {
        assert!(visual.debug_bounds(selector).is_none(), "{selector}");
    }
}

#[gpui::test]
fn clicking_a_variable_inserts_it_at_the_caret_of_the_prompt(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    event(&s, visual, GraphEvent::Click("review".into()));
    type_in(
        &s,
        visual,
        BoardField::Prompt("review".into()),
        "Check  now",
    );
    do_with(&s, visual, |m, cx| {
        let field = m.fields[&BoardField::Prompt("review".into()).key()].clone();
        field.update(cx, |f, cx| f.select_range(6..6, cx));
    });
    click_in_inspector(visual, "wf-var:{{dev.pr_url}}");
    assert_eq!(
        prompt_of(node_of(&s, visual, "review")),
        "Check {{dev.pr_url}} now"
    );
    // A second click goes right after the first insert.
    click_in_inspector(visual, "wf-var:{{inputs.project}}");
    assert_eq!(
        prompt_of(node_of(&s, visual, "review")),
        "Check {{dev.pr_url}}{{inputs.project}} now"
    );
}

#[gpui::test]
fn a_command_step_lists_variables_and_inserts_into_its_command(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    event(&s, visual, GraphEvent::Click("report".into()));
    type_in(&s, visual, BoardField::Command("report".into()), "echo ");
    assert!(
        visual
            .debug_bounds("wf-variables-group:step:each")
            .is_some()
    );
    click_in_inspector(visual, "wf-var:{{each.results}}");
    let NodeKind::Command { command, .. } = node_of(&s, visual, "report").kind else {
        panic!()
    };
    assert_eq!(command, "echo {{each.results}}");
}

#[gpui::test]
fn the_list_folds_away_and_comes_back(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    event(&s, visual, GraphEvent::Click("fetch".into()));
    assert!(visual.debug_bounds("wf-var:{{inputs.project}}").is_some());
    click(visual, "wf-variables-toggle");
    assert!(visual.debug_bounds("wf-var:{{inputs.project}}").is_none());
    // Still folded on another step; the heading stays so it can be opened again.
    event(&s, visual, GraphEvent::Click("review".into()));
    assert!(visual.debug_bounds("wf-variables-toggle").is_some());
    assert!(visual.debug_bounds("wf-var:{{inputs.project}}").is_none());
    click(visual, "wf-variables-toggle");
    assert!(visual.debug_bounds("wf-var:{{inputs.project}}").is_some());
}

#[gpui::test]
fn a_field_variable_leaves_the_caret_before_the_closing_braces(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    event(&s, visual, GraphEvent::Click("dev".into()));
    type_in(&s, visual, BoardField::Prompt("dev".into()), "Do ");
    click_in_inspector(visual, "wf-var:{{item.}}");
    do_with(&s, visual, |m, cx| {
        let field = m.fields[&BoardField::Prompt("dev".into()).key()].clone();
        field.update(cx, |f, cx| {
            assert_eq!(f.content.as_ref(), "Do {{item.}}");
            assert_eq!(f.selection_range(), 10..10);
            let _ = cx;
        });
    });
}

/// The byte ranges the field `spec` draws as chips; each one must also have been painted.
fn chips_of(
    s: &crate::monos::tests::Setup,
    visual: &mut gpui::VisualTestContext,
    spec: BoardField,
) -> Vec<std::ops::Range<usize>> {
    visual.run_until_parked();
    let mut out = Vec::new();
    do_with(s, visual, |m, cx| {
        let field = m.fields[&spec.key()].clone();
        out = field.update(cx, |f, _| {
            let runs: Vec<_> = f.highlight_runs().iter().map(|r| r.range.clone()).collect();
            // What the last paint drew, not only what was computed: at least one rectangle
            // per chip (a chip that wraps takes one per row).
            assert!(f.painted_chips().len() >= runs.len(), "{runs:?}");
            assert_eq!(f.painted_chips().is_empty(), runs.is_empty());
            runs
        });
    });
    out
}

#[gpui::test]
fn the_prompt_draws_each_variable_as_a_chip_and_follows_edits_and_inserts(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    event(&s, visual, GraphEvent::Click("review".into()));
    let prompt = BoardField::Prompt("review".into());
    let text = "Sửa {{trigger.item.title}} tại {{trigger.item.url}}";
    type_in(&s, visual, prompt.clone(), text);
    let first = text.find("{{").unwrap();
    let second = text.rfind("{{").unwrap();
    assert_eq!(
        chips_of(&s, visual, prompt.clone()),
        [
            first..first + "{{trigger.item.title}}".len(),
            second..second + "{{trigger.item.url}}".len()
        ]
    );
    // The stored text is exactly what was typed.
    assert_eq!(prompt_of(node_of(&s, visual, "review")), text);
    // An edit moves the chips.
    type_in(&s, visual, prompt.clone(), "x {{a}}");
    assert_eq!(chips_of(&s, visual, prompt.clone()), vec![2..7]);
    // Clicking an available variable adds a chip for it.
    do_with(&s, visual, |m, cx| {
        let field = m.fields[&prompt.key()].clone();
        field.update(cx, |f, cx| f.select_range(1..1, cx));
    });
    click_in_inspector(visual, "wf-var:{{dev.pr_url}}");
    assert_eq!(
        prompt_of(node_of(&s, visual, "review")),
        "x{{dev.pr_url}} {{a}}"
    );
    assert_eq!(chips_of(&s, visual, prompt), [1..15, 16..21]);
}

#[gpui::test]
fn only_templated_fields_draw_chips(cx: &mut TestAppContext) {
    let s = setup(cx);
    let mut visual = open_board(&s, &ticket(json!({})), cx);
    let visual = &mut visual;
    event(&s, visual, GraphEvent::Click("report".into()));
    type_in(
        &s,
        visual,
        BoardField::Command("report".into()),
        "echo {{each.results}}",
    );
    assert_eq!(
        chips_of(&s, visual, BoardField::Command("report".into())),
        vec![5..21]
    );
    type_in(&s, visual, BoardField::Title("report".into()), "Say {{x}}");
    assert!(chips_of(&s, visual, BoardField::Title("report".into())).is_empty());
}
