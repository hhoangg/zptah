//! Workflows is a Beta feature and opt-in: hidden until the user shows it from the sidebar's
//! options menu, carrying the shared Beta badge when shown. Hiding the entry hides nothing else.
use super::*;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use monocode_core::mono::workflows::{
    ordered::Json, parse::parse_workflow, store::update_workflows,
};
use serde_json::json;

/// `classic` + `rail`: full rail, compact rail; `!classic`: the new layout.
fn setup(cx: &mut TestAppContext, classic: bool, rail: bool) -> WindowHandle<Shell> {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (window, _, session) = super::tests::window(cx);
    cx.simulate_window_resize(window.into(), gpui::size(px(1500.), px(900.)));
    window
        .update(cx, |shell, window, cx| {
            shell.workspace.classic_layout = classic;
            shell.workspace.sidebar_visible = true;
            shell.workspace.project_rail_open = rail;
            shell.workspace.right_panel_open = false;
            shell.open(session, window, cx);
            shell.layout_changed(cx);
        })
        .unwrap();
    cx.run_until_parked();
    window
}

/// `(layout, classic, rail, Workflows row, a row that is always there)`.
const LAYOUTS: [(&str, bool, bool, &str, &str); 3] = [
    (
        "new layout",
        false,
        true,
        "sidebar-navigation-Workflows",
        "sidebar-navigation-Today",
    ),
    (
        "full rail",
        true,
        true,
        "sidebar-navigation-Workflows",
        "sidebar-navigation-Today",
    ),
    ("compact rail", true, false, "rail-workflows", "rail-today"),
];

fn one_workflow() -> monocode_core::mono::workflows::model::Workflow {
    parse_workflow(&Json::from(&json!({
        "id": "wf-aaaaaaaa", "name": "Nightly checks", "inputs": {}, "inputValues": {},
        "nodes": [{"id": "start", "type": "manual"}], "edges": [],
        "enabled": true, "createdAt": 1,
    })))
    .expect("a workflow")
}

fn saved(shell: &Shell) -> Workspace {
    let saved = shell.latest_state.lock().unwrap().clone();
    Workspace::restore(Some(&saved), &[], "/work/monocode")
}

#[test]
fn a_fresh_workspace_hides_workflows() {
    assert!(!Workspace::default().sidebar_workflows_visible);
    let restored = Workspace::restore(None, &[], "/work/monocode");
    assert!(!restored.sidebar_workflows_visible);
}

#[gpui::test]
fn a_fresh_profile_shows_no_workflows_row_in_any_layout(cx: &mut TestAppContext) {
    for (name, classic, rail, workflows, always) in LAYOUTS {
        let window = setup(cx, classic, rail);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .read_with(visual, |shell, _| {
                assert!(!shell.workspace.sidebar_workflows_visible, "{name}");
                assert!(shell.workspace.workflows_beta_visibility_migrated, "{name}");
            })
            .unwrap();
        assert!(
            visual.debug_bounds(always).is_some(),
            "{name}: sidebar drawn"
        );
        assert!(visual.debug_bounds(workflows).is_none(), "{name}");
    }
}

#[gpui::test]
fn a_hidden_workflows_page_still_opens_and_its_runner_is_alive(cx: &mut TestAppContext) {
    let window = setup(cx, false, true);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |shell, window, cx| {
            assert!(!shell.workspace.sidebar_workflows_visible);
            // The runner, its clock and the checks start with the entity, not with the entry.
            assert!(shell.workflows.is_some());
            shell.open_workflows(window, cx);
        })
        .unwrap();
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("workflows-view").is_some());
}

#[gpui::test]
fn showing_workflows_from_the_options_menu_adds_the_row_with_a_beta_badge_and_saves(
    cx: &mut TestAppContext,
) {
    for (name, classic, rail, workflows, _) in LAYOUTS {
        let window = setup(cx, classic, rail);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        assert!(visual.debug_bounds(workflows).is_none(), "{name}");
        // The Focused sidebar has the button in its header; the classic rails in their footer.
        let button = if classic {
            "rail-sidebar-options"
        } else {
            "sidebar-options"
        };
        assert!(
            visual
                .debug_bounds(if classic {
                    "sidebar-options"
                } else {
                    "rail-sidebar-options"
                })
                .is_none(),
            "{name}: one control per layout"
        );
        let options = visual.debug_bounds(button).expect(name);
        visual.simulate_click(options.center(), Default::default());
        visual.run_until_parked();
        // The menu row says Workflows and carries the shared badge.
        let row = visual
            .debug_bounds("menu-action-sidebar-workflows")
            .expect(name);
        let badge = visual.debug_bounds("beta-badge-menu").expect(name);
        assert!(row.contains(&badge.center()), "{name}");
        visual.simulate_click(row.center(), Default::default());
        visual.run_until_parked();
        let shown = visual.debug_bounds(workflows).expect(name);
        window
            .read_with(visual, |shell, _| {
                assert!(shell.workspace.sidebar_workflows_visible, "{name}");
                assert!(saved(shell).sidebar_workflows_visible, "{name}");
            })
            .unwrap();
        // The pill sits on the row in the layouts that have room for it.
        if workflows != "rail-workflows" {
            let place = if classic && rail {
                "beta-badge-workflows-rail"
            } else {
                "beta-badge-workflows-nav"
            };
            let badge = visual.debug_bounds(place).expect(name);
            assert!(shown.contains(&badge.center()), "{name}");
        }
    }
}

#[gpui::test]
fn the_menu_toggle_hides_workflows_again_and_the_choice_is_saved(cx: &mut TestAppContext) {
    let window = setup(cx, false, true);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    for expected in [true, false] {
        let options = visual.debug_bounds("sidebar-options").unwrap();
        visual.simulate_click(options.center(), Default::default());
        visual.run_until_parked();
        let row = visual
            .debug_bounds("menu-action-sidebar-workflows")
            .unwrap();
        visual.simulate_click(row.center(), Default::default());
        visual.run_until_parked();
        window
            .read_with(visual, |shell, _| {
                assert_eq!(shell.workspace.sidebar_workflows_visible, expected);
                assert_eq!(saved(shell).sidebar_workflows_visible, expected);
            })
            .unwrap();
        assert_eq!(
            visual
                .debug_bounds("sidebar-navigation-Workflows")
                .is_some(),
            expected
        );
        // The menu stays open for the next switch; close it before reopening.
        let options = visual.debug_bounds("sidebar-options").unwrap();
        visual.simulate_click(options.center(), Default::default());
        visual.run_until_parked();
    }
}

/// Runs the startup step on a shell whose saved workspace predates the Beta: the old default
/// (or the user's choice) in `saved_visible`, the marker unset, `workflows` on disk.
fn settle(
    cx: &mut TestAppContext,
    saved_visible: bool,
    workflows: bool,
) -> (bool, bool, Workspace) {
    let window = setup(cx, false, true);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |shell, _, cx| {
            let dir = shell.workflows.as_ref().unwrap().read(cx).dir().clone();
            update_workflows(&dir, |_| {
                Ok((
                    if workflows {
                        vec![one_workflow()]
                    } else {
                        vec![]
                    },
                    (),
                ))
            })
            .unwrap();
            shell.workspace.sidebar_workflows_visible = saved_visible;
            shell.workspace.workflows_beta_visibility_migrated = false;
            shell.settle_workflows_visibility(cx);
            (
                shell.workspace.sidebar_workflows_visible,
                shell.workspace.workflows_beta_visibility_migrated,
                saved(shell),
            )
        })
        .unwrap()
}

#[gpui::test]
fn an_existing_user_with_a_workflow_keeps_the_entry(cx: &mut TestAppContext) {
    let (visible, migrated, saved) = settle(cx, true, true);
    assert!(visible && migrated);
    assert!(saved.sidebar_workflows_visible && saved.workflows_beta_visibility_migrated);
}

#[gpui::test]
fn an_existing_user_with_no_workflow_gets_it_hidden(cx: &mut TestAppContext) {
    let (visible, migrated, saved) = settle(cx, true, false);
    assert!(!visible && migrated);
    assert!(!saved.sidebar_workflows_visible && saved.workflows_beta_visibility_migrated);
}

#[gpui::test]
fn a_user_who_had_turned_it_off_stays_off_even_with_workflows(cx: &mut TestAppContext) {
    let (visible, migrated, saved) = settle(cx, false, true);
    assert!(!visible && migrated);
    assert!(!saved.sidebar_workflows_visible && saved.workflows_beta_visibility_migrated);
}

#[gpui::test]
fn once_settled_the_step_never_overrides_a_later_choice(cx: &mut TestAppContext) {
    let window = setup(cx, false, true);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |shell, _, cx| {
            // The user shows it from the menu with no workflow; a later startup keeps it.
            shell.change_sidebar_option("sidebar-workflows", cx);
            assert!(shell.workspace.sidebar_workflows_visible);
            shell.settle_workflows_visibility(cx);
            assert!(shell.workspace.sidebar_workflows_visible);
            assert!(saved(shell).sidebar_workflows_visible);
        })
        .unwrap();
}

#[gpui::test]
fn an_unreadable_workflow_entry_counts_as_a_workflow(cx: &mut TestAppContext) {
    let window = setup(cx, false, true);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |shell, _, cx| {
            let workflows = shell.workflows.as_ref().unwrap().read(cx);
            assert!(!workflows.any_workflow());
            let path = workflows.dir().root().join("workflows.json");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                &path,
                r#"[{"id": "wf-bbbbbbbb", "name": "From a newer app"}]"#,
            )
            .unwrap();
            assert!(workflows.any_workflow());
        })
        .unwrap();
}

#[gpui::test]
fn a_workflows_file_that_cannot_be_judged_keeps_the_entry_for_an_existing_user(
    cx: &mut TestAppContext,
) {
    for broken in ["garbage", "directory"] {
        let window = setup(cx, false, true);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |shell, _, cx| {
                let root = shell
                    .workflows
                    .as_ref()
                    .unwrap()
                    .read(cx)
                    .dir()
                    .root()
                    .to_owned();
                let path = root.join("workflows.json");
                std::fs::create_dir_all(&root).unwrap();
                match broken {
                    // Not a JSON list.
                    "garbage" => std::fs::write(&path, "not json").unwrap(),
                    // Reading it fails with an error that is not "not found".
                    _ => std::fs::create_dir_all(&path).unwrap(),
                }
                shell.workspace.sidebar_workflows_visible = true;
                shell.workspace.workflows_beta_visibility_migrated = false;
                shell.settle_workflows_visibility(cx);
                assert!(shell.workspace.sidebar_workflows_visible, "{broken}");
                assert!(saved(shell).sidebar_workflows_visible, "{broken}");
            })
            .unwrap();
    }
}

#[gpui::test]
fn lost_saved_state_with_a_workflow_on_disk_shows_the_entry(cx: &mut TestAppContext) {
    let (visible, migrated, saved_state) = {
        let window = setup(cx, false, true);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        window
            .update(visual, |shell, _, cx| {
                let dir = shell.workflows.as_ref().unwrap().read(cx).dir().clone();
                update_workflows(&dir, |_| Ok((vec![one_workflow()], ()))).unwrap();
                shell.workspace.sidebar_workflows_visible = false;
                shell.workspace.workflows_beta_visibility_migrated = false;
                shell.workspace.restored_without_saved_state = true;
                shell.settle_workflows_visibility(cx);
                (
                    shell.workspace.sidebar_workflows_visible,
                    shell.workspace.workflows_beta_visibility_migrated,
                    saved(shell),
                )
            })
            .unwrap()
    };
    assert!(visible && migrated);
    assert!(saved_state.sidebar_workflows_visible);
}
