//! The session of a step beside the canvas in Runs mode: what a click opens, how it closes, its
//! width, and which session the app counts as shown.
use super::graph::GraphEvent;
use super::run_model_tests::{nr, run_of, session as session_node, workflow as wf};
use super::run_session::{SESSION_W, SESSION_W_MAX, SESSION_W_MIN, dragged_width};
use super::tests::{A, click, open_tab, put, settle};
use super::*;
use crate::monos::tests::{Setup, setup};
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::workflows::{model::WorkflowRun, store::update_runs};
use serde_json::json;

fn two_sessions() -> Workflow {
    wf(
        json!([
            {"id": "start", "type": "manual"},
            session_node("dev", json!({})),
            session_node("review", json!({})),
            {"id": "report", "type": "command", "project": "{{inputs.project}}", "command": "true"},
        ]),
        json!([
            {"from": "start", "to": "dev"},
            {"from": "dev", "to": "review"},
            {"from": "review", "to": "report"},
        ]),
    )
}

/// A session the app has, as a workflow run leaves them: the one the test shell has open.
fn app_session(s: &Setup, cx: &mut TestAppContext) -> i64 {
    s.window
        .update(cx, |shell, _, _| shell.workspace.active.unwrap())
        .unwrap()
}

fn open_run_with(s: &Setup, run: &WorkflowRun, cx: &mut TestAppContext) -> VisualTestContext {
    put(s, vec![two_sessions()]);
    update_runs(&s.workflows_dir(), &run.workflow_id, |_| {
        Ok((vec![run.clone()], ()))
    })
    .unwrap();
    open_tab(s, cx);
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    s.manager.update(&mut visual, |m, cx| {
        m.open_workflow_route(WfRoute::Run(A.into(), "run-1".into()), cx)
    });
    visual.run_until_parked();
    settle(s, &mut visual);
    visual
}

fn run_with_sessions(session: i64) -> WorkflowRun {
    run_of(
        &two_sessions(),
        "running",
        json!({}),
        json!([
            nr("start", "", "done", json!({})),
            nr(
                "dev",
                "",
                "running",
                json!({"sessionId": session.to_string()})
            ),
            nr("review", "", "pending", json!({})),
            nr("report", "", "pending", json!({})),
        ]),
    )
}

fn canvas(s: &Setup, visual: &mut VisualTestContext) -> gpui::Entity<super::graph::GraphCanvas> {
    s.manager
        .read_with(visual, |m, _| m.wf.run.canvas.clone().expect("a canvas"))
}

fn hosted(s: &Setup, visual: &mut VisualTestContext) -> Option<i64> {
    s.manager
        .read_with(visual, |m, _| m.workflow_hosted_session())
}

#[gpui::test]
fn clicking_a_started_session_card_shows_its_view_in_place_of_the_inspector(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let visual = &mut open_run_with(&s, &run_with_sessions(session), cx);
    // Nothing was clicked: the inspector shows and no session is on screen.
    assert!(visual.debug_bounds("wf-details").is_some());
    assert!(visual.debug_bounds("wf-session-column").is_none());
    assert_eq!(hosted(&s, visual), None);

    click(visual, "wf-node-dev");
    settle(&s, visual);
    assert!(visual.debug_bounds("wf-session-column").is_some());
    assert!(visual.debug_bounds("wf-session-bar").is_some());
    assert!(visual.debug_bounds("wf-session-status").is_some());
    assert!(visual.debug_bounds("wf-session-line").is_some());
    assert!(visual.debug_bounds("workflow-session-chat").is_some());
    assert!(visual.debug_bounds("wf-details").is_none());
    // The shell counts it as shown, and the column is the 580 px default.
    assert_eq!(hosted(&s, visual), Some(session));
    let column = visual.debug_bounds("wf-session-column").unwrap();
    assert_eq!(column.size.width, px(SESSION_W));
    let graph = visual.debug_bounds("wf-graph").unwrap();
    assert!(graph.right() <= column.left() + px(1.));
}

#[gpui::test]
fn a_card_that_is_not_a_started_session_shows_the_inspector(cx: &mut TestAppContext) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let visual = &mut open_run_with(&s, &run_with_sessions(session), cx);
    click(visual, "wf-node-dev");
    assert!(visual.debug_bounds("wf-session-column").is_some());
    // A session step that has not started, and cards of other kinds, bring the inspector back.
    for card in ["review|", "report|", "start|"] {
        click(visual, "wf-node-dev");
        assert!(visual.debug_bounds("wf-session-column").is_some(), "{card}");
        // The card may be under the column on a small window: the canvas hears the pick directly.
        canvas(&s, visual).update(visual, |_, cx| cx.emit(GraphEvent::Select(card.into())));
        settle(&s, visual);
        assert!(visual.debug_bounds("wf-session-column").is_none(), "{card}");
        assert!(visual.debug_bounds("wf-details").is_some(), "{card}");
        assert_eq!(hosted(&s, visual), None, "{card}");
    }
}

#[gpui::test]
fn esc_and_the_close_button_return_to_the_inspector(cx: &mut TestAppContext) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let visual = &mut open_run_with(&s, &run_with_sessions(session), cx);
    // The app binds Escape to `DismissMenu` in the Workspace context; the real binding is used,
    // so what closes the session is what the user's key does.
    cx.update(crate::shell::bind_keys);
    click(visual, "wf-node-dev");
    assert!(visual.debug_bounds("wf-session-column").is_some());
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    settle(&s, visual);
    assert!(visual.debug_bounds("wf-session-column").is_none());
    assert!(
        visual.debug_bounds("workflows-view").is_some(),
        "Esc does not leave the Workflows view"
    );
    assert_eq!(
        s.manager.read_with(visual, |m, _| m.wf.route.clone()),
        Some(WfRoute::Run(A.into(), "run-1".into()))
    );
    assert!(visual.debug_bounds("wf-details").is_some());
    assert_eq!(hosted(&s, visual), None);
    // The card stays picked: clicking it again opens the session again, and Close closes it.
    click(visual, "wf-node-dev");
    assert!(visual.debug_bounds("wf-session-column").is_some());
    assert_eq!(hosted(&s, visual), Some(session));
    click(visual, "wf-session-close");
    settle(&s, visual);
    assert!(visual.debug_bounds("wf-session-column").is_none());
    assert!(visual.debug_bounds("wf-details").is_some());
    assert_eq!(hosted(&s, visual), None);
}

#[gpui::test]
fn the_shells_dismiss_closes_the_session_before_anything_else(cx: &mut TestAppContext) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let visual = &mut open_run_with(&s, &run_with_sessions(session), cx);
    click(visual, "wf-node-dev");
    assert!(visual.debug_bounds("wf-session-column").is_some());
    let closed =
        visual.update(|window, cx| s.manager.update(cx, |m, cx| m.dismiss_settings(window, cx)));
    assert!(closed, "the key is consumed by the session column");
    assert!(!s.manager.read_with(visual, |m, _| m.run_session_open()));
    // With no session shown, the same key goes on to the board, as before.
    let board =
        visual.update(|window, cx| s.manager.update(cx, |m, cx| m.dismiss_settings(window, cx)));
    assert!(board);
}

#[gpui::test]
fn a_session_that_cannot_be_resolved_closes_the_column_and_is_not_looked_up_again(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let visual = &mut open_run_with(&s, &run_with_sessions(session), cx);
    click(visual, "wf-node-dev");
    assert_eq!(hosted(&s, visual), Some(session));
    // The node goes on in a session the app does not have: the column does not keep showing the
    // previous one, and later looks do not ask the store again.
    s.manager.update(visual, |m, cx| {
        let run = m.wf.run.run.as_mut().unwrap();
        run.nodes
            .iter_mut()
            .find(|n| n.node_id == "dev")
            .unwrap()
            .session_id = Some("not-a-session".into());
        m.run_page_rebuild(cx);
    });
    assert_eq!(hosted(&s, visual), None);
    assert!(!s.manager.read_with(visual, |m, _| m.run_session_open()));
    s.manager.update(visual, |m, cx| m.run_page_rebuild(cx));
    assert_eq!(hosted(&s, visual), None);
}

#[gpui::test]
fn the_bar_names_a_session_of_a_card_with_several_and_stops_a_running_step(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let run = run_of(
        &two_sessions(),
        "running",
        json!({}),
        json!([nr(
            "dev",
            "",
            "running",
            json!({
                "sessionId": session.to_string(), "round": 2,
                "history": [{"round": 1, "status": "done", "sessionId": "old-round"}]})
        ),]),
    );
    let visual = &mut open_run_with(&s, &run, cx);
    click(visual, "wf-node-dev");
    // The current session of a second round says so, and a running step can be stopped.
    assert!(visual.debug_bounds("wf-session-name").is_some());
    assert!(visual.debug_bounds("wf-session-stop").is_some());
    // A card with one session has no name.
    let single = run_with_sessions(session);
    s.manager.update(visual, |m, cx| {
        m.wf.run.run = Some(single);
        m.run_page_rebuild(cx);
    });
    settle(&s, visual);
    assert!(visual.debug_bounds("wf-session-name").is_none());
    assert!(visual.debug_bounds("wf-session-stop").is_some());
    // A step that is over has nothing to stop.
    let done = run_of(
        &two_sessions(),
        "done",
        json!({}),
        json!([nr(
            "dev",
            "",
            "done",
            json!({"sessionId": session.to_string()})
        )]),
    );
    s.manager.update(visual, |m, cx| {
        m.wf.run.run = Some(done);
        m.run_page_rebuild(cx);
    });
    settle(&s, visual);
    assert!(visual.debug_bounds("wf-session-bar").is_some());
    assert!(visual.debug_bounds("wf-session-stop").is_none());
}

#[gpui::test]
fn the_session_is_not_shown_once_the_page_is_left(cx: &mut TestAppContext) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let visual = &mut open_run_with(&s, &run_with_sessions(session), cx);
    click(visual, "wf-node-dev");
    assert_eq!(hosted(&s, visual), Some(session));
    s.manager.update(visual, |m, cx| {
        m.workflows_view_shown(false, cx);
    });
    assert_eq!(hosted(&s, visual), None);
}

#[gpui::test]
fn the_shell_counts_the_boards_session_as_shown(cx: &mut TestAppContext) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let visual = &mut open_run_with(&s, &run_with_sessions(session), cx);
    click(visual, "wf-node-dev");
    settle(&s, visual);
    // The chat is on screen although it is in no tab: its history is loaded and visible.
    let loaded = s
        .window
        .read_with(visual, |shell, cx| {
            shell
                .mono_session_entity(session)
                .unwrap()
                .read(cx)
                .history_loaded()
        })
        .unwrap();
    assert!(loaded, "a session the board shows loads its history");
}

#[gpui::test]
fn an_open_session_button_of_the_page_shows_a_session_of_the_run_with_a_shared_or_remote_id(
    cx: &mut TestAppContext,
) {
    // The desktop database layout: a session's persisted id is a string, not its number.
    let s = crate::monos::tests::setup_with(cx, true);
    let session = app_session(&s, cx);
    let (shared, remote, remote_local) = {
        let db = s.store.lock().unwrap();
        let shared = db.persisted_session_id(session).unwrap();
        let cloud = monocode_core::cloud_sessions::CloudRef::sandbox("sbx-1");
        let project = monocode_core::store::pending_cloud_project(
            "/Users/me/widgets",
            &cloud,
            "/workspaces/widgets",
        );
        let local = db
            .create_pending_cloud_session("claude", project)
            .unwrap()
            .id;
        (
            shared.clone(),
            db.persisted_session_id(local).unwrap(),
            local,
        )
    };
    assert_ne!(shared, session.to_string(), "a shared id is not the number");
    assert!(remote.starts_with("remote:"), "{remote}");
    let run = run_of(
        &two_sessions(),
        "done",
        json!({}),
        json!([nr(
            "dev",
            "",
            "done",
            json!({"sessionId": shared, "round": 2,
                "history": [{"round": 1, "status": "done", "sessionId": remote}]})
        ),]),
    );
    let visual = &mut open_run_with(&s, &run, cx);
    // A round's cloud session resolves through its remote id, and shows beside the canvas.
    s.manager
        .update(visual, |m, cx| m.open_run_session(&remote, cx));
    settle(&s, visual);
    assert_eq!(
        s.manager.read_with(visual, |m, _| m.wf.page_notice.clone()),
        None
    );
    assert_eq!(hosted(&s, visual), Some(remote_local));
    // So does the current session, by its shared-database id.
    s.manager
        .update(visual, |m, cx| m.open_run_session(&shared, cx));
    settle(&s, visual);
    assert_eq!(
        s.manager.read_with(visual, |m, _| m.wf.page_notice.clone()),
        None
    );
    assert_eq!(hosted(&s, visual), Some(session));
    assert!(visual.debug_bounds("wf-session-column").is_some());
    // An id nobody has says so and shows nothing.
    s.manager
        .update(visual, |m, cx| m.open_run_session("remote:gone:-1", cx));
    assert_eq!(
        s.manager
            .read_with(visual, |m, _| m.wf.page_notice.clone())
            .as_deref(),
        Some("Could not open this session.")
    );
}

#[test]
fn the_worktree_line_says_the_base_branch_else_the_short_commit() {
    let mut run = run_of(&two_sessions(), "done", json!({}), json!([]));
    assert_eq!(
        super::run_page::worktree_base(&run, "0123456789abcdef"),
        "01234567"
    );
    run.definition.workspace.base_branch = Some(" develop ".into());
    assert_eq!(
        super::run_page::worktree_base(&run, "0123456789abcdef"),
        "develop"
    );
}

#[gpui::test]
fn the_app_can_ask_for_a_step_session_before_its_run_is_read(cx: &mut TestAppContext) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let run = run_with_sessions(session);
    put(&s, vec![two_sessions()]);
    update_runs(&s.workflows_dir(), &run.workflow_id, |_| {
        Ok((vec![run.clone()], ()))
    })
    .unwrap();
    open_tab(&s, cx);
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    // As a notice does: the board opens on the run with the card picked and its session shown.
    s.manager.update(visual, |m, cx| {
        m.workflow_show_step(A, "run-1", &session.to_string(), session, cx)
    });
    visual.run_until_parked();
    settle(&s, visual);
    assert_eq!(hosted(&s, visual), Some(session));
    assert!(visual.debug_bounds("wf-session-column").is_some());
    assert_eq!(
        s.manager
            .read_with(visual, |m, _| m.wf.run.selection.clone())
            .as_deref(),
        Some("dev|")
    );
}

#[test]
fn the_width_follows_the_drag_within_its_limits() {
    // The column is on the right: dragging left widens it.
    assert_eq!(dragged_width(580., 1000., 900.), 680.);
    assert_eq!(dragged_width(580., 1000., 1300.), SESSION_W_MIN);
    assert_eq!(dragged_width(580., 1000., 0.), SESSION_W_MAX);
}

#[gpui::test]
fn the_dragged_width_is_remembered(cx: &mut TestAppContext) {
    let s = setup(cx);
    let session = app_session(&s, cx);
    let visual = &mut open_run_with(&s, &run_with_sessions(session), cx);
    click(visual, "wf-node-dev");
    let handle = visual.debug_bounds("wf-session-resize").unwrap();
    visual.simulate_mouse_down(handle.center(), gpui::MouseButton::Left, Default::default());
    let to = gpui::point(handle.center().x - px(100.), handle.center().y);
    visual.simulate_mouse_move(to, gpui::MouseButton::Left, Default::default());
    visual.simulate_mouse_up(to, gpui::MouseButton::Left, Default::default());
    settle(&s, visual);
    let column = visual.debug_bounds("wf-session-column").unwrap();
    assert_eq!(column.size.width, px(SESSION_W + 100.));
    assert_eq!(
        s.store
            .lock()
            .unwrap()
            .setting("native-workflow-session-width")
            .unwrap()
            .as_deref(),
        Some("680")
    );
}
