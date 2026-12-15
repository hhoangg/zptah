//! Application destinations (Today, Inbox, Notes, Workflows, search, Monos) open as workspace
//! tabs beside the sidebar, in the rounded and the boxy frame.
use super::*;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};

#[derive(Clone, Copy, Debug)]
enum Surface {
    Inbox,
    Notes,
    Workflows,
    Search,
    Mono,
}

impl Surface {
    fn open(self, shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
        match self {
            Self::Inbox => shell.open_inbox(window, cx),
            Self::Notes => shell.open_notes(window, cx),
            Self::Workflows => shell.open_workflows(window, cx),
            Self::Search => shell.open_app_search(window, cx),
            Self::Mono => {
                let project = shell.workspace.project.clone();
                let session = shell.workspace.active;
                shell.mono_manager().update(cx, |monos, cx| {
                    let id = monos.roster.create(vec![project]).id.clone();
                    let mono = monos.roster.get_mut(&id).unwrap();
                    mono.name = "Parity Mono".into();
                    mono.session_id = session;
                    monos.open(&id, window, cx);
                });
            }
        }
    }

    fn close(self, shell: &mut Shell, session: i64, window: &mut Window, cx: &mut Context<Shell>) {
        match self {
            Self::Inbox | Self::Notes | Self::Workflows => shell.close_app_view(window, cx),
            Self::Search => shell.close_app_search(window, cx),
            // Returning to a conversation is the same route used by opening a
            // Mono's launched session.
            Self::Mono => shell.open(session, window, cx),
        }
    }
}

fn setup(cx: &mut TestAppContext, boxy: bool) -> (WindowHandle<Shell>, i64) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (window, _, session) = super::tests::window(cx);
    cx.simulate_window_resize(window.into(), gpui::size(px(1500.), px(900.)));
    window
        .update(cx, |shell, window, cx| {
            shell.workspace.new_layout_boxy = boxy;
            shell.workspace.sidebar_visible = true;
            shell.workspace.sidebar_width = 260.;
            shell.workspace.right_panel_open = false;
            shell.open(session, window, cx);
            shell.layout_changed(cx);
        })
        .unwrap();
    cx.run_until_parked();
    (window, session)
}

/// Today sits above Inbox in the sidebar, hides through the options menu and
/// the choice survives a workspace save.
fn assert_today_navigation(cx: &mut TestAppContext) {
    let (window, _) = setup(cx, false);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    visual.refresh().unwrap();
    let today = visual.debug_bounds("sidebar-navigation-Today").unwrap();
    let inbox = visual.debug_bounds("sidebar-navigation-Inbox").unwrap();
    assert!(today.bottom() <= inbox.top());
    let options = visual.debug_bounds("sidebar-options").unwrap();
    visual.simulate_click(options.center(), Default::default());
    visual.run_until_parked();
    let first = visual.debug_bounds("menu-action-sidebar-today").unwrap();
    let notes = visual.debug_bounds("menu-action-sidebar-notes").unwrap();
    assert!(
        first.bottom() <= notes.top(),
        "Today leads the options menu"
    );
    visual.simulate_click(first.center(), Default::default());
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("sidebar-navigation-Today").is_none());
    assert!(visual.debug_bounds("sidebar-navigation-Inbox").is_some());
    window
        .read_with(visual, |shell, _| {
            assert!(!shell.workspace.sidebar_today_visible);
            let saved = shell.latest_state.lock().unwrap().clone();
            let restored = Workspace::restore(Some(&saved), &[], "/work/monocode");
            assert!(!restored.sidebar_today_visible);
        })
        .unwrap();
    // A workspace saved before this setting existed shows Today.
    let mut saved: serde_json::Value = serde_json::to_value(Workspace::default()).unwrap();
    let fields = saved.as_object_mut().unwrap();
    assert!(
        fields.contains_key("sidebar_today_visible") || fields.contains_key("sidebarTodayVisible")
    );
    fields.remove("sidebar_today_visible");
    fields.remove("sidebarTodayVisible");
    assert!(
        serde_json::from_value::<Workspace>(saved)
            .unwrap()
            .sidebar_today_visible
    );
}

#[gpui::test]
fn today_leads_the_sidebar_and_hides_through_the_menu(cx: &mut TestAppContext) {
    assert_today_navigation(cx);
}

#[gpui::test]
fn opening_today_makes_it_the_active_app_view_and_a_title_tab(cx: &mut TestAppContext) {
    let (window, _) = setup(cx, false);
    window
        .update(cx, |shell, window, cx| shell.open_today(window, cx))
        .unwrap();
    cx.run_until_parked();
    window
        .read_with(cx, |shell, _| {
            assert_eq!(shell.active_app_view, Some(app_views::AppView::Today));
            assert!(shell.today.is_some());
            assert!(
                shell
                    .workspace
                    .title_order
                    .contains(&TitleTab::App(app_views::AppView::Today))
            );
        })
        .unwrap();
}

#[gpui::test]
fn the_sidebar_shows_the_open_count_only_when_there_is_one(cx: &mut TestAppContext) {
    let (window, _) = setup(cx, false);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |shell, window, cx| {
            shell.ensure_background_today(window, cx);
            let today = shell.today.clone().unwrap();
            let store = shell.store.clone();
            locked(&store)
                .unwrap()
                .today_add(
                    &monocode_core::today::NewTask {
                        title: "Ship it".into(),
                        ..Default::default()
                    },
                    &monocode_core::today::Actor::User,
                    monocode_core::time::now_ms(),
                )
                .unwrap();
            today.update(cx, |today, cx| today.refresh(cx));
        })
        .unwrap();
    visual.run_until_parked();
    visual.refresh().unwrap();
    assert!(
        visual
            .debug_bounds("sidebar-navigation-trailing-Today")
            .is_some()
    );
}

#[gpui::test]
fn new_layout_projects_restore_the_last_session_or_mono_tab(cx: &mut TestAppContext) {
    for boxy in [false, true] {
        let (window, _) = setup(cx, boxy);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        let stable = |value: String| Box::leak(value.into_boxed_str()) as &'static str;
        let mut targets = Vec::new();
        for path in ["/work/monocode", "/work/another-project"] {
            let target = window
                .update(visual, |shell, window, cx| {
                    shell.select_project(path.into(), window, cx);
                    let session = shell.workspace.active.unwrap();
                    Surface::Mono.open(shell, window, cx);
                    let mono = shell.mono_manager().read(cx).active.clone().unwrap();
                    let ix = shell
                        .workspace
                        .projects
                        .iter()
                        .position(|p| p == path)
                        .unwrap();
                    (stable(format!("project-space-{ix}")), session, mono)
                })
                .unwrap();
            visual.run_until_parked();
            targets.push(target);
        }
        let click = |selector: &'static str, visual: &mut VisualTestContext| {
            visual.refresh().unwrap();
            let bounds = visual.debug_bounds(selector).unwrap();
            visual.simulate_click(bounds.center(), Default::default());
            visual.run_until_parked();
            visual.refresh().unwrap();
        };
        let assert_mono = |ix: usize, visual: &mut VisualTestContext| {
            window
                .read_with(visual, |shell, cx| {
                    assert_eq!(
                        shell.mono_manager().read(cx).active.as_ref(),
                        Some(&targets[ix].2)
                    );
                    assert!(
                        shell
                            .visible_tabs(cx)
                            .contains(&shell.mono_tab(targets[ix].2.clone()))
                    );
                })
                .unwrap();
            assert!(
                visual
                    .debug_bounds(stable(format!("mono-title-tab-{}", targets[ix].2)))
                    .is_some()
            );
        };
        click(targets[0].0, visual);
        assert_mono(0, visual);
        click(stable(format!("title-tab-{}", targets[0].1)), visual);
        click(targets[1].0, visual);
        assert_mono(1, visual);
        click(targets[0].0, visual);
        window
            .read_with(visual, |shell, cx| {
                assert!(!shell.mono_active(cx));
                assert_eq!(shell.workspace.active, Some(targets[0].1));
            })
            .unwrap();
        click(stable(format!("mono-rail-{}", targets[0].2)), visual);
        assert_mono(0, visual);
        // Both same-project clicks and returning from another project restore
        // a selected Mono in either new frame style.
        click(targets[0].0, visual);
        assert_mono(0, visual);
        click(targets[1].0, visual);
        assert_mono(1, visual);
        click(targets[0].0, visual);
        assert_mono(0, visual);
    }
}

#[gpui::test]
fn app_surfaces_stay_workspace_tabs_in_both_frame_styles(cx: &mut TestAppContext) {
    for boxy in [false, true] {
        let (window, session) = setup(cx, boxy);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        for surface in [
            Surface::Inbox,
            Surface::Notes,
            Surface::Workflows,
            Surface::Search,
            Surface::Mono,
        ] {
            window
                .update(visual, |shell, window, cx| surface.open(shell, window, cx))
                .unwrap();
            visual.run_until_parked();
            visual.refresh().unwrap();
            assert!(
                visual.debug_bounds("sidebar-content").is_some(),
                "{surface:?} keeps the new layout sidebar (boxy={boxy})"
            );
            assert!(
                visual.debug_bounds("title-tab-strip").is_some(),
                "{surface:?} stays a workspace tab (boxy={boxy})"
            );
            let app = match surface {
                Surface::Inbox => Some(app_views::AppView::Inbox),
                Surface::Notes => Some(app_views::AppView::Notes),
                Surface::Workflows => Some(app_views::AppView::Workflows),
                _ => None,
            };
            if let Some(app) = app {
                let selector = Box::leak(format!("app-title-tab-{}", app.label()).into_boxed_str());
                assert!(
                    visual.debug_bounds(selector).is_some(),
                    "the destination itself has a tab (boxy={boxy})"
                );
                window
                    .read_with(visual, |shell, cx| {
                        assert!(shell.visible_tabs(cx).contains(&TitleTab::App(app)));
                        assert_eq!(shell.active_title_tab(cx), Some(TitleTab::App(app)));
                    })
                    .unwrap();
            }
            window
                .read_with(visual, |shell, _| {
                    assert_eq!(shell.workspace.new_layout_boxy, boxy);
                    assert!(shell.workspace.sidebar_visible);
                })
                .unwrap();
            window
                .update(visual, |shell, window, cx| {
                    surface.close(shell, session, window, cx)
                })
                .unwrap();
            visual.run_until_parked();
        }
    }
}

#[gpui::test]
fn new_layout_app_tabs_survive_frame_changes_and_close_like_session_tabs(cx: &mut TestAppContext) {
    cx.update(super::bind_keys);
    for boxy in [false, true] {
        let (window, session) = setup(cx, boxy);
        let visual = &mut VisualTestContext::from_window(window.into(), cx);
        for surface in [Surface::Inbox, Surface::Notes, Surface::Workflows] {
            window
                .update(visual, |shell, window, cx| surface.open(shell, window, cx))
                .unwrap();
            visual.run_until_parked();
        }
        let order = window
            .update(visual, |shell, _, cx| {
                for app in [
                    app_views::AppView::Inbox,
                    app_views::AppView::Notes,
                    app_views::AppView::Workflows,
                ] {
                    assert_eq!(
                        shell
                            .workspace
                            .title_order
                            .iter()
                            .filter(|tab| **tab == TitleTab::App(app))
                            .count(),
                        1
                    );
                }
                let order = shell.workspace.title_order.clone();
                shell.workspace.new_layout_boxy = !boxy;
                shell.layout_changed(cx);
                order
            })
            .unwrap();
        visual.run_until_parked();
        visual.refresh().unwrap();
        for app in [
            app_views::AppView::Inbox,
            app_views::AppView::Notes,
            app_views::AppView::Workflows,
        ] {
            let selector = Box::leak(format!("app-title-tab-{}", app.label()).into_boxed_str());
            let tab = visual.debug_bounds(selector).unwrap();
            visual.simulate_click(tab.center(), Default::default());
            visual.run_until_parked();
            window
                .read_with(visual, |shell, _| {
                    assert_eq!(shell.active_app_view, Some(app));
                    assert_eq!(shell.workspace.title_order, order);
                })
                .unwrap();
        }
        // Close an inactive tab through its button, then the selected tabs
        // through Cmd-W, preserving the underlying conversation.
        visual.refresh().unwrap();
        let close = visual.debug_bounds("close-app-tab-Inbox").unwrap();
        visual.simulate_click(close.center(), Default::default());
        visual.run_until_parked();
        for _ in 0..2 {
            visual.simulate_keystrokes("secondary-w");
            visual.run_until_parked();
        }
        window
            .read_with(visual, |shell, cx| {
                assert!(!shell.app_view_open());
                assert_eq!(shell.workspace.active, Some(session));
                assert!(
                    shell
                        .workspace
                        .title_order
                        .iter()
                        .all(|tab| !matches!(tab, TitleTab::App(_)))
                );
                assert_eq!(shell.active_title_tab(cx), Some(TitleTab::Session(session)));
            })
            .unwrap();
    }
}

fn assert_settings_navigation(cx: &mut TestAppContext) {
    let (window, session) = setup(cx, false);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    window
        .update(visual, |shell, window, cx| {
            shell.open_settings(crate::settings::Section::General, window, cx)
        })
        .unwrap();
    visual.run_until_parked();
    visual.refresh().unwrap();

    // The toggle steps aside but keeps its slot, so the title bar holds
    // still, and the shortcut can't hide what Settings put in the sidebar's
    // place.
    let toggle = visual.debug_bounds("toggle-sidebar").unwrap();
    assert_eq!(toggle.size.width, px(24.));
    visual.dispatch_action(ToggleSidebar);
    visual.run_until_parked();
    window
        .read_with(visual, |shell, _| {
            assert!(shell.settings.is_some());
            assert!(shell.workspace.sidebar_visible);
        })
        .unwrap();

    visual.refresh().unwrap();
    let back = visual.debug_bounds("visit-back").unwrap();
    visual.simulate_click(back.center(), Default::default());
    visual.run_until_parked();
    window
        .read_with(visual, |shell, _| {
            assert!(shell.settings.is_none(), "Back leaves Settings");
            assert_eq!(shell.workspace.active, Some(session));
        })
        .unwrap();
}

#[gpui::test]
fn settings_back_and_sidebar_toggle(cx: &mut TestAppContext) {
    assert_settings_navigation(cx);
}
