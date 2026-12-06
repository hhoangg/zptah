//! The Workflows app view: its sidebar entries, and the sidebar, catalog and title tabs that never
//! list a session a workflow started for a step.
use super::*;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};

/// `classic` + `rail`: full rail, compact rail; `!classic`: the new layout.
fn setup(cx: &mut TestAppContext, classic: bool, rail: bool) -> (WindowHandle<Shell>, i64) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (window, _, session) = super::tests::window(cx);
    cx.simulate_window_resize(window.into(), gpui::size(px(1500.), px(900.)));
    window
        .update(cx, |shell, window, cx| {
            shell.workspace.classic_layout = classic;
            shell.workspace.sidebar_visible = true;
            shell.workspace.project_rail_open = rail;
            shell.workspace.right_panel_open = false;
            // Workflows is hidden by default (Beta); these tests need its entry.
            shell.workspace.sidebar_workflows_visible = true;
            shell.open(session, window, cx);
            shell.layout_changed(cx);
        })
        .unwrap();
    cx.run_until_parked();
    (window, session)
}

const LAYOUTS: [(&str, bool, bool, &str); 3] = [
    ("new layout", false, true, "sidebar-navigation-Workflows"),
    ("full rail", true, true, "sidebar-navigation-Workflows"),
    ("compact rail", true, false, "rail-workflows"),
];

fn shown(window: WindowHandle<Shell>, visual: &mut VisualTestContext) -> bool {
    window
        .read_with(visual, |shell, _| {
            shell.active_app_view == Some(app_views::AppView::Workflows)
        })
        .unwrap()
}

#[gpui::test]
fn the_sidebar_entry_opens_the_workflows_page_in_every_layout(cx: &mut TestAppContext) {
    for (name, classic, rail, selector) in LAYOUTS {
        let (window, _) = setup(cx, classic, rail);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        assert!(!shown(window, visual), "{name}");
        let entry = visual.debug_bounds(selector).expect(name);
        visual.simulate_click(entry.center(), Default::default());
        visual.run_until_parked();
        visual.refresh().unwrap();
        assert!(shown(window, visual), "{name}");
        assert!(visual.debug_bounds("workflows-view").is_some(), "{name}");
        assert_eq!(app_views::AppView::Workflows.label(), "Workflows");
        assert_eq!(app_views::AppView::Workflows.icon(), "zap");
    }
}

#[gpui::test]
fn the_workflows_entry_has_a_visibility_toggle_and_no_automations_entry_remains(
    cx: &mut TestAppContext,
) {
    let (window, _) = setup(cx, false, true);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .read_with(visual, |shell, _| {
            let labels: Vec<String> = shell
                .sidebar_options_menu_items()
                .into_iter()
                .filter_map(|item| match item {
                    MenuItem::Action(action) => Some(action.label.to_string()),
                    _ => None,
                })
                .collect();
            assert!(
                labels.iter().any(|label| label == "Workflows"),
                "{labels:?}"
            );
            assert!(
                !labels.iter().any(|label| label == "Automations"),
                "{labels:?}"
            );
        })
        .unwrap();
}

fn step_mark(run: &str) -> monocode_core::store::WorkflowStepMark {
    monocode_core::store::WorkflowStepMark {
        workflow_id: "wf-aaaaaaaa".into(),
        run_id: run.into(),
        node_id: "dev".into(),
    }
}

#[gpui::test]
fn a_marked_step_session_is_in_no_sidebar_or_title_tab_and_an_unmarked_old_one_still_is(
    cx: &mut TestAppContext,
) {
    let (window, saved, _) = super::tests::window(cx);
    window
        .update(cx, |shell, window, cx| {
            shell.open(saved, window, cx);
            // A second session, that no run marked: one an older run (or the user) made.
            let mut summary = locked(&shell.store)
                .unwrap()
                .create_with_surface(
                    "claude",
                    &shell.workspace.project.clone(),
                    monocode_core::surface::Surface::Chat,
                )
                .unwrap();
            summary.has_messages = true;
            let other = summary.id;
            shell.add(summary, cx);
            let tab = TitleTab::Session(shell.workspace.tab_of(saved).unwrap());
            let listed =
                |shell: &Shell, id: i64, cx: &App| shell.sidebar_session_ids(cx).contains(&id);
            assert!(listed(shell, saved, cx));
            assert!(listed(shell, other, cx));
            assert!(shell.visible_tabs(cx).contains(&tab));
            // A run started `saved` for a step: it is in no list, the title tabs included (the
            // phone and web catalog is checked beside its own tests, in `mobile_host`).
            shell.workflow_step_started(saved, &saved.to_string(), step_mark("run-1"), cx);
            assert!(!listed(shell, saved, cx));
            assert!(!shell.visible_tabs(cx).contains(&tab));
            // A session that was not marked (started before the mark existed) shows as before.
            assert!(listed(shell, other, cx));
            assert!(shell.is_workflow_step(saved));
            assert!(!shell.is_workflow_step(other));
        })
        .unwrap();
}

#[gpui::test]
fn the_mark_is_read_back_from_the_store_at_startup_with_no_run_file_left(cx: &mut TestAppContext) {
    let (window, saved, _) = super::tests::window(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    // The mark is in the store; no workflow or run file names the session (a pruned run).
    window
        .update(visual, |shell, _, _| {
            let db = locked(&shell.store).unwrap();
            let persisted = db.persisted_session_id(saved).unwrap();
            db.mark_workflow_step_session(&persisted, &step_mark("pruned-run"))
                .unwrap();
        })
        .unwrap();
    assert!(
        !window
            .read_with(visual, |s, _| s.is_workflow_step(saved))
            .unwrap()
    );
    window
        .update(visual, |shell, _, cx| shell.load_workflow_steps(cx))
        .unwrap();
    visual.run_until_parked();
    window
        .read_with(visual, |shell, cx| {
            assert!(shell.is_workflow_step(saved));
            assert!(!shell.sidebar_session_ids(cx).contains(&saved));
            let step = shell.workflow_steps.get(&saved).unwrap();
            assert_eq!(step.mark, step_mark("pruned-run"));
            assert_eq!(step.persisted, saved.to_string());
        })
        .unwrap();
}

#[gpui::test]
fn opening_a_step_session_from_anywhere_goes_to_the_board_and_never_to_a_tab(
    cx: &mut TestAppContext,
) {
    let (window, saved, blank) = super::tests::window(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |shell, window, cx| {
            shell.workflow_step_started(blank, &blank.to_string(), step_mark("run-1"), cx);
            let active = shell.workspace.active;
            let tabs = shell.workspace.tabs.clone();
            // Search, the Inbox's related threads and the agent API all end in `open`.
            shell.open(blank, window, cx);
            assert_eq!(shell.active_app_view, Some(app_views::AppView::Workflows));
            assert_eq!(shell.workspace.active, active);
            assert_eq!(shell.workspace.tabs, tabs, "no tab was added or activated");
            // A session that no run marked opens as before.
            shell.open(saved, window, cx);
            assert_eq!(shell.workspace.active, Some(saved));
        })
        .unwrap();
}

#[gpui::test]
fn the_marks_are_loaded_at_once_so_the_first_list_has_no_step_session(cx: &mut TestAppContext) {
    let (window, saved, _) = super::tests::window(cx);
    window
        .update(cx, |shell, _, cx| {
            let db = locked(&shell.store).unwrap();
            let persisted = db.persisted_session_id(saved).unwrap();
            db.mark_workflow_step_session(&persisted, &step_mark("run-1"))
                .unwrap();
            drop(db);
            // No waiting for a task: the very next list is already without it.
            shell.load_workflow_steps(cx);
            assert!(shell.is_workflow_step(saved));
            assert!(!shell.sidebar_session_ids(cx).contains(&saved));
        })
        .unwrap();
}

#[gpui::test]
fn open_in_terminal_roots_the_terminal_in_the_worktree_with_or_without_a_session(
    cx: &mut TestAppContext,
) {
    let (window, _, _) = super::tests::window(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |shell, window, cx| {
            shell.new_title_terminal_at("/run/worktree".into(), window, cx);
            assert!(
                shell
                    .workspace
                    .terminal_panes
                    .values()
                    .any(|pane| pane.cwd == "/run/worktree"),
                "a session owns the pane: it is rooted in the worktree"
            );
        })
        .unwrap();
    // With no session to own a pane, the dock terminal is still rooted there, from the board.
    window
        .update(visual, |shell, window, cx| {
            shell.workspace.active = None;
            shell.workspace.project_focus.clear();
            shell.open_workflows(window, cx);
            shell.new_title_terminal_at("/other/worktree".into(), window, cx);
            assert_eq!(shell.active_app_view, None, "the board is left");
            let dock = &shell.workspace.docks[&shell.workspace.project];
            assert!(dock.terminals.iter().any(|cwd| cwd == "/other/worktree"));
        })
        .unwrap();
}

#[gpui::test]
fn the_session_the_board_shows_in_the_active_window_raises_no_notice(cx: &mut TestAppContext) {
    let (window, saved, _) = super::tests::window(cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |shell, window, cx| {
            shell.workflow_step_started(saved, &saved.to_string(), step_mark("run-1"), cx);
            shell.open_workflows(window, cx);
        })
        .unwrap();
    // Not shown yet: a notice is raised as before.
    assert!(
        !window
            .read_with(visual, |shell, cx| shell.notice_session_visible(saved, cx))
            .unwrap()
    );
    // The board shows it in the active window.
    let monos = window.read_with(visual, |s, _| s.mono_manager()).unwrap();
    monos.update(visual, |m, cx| {
        m.test_show_step_session(saved, cx);
    });
    // (Nothing is drawn before the checks: the page has no workflow to draw, and drawing sets the
    // flag from the test window, which is never the active one.)
    window
        .update(visual, |shell, _, _| shell.window_active = true)
        .unwrap();
    assert!(
        window
            .read_with(visual, |shell, cx| shell.notice_session_visible(saved, cx))
            .unwrap()
    );
    // In a window the user is not in, it still raises one.
    window
        .update(visual, |shell, _, _| shell.window_active = false)
        .unwrap();
    assert!(
        !window
            .read_with(visual, |shell, cx| shell.notice_session_visible(saved, cx))
            .unwrap()
    );
}
