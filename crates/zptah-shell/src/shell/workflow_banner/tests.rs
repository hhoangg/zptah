//! The banner of a "Wait for me" step, over the real host and a test shell. No provider runs:
//! a chat step only gets its prompt in the composer, and the tests set the conversation busy and
//! finish its turn themselves.
use crate::monos::tests::{Setup, setup};
use crate::workflows::{WaitChoice, WaitNotice, Workflows};
use gpui::{Entity, TestAppContext};
use monocode_core::mono::workflows::{
    engine::start_run,
    model::{CallerKind, NodeStatus, RunCaller, RunStatus, Workflow, WorkflowRun},
    ordered::Json,
    parse::parse_workflow,
    store::load_runs,
};
use serde_json::json;
use std::time::Duration;

const WF: &str = "wf-abcd1234";

fn workflows_of(s: &Setup, cx: &mut TestAppContext) -> Entity<Workflows> {
    s.window
        .update(cx, |shell, _, _| shell.workflows().expect("workflows"))
        .unwrap()
}

/// A chat session in the project that no step runs.
fn session_of(s: &Setup, cx: &mut TestAppContext) -> i64 {
    s.window
        .update(cx, |shell, _, cx| {
            let summary = crate::runtime::locked(&shell.store)
                .unwrap()
                .create("claude", &s.project)
                .unwrap();
            let id = summary.id;
            shell.add(summary, cx);
            id
        })
        .unwrap()
}

fn notice(id: i64) -> WaitNotice {
    WaitNotice {
        session_id: id.to_string(),
        workflow: "Ship it".into(),
        step: "review".into(),
    }
}

#[gpui::test]
fn a_waiting_step_shows_a_banner_in_a_chat_and_tells_the_user(cx: &mut TestAppContext) {
    let s = setup(cx);
    let workflows = workflows_of(&s, cx);
    let host = cx.update(|cx| workflows.update(cx, |w, cx| w.workflow_host(cx)));
    let id = session_of(&s, cx);
    host.wait_for_user(notice(id));
    cx.run_until_parked();
    let banner = cx.update(|cx| workflows.read(cx).wait_banner(id));
    assert_eq!(
        banner.map(|b| (b.workflow, b.step)),
        Some(("Ship it".into(), "review".into()))
    );
    let notices = cx.update(|cx| workflows.read(cx).needs_you());
    assert!(
        notices.contains(&(id, "Workflow Ship it - step review needs you".into())),
        "{notices:?}"
    );
    // It is drawn at the top of the session, with both buttons.
    s.window
        .update(cx, |shell, window, cx| {
            shell.activate_session(id, window, cx)
        })
        .unwrap();
    let visual = &mut gpui::VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    for part in [
        "workflow-wait-banner",
        "workflow-wait-continue",
        "workflow-wait-fail",
    ] {
        assert!(visual.debug_bounds(part).is_some(), "{part}");
    }
    // The step is over (Stop, an answer, a timeout): the banner goes.
    host.wait_over(&id.to_string());
    visual.run_until_parked();
    assert!(visual.debug_bounds("workflow-wait-banner").is_none());
}

#[gpui::test]
fn a_banner_button_for_a_step_that_is_gone_only_removes_the_banner(cx: &mut TestAppContext) {
    let s = setup(cx);
    let workflows = workflows_of(&s, cx);
    let host = cx.update(|cx| workflows.update(cx, |w, cx| w.workflow_host(cx)));
    let id = session_of(&s, cx);
    host.wait_for_user(notice(id));
    cx.run_until_parked();
    for choice in [WaitChoice::Continue, WaitChoice::Fail] {
        s.window
            .update(cx, |shell, _, cx| {
                shell.workflow_answer_wait(id, choice, cx)
            })
            .unwrap();
    }
    assert!(cx.update(|cx| workflows.read(cx).wait_banner(id)).is_none());
}

/// A scheduled or event run starts without the Workflows page ever opening, so the catalog must
/// know the app's projects from the shell itself: at startup and after every change to them.
#[gpui::test]
fn the_catalog_knows_the_apps_projects_without_the_workflows_page(cx: &mut TestAppContext) {
    use monocode_core::mono::workflows::models::resolve_app_project;
    let s = setup(cx);
    let name = std::path::Path::new(&s.project)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let added = "/wf-sync-fixture/uniquely-named-project".to_string();
    s.window
        .update(cx, |shell, _, cx| {
            // At startup: the open project resolves by its folder name.
            shell.sync_workflow_projects();
            assert_eq!(resolve_app_project(&name), s.project);
            // A project added later is known once the state is saved, as every change does.
            shell.workspace.projects.push(added.clone());
            shell.save_state(cx);
            assert_eq!(resolve_app_project("uniquely-named-project"), added);
        })
        .unwrap();
}

// --- a chat step that waits for the user -------------------------------------------------------

fn definition(s: &Setup) -> Workflow {
    let def = json!({
        "id": WF, "name": "Ship it", "inputs": {"repo": {"type": "project"}},
        "inputValues": {"repo": s.project},
        "nodes": [
            {"id": "start", "type": "manual"},
            {"id": "ship", "type": "session", "project": "{{inputs.repo}}", "prompt": "/ship",
             "checkout": "root", "mode": "waitForMe"},
        ],
        "edges": [{"from": "start", "to": "ship"}],
        "enabled": true, "createdAt": 0,
    });
    parse_workflow(&Json::from(&def)).expect("a workflow")
}

fn start(s: &Setup, cx: &mut TestAppContext, def: &Workflow) -> Entity<Workflows> {
    let workflows = workflows_of(s, cx);
    let run: WorkflowRun = start_run(
        def,
        RunCaller::new(CallerKind::Manual, "start"),
        1_000,
        "run-1",
    );
    assert!(cx.update(|cx| workflows.update(cx, |w, cx| w.start_run(run, cx))));
    cx.run_until_parked();
    workflows
}

fn run_of(workflows: &Entity<Workflows>, cx: &mut TestAppContext) -> WorkflowRun {
    let dir = cx.update(|cx| workflows.read(cx).dir().clone());
    load_runs(&dir, WF).unwrap().remove(0)
}

fn ship_session(workflows: &Entity<Workflows>, cx: &mut TestAppContext) -> i64 {
    run_of(workflows, cx)
        .nodes
        .iter()
        .find(|n| n.node_id == "ship")
        .and_then(|n| n.session_id.clone())
        .expect("the step started a session")
        .parse()
        .expect("an unshared store keeps the plain id")
}

fn ship_status(workflows: &Entity<Workflows>, cx: &mut TestAppContext) -> NodeStatus {
    run_of(workflows, cx)
        .nodes
        .iter()
        .find(|n| n.node_id == "ship")
        .unwrap()
        .status
}

/// A turn of the step's conversation starts (`busy`) or ends, and the watch notices.
fn turn(s: &Setup, cx: &mut TestAppContext, id: i64, busy: bool) {
    let view = s
        .window
        .update(cx, |shell, _, _| {
            shell.mono_session_entity(id).expect("the session")
        })
        .unwrap();
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            if busy {
                view.busy = true;
            } else {
                view.finish_for_test("Ready");
            }
            cx.emit(crate::conversation::SessionChanged);
            cx.notify();
        })
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_secs(15));
    cx.run_until_parked();
}

/// Lets the board draw, so what is clicked is where it is drawn.
fn settle(visual: &mut gpui::VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.refresh().unwrap();
        visual.update(|_, _| {});
    }
    visual.run_until_parked();
}

fn click(visual: &mut gpui::VisualTestContext, selector: &'static str) {
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not on screen"));
    visual.simulate_click(bounds.center(), Default::default());
    visual.run_until_parked();
}

/// A step that waits for the user after its first turn, with the board open on its session.
fn waiting_step_on_the_board(
    s: &Setup,
    cx: &mut TestAppContext,
) -> (Entity<Workflows>, i64, gpui::VisualTestContext) {
    let def = definition(s);
    let workflows = workflows_of(s, cx);
    let dir = cx.update(|cx| workflows.read(cx).dir().clone());
    monocode_core::mono::workflows::store::update_workflows(&dir, |_| Ok((vec![def.clone()], ())))
        .unwrap();
    let workflows = start(s, cx, &def);
    let id = ship_session(&workflows, cx);
    turn(s, cx, id, true);
    turn(s, cx, id, false);
    assert_eq!(ship_status(&workflows, cx), NodeStatus::WaitingForUser);
    // As a "needs you" notice does: the board opens on the run with the session shown.
    s.window
        .update(cx, |shell, window, cx| {
            assert!(shell.open_workflow_step(id, window, cx));
        })
        .unwrap();
    let mut visual = gpui::VisualTestContext::from_window(s.window.into(), cx);
    settle(&mut visual);
    (workflows, id, visual)
}

#[gpui::test]
fn continue_during_a_running_turn_keeps_the_banner_until_the_turn_ends(cx: &mut TestAppContext) {
    let s = setup(cx);
    let workflows = start(&s, cx, &definition(&s));
    let id = ship_session(&workflows, cx);
    turn(&s, cx, id, true);
    turn(&s, cx, id, false);
    assert_eq!(ship_status(&workflows, cx), NodeStatus::WaitingForUser);
    let banner = cx.update(|cx| workflows.read(cx).wait_banner(id)).unwrap();
    assert!(!banner.turn_running);
    // The user chats on, then presses Continue while the turn still runs.
    turn(&s, cx, id, true);
    s.window
        .update(cx, |shell, _, cx| {
            shell.workflow_answer_wait(id, WaitChoice::Continue, cx)
        })
        .unwrap();
    cx.run_until_parked();
    let banner = cx.update(|cx| workflows.read(cx).wait_banner(id)).unwrap();
    assert!(banner.turn_running, "the banner says it waits for the turn");
    assert_eq!(ship_status(&workflows, cx), NodeStatus::WaitingForUser);
    // Neither button does anything now: another press finds nothing to answer.
    s.window
        .update(cx, |shell, _, cx| {
            shell.workflow_answer_wait(id, WaitChoice::Fail, cx)
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(ship_status(&workflows, cx), NodeStatus::WaitingForUser);
    assert_eq!(run_of(&workflows, cx).status, RunStatus::Running);
    // The turn ends: the step takes its outputs and the banner goes.
    turn(&s, cx, id, false);
    assert_eq!(run_of(&workflows, cx).status, RunStatus::Done);
    assert!(cx.update(|cx| workflows.read(cx).wait_banner(id)).is_none());
}

#[gpui::test]
fn a_notice_opens_the_board_on_the_step_not_a_tab(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (_, id, mut visual) = waiting_step_on_the_board(&s, cx);
    for part in [
        "wf-session-column",
        "wf-session-bar",
        "wf-session-continue",
        "wf-session-fail",
        "workflow-session-chat",
    ] {
        assert!(visual.debug_bounds(part).is_some(), "{part}");
    }
    // The in-session banner is for sessions opened in a tab; the board has the step bar instead.
    assert!(visual.debug_bounds("workflow-wait-banner").is_none());
    s.window
        .update(&mut visual, |shell, _, cx| {
            assert_eq!(
                shell.active_app_view,
                Some(crate::shell::app_views::AppView::Workflows)
            );
            assert!(!shell.workspace.tabs.contains(&id), "no tab was opened");
            assert!(!shell.sidebar_session_ids(cx).contains(&id));
        })
        .unwrap();
}

#[gpui::test]
fn the_step_bars_continue_ends_the_wait_as_the_banners_did(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (workflows, id, mut visual) = waiting_step_on_the_board(&s, cx);
    click(&mut visual, "wf-session-continue");
    visual.run_until_parked();
    assert_eq!(run_of(&workflows, cx).status, RunStatus::Done);
    assert!(cx.update(|cx| workflows.read(cx).wait_banner(id)).is_none());
}

#[gpui::test]
fn the_step_bars_fail_step_fails_the_step_as_the_banners_did(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (workflows, id, mut visual) = waiting_step_on_the_board(&s, cx);
    click(&mut visual, "wf-session-fail");
    visual.run_until_parked();
    assert_eq!(run_of(&workflows, cx).status, RunStatus::Failed);
    assert!(cx.update(|cx| workflows.read(cx).wait_banner(id)).is_none());
}

#[gpui::test]
fn the_step_bars_buttons_are_off_while_the_turn_runs(cx: &mut TestAppContext) {
    let s = setup(cx);
    let (workflows, id, mut visual) = waiting_step_on_the_board(&s, cx);
    // Continue was pressed while the turn still runs: the step waits for it to end.
    turn(&s, cx, id, true);
    s.window
        .update(&mut visual, |shell, _, cx| {
            shell.workflow_answer_wait(id, WaitChoice::Continue, cx)
        })
        .unwrap();
    settle(&mut visual);
    assert!(
        cx.update(|cx| workflows.read(cx).wait_banner(id))
            .unwrap()
            .turn_running
    );
    // A press now does nothing: the step is still waiting.
    click(&mut visual, "wf-session-fail");
    assert_eq!(ship_status(&workflows, cx), NodeStatus::WaitingForUser);
    assert_eq!(run_of(&workflows, cx).status, RunStatus::Running);
}
