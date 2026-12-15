//! SessionFiltersMenu.tsx: persisted status, time and provider checkboxes.
use super::*;
use monocode_core::session_filters::{Status, TimeFilter};

impl Shell {
    pub(super) fn filter_menu_items(&self, cx: &App) -> Vec<MenuItem> {
        let filters = &self.workspace.session_filters;
        let mut items = vec![
            MenuAction::new("archived", "Archived")
                .checked(self.workspace.preferences.show_archived)
                .into(),
            MenuItem::Header("Status".into()),
        ];
        for (id, label, checked) in [
            ("working", "Working", filters.status.working),
            ("approval", "Needs approval", filters.status.needs_approval),
            ("done", "Done", filters.status.done),
        ] {
            items.push(
                MenuAction::new(id, label)
                    .checked(checked)
                    .keep_open()
                    .into(),
            );
        }
        let projects = self.filter_projects(cx);
        if !projects.is_empty() {
            items.push(MenuItem::Header("Project".into()));
            items.push(
                MenuAction::new("project:", "All")
                    .checked(filters.project.is_none())
                    .keep_open()
                    .into(),
            );
            for path in projects {
                items.push(
                    MenuAction::new(format!("project:{path}"), self.project_label(&path))
                        .checked(filters.project.as_deref().is_some_and(|p| {
                            monocode_core::files::path_key(p)
                                == monocode_core::files::path_key(&path)
                        }))
                        .keep_open()
                        .into(),
                );
            }
        }
        items.push(MenuItem::Header("Time".into()));
        for (time, id, label) in TimeFilter::OPTIONS {
            items.push(
                MenuAction::new(format!("time:{id}"), label)
                    .checked(filters.time == time)
                    .keep_open()
                    .into(),
            );
        }
        let providers: Vec<_> = Kind::ALL
            .into_iter()
            .filter(|kind| {
                // The providers of the sessions the Project filter lets through.
                self.order.iter().any(|id| {
                    self.session_metadata(*id, cx).summary.provider == kind.id()
                        && self.sidebar_listable(*id, cx)
                })
            })
            .collect();
        if !providers.is_empty() {
            items.push(MenuItem::Header("Provider".into()));
            for kind in providers {
                items.push(
                    MenuAction::new(format!("provider:{}", kind.id()), kind.label())
                        .image(kind.id())
                        .checked(!filters.hidden_providers.iter().any(|id| id == kind.id()))
                        .keep_open()
                        .into(),
                );
            }
        }
        if filters.active(self.workspace.preferences.show_archived) {
            items.push(MenuItem::Separator);
            items.push(MenuAction::new("clear", "Clear filters").keep_open().into());
        }
        items
    }

    /// The projects the Project filter offers: the app's projects that are not archived, then
    /// the ones only a Mono or a listable session points at. A project picked earlier stays
    /// offered, so it can be switched off.
    pub(super) fn filter_projects(&self, cx: &App) -> Vec<String> {
        use monocode_core::files::path_key;
        let mut seen = HashSet::new();
        let mut list = Vec::new();
        let mut offer = |path: &str, list: &mut Vec<String>| {
            if !path.is_empty() && path != "~" && seen.insert(path_key(path)) {
                list.push(path.to_owned());
            }
        };
        for path in &self.workspace.projects {
            if !self.project_archived(path) {
                offer(path, &mut list);
            }
        }
        let mono_projects = self
            .monos
            .as_ref()
            .map(|m| m.read(cx).project_paths())
            .unwrap_or_default();
        let session_projects = self.order.iter().filter_map(|id| {
            let session = self.session_metadata(*id, cx);
            (self.sidebar_class_listable(*id, cx) && !self.sidebar_hidden_sessions.contains(id))
                .then(|| self.project_of(*id, &session.summary.cwd).to_owned())
        });
        for path in mono_projects.into_iter().chain(session_projects) {
            if !self.project_archived(&path) {
                offer(&path, &mut list);
            }
        }
        if let Some(path) = &self.workspace.session_filters.project {
            offer(path, &mut list);
        }
        list
    }

    pub(super) fn change_session_filter(&mut self, action: &str, cx: &mut Context<Self>) {
        let filters = &mut self.workspace.session_filters;
        match action {
            "archived" => {
                self.workspace.preferences.show_archived = !self.workspace.preferences.show_archived
            }
            "working" => filters.status.working = !filters.status.working,
            "approval" => filters.status.needs_approval = !filters.status.needs_approval,
            "done" => filters.status.done = !filters.status.done,
            "clear" => {
                *filters = Default::default();
                self.workspace.preferences.show_archived = false;
            }
            _ => {
                if let Some(project) = action.strip_prefix("project:") {
                    filters.project = (!project.is_empty()).then(|| project.to_owned());
                } else if let Some(provider) = action.strip_prefix("provider:") {
                    filters.toggle_provider(provider);
                } else if let Some(time) = action.strip_prefix("time:").and_then(|id| {
                    TimeFilter::OPTIONS
                        .iter()
                        .find(|(_, value, _)| *value == id)
                        .map(|(t, _, _)| *t)
                }) {
                    filters.time = time;
                } else {
                    return;
                }
            }
        }
        self.close_preview(cx);
        let visible = self.sidebar_session_ids(cx);
        self.selected_sessions.retain(|id| visible.contains(id));
        self.selection_anchor = self.selection_anchor.filter(|id| visible.contains(id));
        self.invalidate_chrome(cx);
        self.persist(cx);
        cx.notify();
    }

    pub(super) fn filter_session(&self, id: i64, start: u64, cx: &App) -> bool {
        let session = self.session_metadata(id, cx);
        self.workspace.session_filters.matches(
            session.summary,
            Status {
                working: session.busy,
                needs_approval: session.needs_approval(),
                done: self.unseen_finished.contains(&id),
            },
            start,
            self.workspace.preferences.show_archived,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    fn filters_persist_and_update_without_closing_the_menu_or_active_chat(cx: &mut TestAppContext) {
        cx.update(|cx| {
            super::super::bind_keys(cx);
            crate::popover::bind(cx);
        });
        let (window, a, b) = super::super::tests::window(cx);
        window
            .update(cx, |shell, w, cx| {
                let project = shell.workspace.project.clone();
                for id in [a, b] {
                    shell.sessions[&id].update(cx, |s, _| {
                        s.summary.cwd = project.clone();
                        s.summary.has_messages = true;
                        s.summary.updated_at = monocode_core::time::now_ms();
                    });
                }
                shell.sessions[&a].update(cx, |s, _| {
                    s.summary.provider = "codex".into();
                    s.busy = true;
                });
                shell.sessions[&b].update(cx, |s, _| s.summary.provider = "claude".into());
                shell.selected_sessions.insert(b);
                shell.open_menu(
                    MenuTarget::SessionFilter,
                    Anchor::Point(gpui::point(px(220.), px(40.))),
                    w,
                    cx,
                );
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let row = visual.debug_bounds("menu-action-working").unwrap();
        visual.simulate_click(row.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert!(shell.menu.is_some(), "status checkboxes keep the menu open");
                assert_eq!(shell.sidebar_session_ids(cx), [a]);
                assert_eq!(shell.workspace.active, Some(b));
                assert!(shell.sessions[&a].read(cx).busy);
                assert!(!shell.selected_sessions.contains(&b));
                let state: Workspace =
                    serde_json::from_str(&shell.latest_state.lock().unwrap()).unwrap();
                assert!(state.session_filters.status.working);
            })
            .unwrap();
        // The menu scrolls: bring "Clear filters" into view by wheeling over it, then click the row.
        visual.simulate_event(gpui::ScrollWheelEvent {
            position: gpui::point(px(240.), px(80.)),
            delta: gpui::ScrollDelta::Lines(gpui::point(0., -1000.)),
            ..Default::default()
        });
        visual.run_until_parked();
        let clear = visual.debug_bounds("menu-action-clear").unwrap();
        visual.simulate_click(clear.center(), Default::default());
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert!(
                    !shell.workspace.session_filters.status.working,
                    "the row cleared the filters"
                );
                assert_eq!(shell.sidebar_session_ids(cx).len(), 2);
                shell.sessions[&a].update(cx, |s, _| s.busy = false);
                shell.unseen_finished.insert(a);
                shell.change_session_filter("done", cx);
                assert_eq!(shell.sidebar_session_ids(cx), [a]);
                shell.sessions[&b].update(cx, |s, _| s.busy = true);
                shell.change_session_filter("working", cx);
                assert_eq!(shell.sidebar_session_ids(cx).len(), 2);
                shell.change_session_filter("provider:claude", cx);
                assert_eq!(shell.sidebar_session_ids(cx), [a]);
                shell.change_session_filter("time:today", cx);
                assert_eq!(shell.sidebar_session_ids(cx), [a]);
                shell.sessions[&a].update(cx, |s, _| s.summary.updated_at = 1);
                assert!(shell.sidebar_session_ids(cx).is_empty());
            })
            .unwrap();
    }

    /// A chat with a message in `cwd`, listed through `order` the way the sidebar reads it.
    fn seed(shell: &mut Shell, cwd: &str, provider: &str, cx: &mut Context<Shell>) -> i64 {
        let mut summary = locked(&shell.store).unwrap().create(provider, cwd).unwrap();
        summary.has_messages = true;
        summary.updated_at = monocode_core::time::now_ms();
        let id = summary.id;
        shell.add_loaded(summary, cx);
        id
    }

    /// A folder that is removed when the test's thread ends, even when the test panics.
    struct TestDir(std::path::PathBuf);
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    thread_local! {
        static FOLDERS: std::cell::RefCell<Vec<TestDir>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    /// A fresh project folder on disk, so it counts as a real folder.
    fn folder(name: &str) -> String {
        let dir = std::env::temp_dir().join(format!(
            "zptah-project-filter-{name}-{}",
            monocode_core::mono::new_id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_string_lossy().into_owned();
        FOLDERS.with(|folders| folders.borrow_mut().push(TestDir(dir)));
        path
    }

    /// The fixture's two chats move out of the way so a test owns the list.
    fn clear(shell: &mut Shell) {
        shell.order.clear();
    }

    #[gpui::test]
    fn the_project_filter_defaults_to_all_and_narrows_to_one_project(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                clear(shell);
                let (x, y) = ("/work/proj-x", "/work/proj-y");
                shell.workspace.add_project(x);
                shell.workspace.add_project(y);
                shell.workspace.project = x.into();
                let in_x = seed(shell, x, "codex", cx);
                let in_y = seed(shell, y, "claude", cx);
                assert_eq!(shell.workspace.session_filters.project, None);
                let all: HashSet<_> = shell.sidebar_session_ids(cx).into_iter().collect();
                assert_eq!(all, HashSet::from([in_x, in_y]), "All lists every project");
                shell.change_session_filter("project:/work/proj-y", cx);
                assert_eq!(shell.sidebar_session_ids(cx), [in_y]);
                // Switching the current project does not change what the filter lists.
                shell.workspace.project = x.into();
                assert_eq!(shell.sidebar_session_ids(cx), [in_y]);
                assert!(
                    shell
                        .workspace
                        .session_filters
                        .active(shell.workspace.preferences.show_archived)
                );
                shell.change_session_filter("project:", cx);
                assert_eq!(shell.workspace.session_filters.project, None);
                assert_eq!(shell.sidebar_session_ids(cx).len(), 2);
                shell.change_session_filter("project:/work/proj-x", cx);
                shell.change_session_filter("clear", cx);
                assert_eq!(shell.workspace.session_filters.project, None);
                assert_eq!(shell.sidebar_session_ids(cx).len(), 2);
            })
            .unwrap();
    }

    fn folder_members(shell: &Shell, cx: &mut Context<Shell>, folder: &str) -> Option<Vec<i64>> {
        let ids = shell.sidebar_session_ids(cx);
        shell
            .session_entries(&ids, cx)
            .into_iter()
            .find_map(|entry| match entry {
                monocode_core::session_groups::Entry::Folder { id, sessions } if id == folder => {
                    Some(sessions)
                }
                _ => None,
            })
    }

    #[gpui::test]
    fn a_folder_holds_sessions_of_two_projects_and_the_filter_narrows_what_it_shows(
        cx: &mut TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                clear(shell);
                let (x, y) = ("/work/proj-x", "/work/proj-y");
                shell.workspace.add_project(x);
                shell.workspace.add_project(y);
                shell.workspace.project = x.into();
                let in_x = seed(shell, x, "codex", cx);
                let in_y = seed(shell, y, "claude", cx);
                let only_y = seed(shell, y, "claude", cx);
                shell.update_groups(cx, |g| {
                    g.create_folder(&[in_x, in_y], "shared".into());
                    g.create_folder(&[only_y], "y-only".into());
                });
                // Under All the folder shows every session, whatever its project.
                let all = folder_members(shell, cx, "shared").unwrap();
                assert_eq!(HashSet::<i64>::from_iter(all), HashSet::from([in_x, in_y]));
                assert!(folder_members(shell, cx, "y-only").is_some());
                // Under a project only that project's sessions, and a folder with none is hidden.
                shell.change_session_filter("project:/work/proj-x", cx);
                assert_eq!(folder_members(shell, cx, "shared"), Some(vec![in_x]));
                assert_eq!(folder_members(shell, cx, "y-only"), None);
                shell.change_session_filter("project:/work/proj-y", cx);
                assert_eq!(folder_members(shell, cx, "shared"), Some(vec![in_y]));
                assert_eq!(folder_members(shell, cx, "y-only"), Some(vec![only_y]));
                // The folders are the same set whichever project is current or filtered.
                shell.workspace.project = x.into();
                assert_eq!(shell.project_groups().folders.len(), 2);
                shell.change_session_filter("project:", cx);
                shell.workspace.project = y.into();
                assert_eq!(folder_members(shell, cx, "shared").unwrap().len(), 2);
                shell.workspace.project = x.into();
                assert_eq!(folder_members(shell, cx, "shared").unwrap().len(), 2);
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_session_of_another_project_moves_into_a_folder(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, w, cx| {
                clear(shell);
                let (x, y) = ("/work/proj-x", "/work/proj-y");
                shell.workspace.add_project(x);
                shell.workspace.add_project(y);
                shell.workspace.project = x.into();
                let in_x = seed(shell, x, "codex", cx);
                let in_y = seed(shell, y, "claude", cx);
                shell.update_groups(cx, |g| {
                    g.create_folder(&[in_x], "f".into());
                });
                shell.run_session_menu(in_y, "folder-add:f", w, cx);
                assert_eq!(shell.project_groups().folder_of(in_y).unwrap().id, "f");
                assert_eq!(
                    HashSet::<i64>::from_iter(folder_members(shell, cx, "f").unwrap()),
                    HashSet::from([in_x, in_y])
                );
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                let saved = locked(&shell.store).unwrap().groups(&[]).unwrap();
                assert_eq!(saved, shell.project_groups(), "saved as the one global set");
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_project_section_lists_unarchived_projects_and_those_only_sessions_know(
        cx: &mut TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                clear(shell);
                shell.workspace.projects = vec!["/work/kept".into(), "/work/old".into()];
                shell.workspace.archived_projects = vec!["/work/old".into()];
                seed(shell, "/work/loose", "codex", cx);
                seed(shell, "/work/old", "codex", cx);
                let offered = shell.filter_projects(cx);
                assert_eq!(offered, ["/work/kept", "/work/loose"]);
                let labels: Vec<String> = shell
                    .filter_menu_items(cx)
                    .into_iter()
                    .filter_map(|item| match item {
                        MenuItem::Action(a) => Some(a.id.to_string()),
                        _ => None,
                    })
                    .filter(|id| id.starts_with("project:"))
                    .collect();
                assert_eq!(
                    labels,
                    ["project:", "project:/work/kept", "project:/work/loose"]
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn the_provider_list_follows_the_project_filter(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                clear(shell);
                shell.workspace.add_project("/work/proj-x");
                shell.workspace.add_project("/work/proj-y");
                shell.workspace.project = "/work/proj-x".into();
                seed(shell, "/work/proj-x", "codex", cx);
                seed(shell, "/work/proj-y", "claude", cx);
                let providers = |shell: &Shell, cx: &App| -> Vec<String> {
                    shell
                        .filter_menu_items(cx)
                        .into_iter()
                        .filter_map(|item| match item {
                            MenuItem::Action(a) => Some(a.id.to_string()),
                            _ => None,
                        })
                        .filter(|id| id.starts_with("provider:"))
                        .collect()
                };
                assert_eq!(providers(shell, cx), ["provider:claude", "provider:codex"]);
                shell.change_session_filter("project:/work/proj-y", cx);
                assert_eq!(providers(shell, cx), ["provider:claude"]);
                shell.change_session_filter("project:/work/proj-x", cx);
                assert_eq!(providers(shell, cx), ["provider:codex"]);
            })
            .unwrap();
    }

    #[gpui::test]
    fn an_archived_projects_sessions_are_hidden_from_all_and_from_its_filter(
        cx: &mut TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                clear(shell);
                shell.workspace.projects = vec!["/work/kept".into()];
                shell.workspace.archived_projects = vec!["/work/old".into()];
                shell.workspace.project = "/work/kept".into();
                let kept = seed(shell, "/work/kept", "codex", cx);
                seed(shell, "/work/old", "codex", cx);
                assert_eq!(shell.sidebar_session_ids(cx), [kept]);
                shell.workspace.session_filters.project = Some("/work/old".into());
                assert!(shell.sidebar_session_ids(cx).is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn archiving_the_filtered_project_returns_the_filter_to_all(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.workspace.add_project("/work/proj-x");
                shell.workspace.add_project("/work/proj-y");
                shell.workspace.session_filters.project = Some("/work/proj-y".into());
                shell.archive_project("/work/proj-y", w, cx);
                assert_eq!(shell.workspace.session_filters.project, None);
            })
            .unwrap();
    }

    #[gpui::test]
    fn a_project_only_sees_the_global_folders_that_hold_its_own_sessions(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                clear(shell);
                let (x, y, z) = ("/work/proj-x", "/work/proj-y", "/work/proj-z");
                let in_x = seed(shell, x, "codex", cx);
                let also_x = seed(shell, x, "codex", cx);
                let in_y = seed(shell, y, "codex", cx);
                shell
                    .groups
                    .create_folder(&[in_x, in_y, also_x], "mixed".into());
                let lone_y = seed(shell, y, "codex", cx);
                shell.groups.create_folder(&[lone_y], "only-y".into());
                let ids = |folders: Vec<monocode_core::session_groups::Folder>| {
                    folders
                        .into_iter()
                        .map(|f| (f.id, f.session_ids))
                        .collect::<Vec<_>>()
                };
                assert_eq!(
                    ids(shell.project_folders(x)),
                    [("mixed".to_owned(), vec![in_x, also_x])]
                );
                assert_eq!(
                    ids(shell.project_folders(y)),
                    [
                        ("only-y".to_owned(), vec![lone_y]),
                        ("mixed".to_owned(), vec![in_y])
                    ]
                );
                assert!(shell.project_folders(z).is_empty());
            })
            .unwrap();
    }

    /// The sessions the store holds for `cwd`.
    fn sessions_in(shell: &Shell, cwd: &str) -> Vec<i64> {
        shell
            .session_summaries
            .values()
            .filter(|s| s.cwd == cwd)
            .map(|s| s.id)
            .collect()
    }

    #[gpui::test]
    fn new_session_under_a_project_filter_opens_in_the_filtered_project(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let (x, y) = (folder("x"), folder("y"));
        window
            .update(cx, |shell, _, cx| {
                shell.workspace.add_project(&x);
                shell.workspace.add_project(&y);
                shell.workspace.project = x.clone();
                shell.workspace.active = None;
                shell.change_session_filter(&format!("project:{y}"), cx);
                shell.new_chat(cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(
                    shell.workspace.project, y,
                    "the filtered project is current"
                );
                let new = sessions_in(shell, &y);
                assert_eq!(new.len(), 1);
                assert_eq!(shell.workspace.active, Some(new[0]), "and the chat is open");
                assert!(sessions_in(shell, &x).is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn new_session_under_all_uses_the_current_project(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let (x, y) = (folder("x"), folder("y"));
        window
            .update(cx, |shell, _, cx| {
                shell.workspace.add_project(&x);
                shell.workspace.add_project(&y);
                shell.workspace.project = x.clone();
                shell.workspace.active = None;
                shell.new_chat(cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.workspace.project, x);
                let new = sessions_in(shell, &x);
                assert_eq!(new.len(), 1);
                assert_eq!(shell.workspace.active, Some(new[0]));
                assert!(sessions_in(shell, &y).is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn switching_project_under_a_filter_makes_no_empty_session_in_the_filtered_project(
        cx: &mut TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let (x, y) = (folder("x"), folder("y"));
        window
            .update(cx, |shell, w, cx| {
                shell.workspace.add_project(&x);
                shell.workspace.add_project(&y);
                shell.workspace.project = y.clone();
                shell.change_session_filter(&format!("project:{y}"), cx);
                shell.select_project(x.clone(), w, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |shell, _, _| {
                assert_eq!(shell.workspace.project, x);
                assert!(sessions_in(shell, &y).is_empty(), "no blank leaked into Y");
                let blanks = sessions_in(shell, &x);
                assert_eq!(blanks.len(), 1);
                assert_eq!(shell.workspace.active, Some(blanks[0]));
            })
            .unwrap();
    }

    #[gpui::test]
    fn typing_in_the_session_search_narrows_the_list(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        let (a, b) = window
            .update(cx, |shell, _, cx| {
                clear(shell);
                shell.workspace.add_project("/work/proj-x");
                shell.workspace.project = "/work/proj-x".into();
                let a = seed(shell, "/work/proj-x", "codex", cx);
                let b = seed(shell, "/work/proj-x", "claude", cx);
                shell.sessions[&a].update(cx, |s, _| s.summary.title = "Quarterly plan".into());
                shell.sessions[&b].update(cx, |s, _| s.summary.title = "Bug triage".into());
                shell.invalidate_chrome(cx);
                assert_eq!(shell.sidebar_session_ids(cx).len(), 2);
                (a, b)
            })
            .unwrap();
        let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
        visual.run_until_parked();
        let field = visual.debug_bounds("sidebar-session-search").unwrap();
        visual.simulate_click(field.center(), Default::default());
        visual.simulate_input("QUARTERLY");
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert_eq!(shell.query, "quarterly");
                assert_eq!(shell.sidebar_session_ids(cx), [a]);
            })
            .unwrap();
        // Clearing the field lists everything again; the repository matches too.
        window
            .update(visual, |shell, _, cx| {
                shell
                    .session_search
                    .update(cx, |input, cx| input.set_text(String::new(), cx));
            })
            .unwrap();
        visual.run_until_parked();
        window
            .update(visual, |shell, _, cx| {
                assert!(shell.query.is_empty());
                let ids: HashSet<_> = shell.sidebar_session_ids(cx).into_iter().collect();
                assert_eq!(ids, HashSet::from([a, b]));
            })
            .unwrap();
    }

    #[gpui::test]
    fn worktree_focus_narrows_only_its_own_project(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                clear(shell);
                let (x, y) = ("/work/proj-x", "/work/proj-y");
                shell.workspace.add_project(x);
                shell.workspace.add_project(y);
                shell.workspace.project = x.into();
                let main_x = seed(shell, x, "codex", cx);
                let copy_x = seed(shell, x, "codex", cx);
                let in_y = seed(shell, y, "claude", cx);
                shell
                    .session_worktrees
                    .insert(copy_x, Some("/work/proj-x-copy".into()));
                shell.worktree_focus.insert(
                    x.into(),
                    crate::worktree_switcher::WorktreeFocus {
                        path: "/work/proj-x-copy".into(),
                        branch: None,
                    },
                );
                // Under All a focus hides nothing, whichever project is current, and
                // switching project neither changes the list nor its scroll scope.
                let all: HashSet<_> = shell.sidebar_session_ids(cx).into_iter().collect();
                assert_eq!(all, HashSet::from([main_x, copy_x, in_y]));
                let scope = shell.sidebar_scope();
                shell.workspace.project = y.into();
                let still: HashSet<_> = shell.sidebar_session_ids(cx).into_iter().collect();
                assert_eq!(still, all);
                assert_eq!(shell.sidebar_scope(), scope);
                // Clicking a session of X outside the focus makes X current: it stays listed.
                shell.workspace.project = x.into();
                let after_click: HashSet<_> = shell.sidebar_session_ids(cx).into_iter().collect();
                assert_eq!(after_click, all);
                assert_eq!(shell.sidebar_scope(), scope);
                // The focus narrows only its own project, and only under that project's filter.
                shell.change_session_filter("project:/work/proj-x", cx);
                assert_eq!(shell.sidebar_session_ids(cx), [copy_x]);
                shell.change_session_filter("project:/work/proj-y", cx);
                assert_eq!(shell.sidebar_session_ids(cx), [in_y]);
            })
            .unwrap();
    }

    #[gpui::test]
    fn sessions_never_listed_stay_out_of_all_and_out_of_a_project_filter(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, cx| {
                clear(shell);
                shell.workspace.add_project("/work/proj-x");
                shell.workspace.project = "/work/proj-x".into();
                let shown = seed(shell, "/work/proj-x", "codex", cx);
                let empty = seed(shell, "/work/proj-x", "codex", cx);
                shell.sessions[&empty].update(cx, |s, _| s.summary.has_messages = false);
                let sidebar_hidden = seed(shell, "/work/proj-x", "codex", cx);
                shell.sidebar_hidden_sessions.insert(sidebar_hidden);
                let step = seed(shell, "/work/proj-x", "codex", cx);
                shell.workflow_step_started(
                    step,
                    "step",
                    monocode_core::store::WorkflowStepMark {
                        workflow_id: "w".into(),
                        run_id: "r".into(),
                        node_id: "n".into(),
                    },
                    cx,
                );
                let worker = seed(shell, "/work/proj-x", "codex", cx);
                shell.orchestration_summaries.insert(
                    shown,
                    monocode_core::orchestration::Summary {
                        live: false,
                        tasks: vec![monocode_core::orchestration::SummaryTask {
                            session: Some(worker),
                            title: "Write the tests".into(),
                            provider: "codex".into(),
                            model: None,
                            status: "completed".into(),
                        }],
                    },
                );
                let chief = seed(shell, "/work/proj-x", "codex", cx);
                let habit = seed(shell, "/work/proj-x", "codex", cx);
                let monos = shell.monos.clone().unwrap();
                monos.update(cx, |monos, _| {
                    monos.roster.hidden_sessions.push(chief);
                    monos.roster.hidden_sessions.push(habit);
                });
                assert_eq!(shell.sidebar_session_ids(cx), [shown]);
                shell.change_session_filter("project:/work/proj-x", cx);
                assert_eq!(shell.sidebar_session_ids(cx), [shown]);
                // The Project section never offers a project only hidden chats live in.
                shell.workspace.session_filters.project = None;
                shell.workspace.projects.clear();
                shell.sessions[&shown].update(cx, |s, _| s.summary.has_messages = false);
                assert!(shell.filter_projects(cx).is_empty());
            })
            .unwrap();
    }

    #[gpui::test]
    fn opening_a_session_of_an_unlisted_project_adds_it_but_never_unarchives(
        cx: &mut TestAppContext,
    ) {
        let (window, _, _) = super::super::tests::window(cx);
        let (loose, archived) = (folder("loose"), folder("archived"));
        let b = window
            .update(cx, |shell, w, cx| {
                clear(shell);
                let a = seed(shell, &loose, "codex", cx);
                let b = seed(shell, &archived, "codex", cx);
                shell.workspace.archived_projects = vec![archived.clone()];
                assert!(!shell.workspace.projects.contains(&loose));
                // Listed under All before it is a project of the app.
                let listed = shell.sidebar_session_ids(cx);
                assert!(listed.contains(&a) && !listed.contains(&b));
                shell.open(a, w, cx);
                b
            })
            .unwrap();
        window
            .update(cx, |shell, w, cx| {
                assert_eq!(shell.workspace.project, loose);
                assert!(shell.workspace.projects.contains(&loose));
                shell.open(b, w, cx);
                assert_eq!(shell.workspace.project, archived);
                assert!(!shell.workspace.projects.contains(&archived));
                assert_eq!(
                    shell.workspace.archived_projects,
                    std::slice::from_ref(&archived)
                );
                let state: Workspace =
                    serde_json::from_str(&shell.latest_state.lock().unwrap()).unwrap();
                assert!(state.projects.contains(&loose));
                assert_eq!(state.archived_projects, std::slice::from_ref(&archived));
            })
            .unwrap();
    }

    #[gpui::test]
    fn opening_a_session_of_a_missing_folder_adds_no_project(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, w, cx| {
                clear(shell);
                let gone = seed(shell, "/work/never-created-folder", "codex", cx);
                shell.open(gone, w, cx);
                assert!(
                    !shell
                        .workspace
                        .projects
                        .iter()
                        .any(|p| p == "/work/never-created-folder")
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn terminals_and_actions_refuse_a_project_without_a_folder(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, w, cx| {
                shell.workspace.project = "~".into();
                shell.workspace.active = None;
                let docks = shell.terminals.values().map(Vec::len).sum::<usize>();
                shell.workspace.actions.insert(
                    "~".into(),
                    vec![crate::workspace::ProjectAction {
                        id: "a".into(),
                        name: "Deploy".into(),
                        command: "echo hi".into(),
                        icon: "play".into(),
                    }],
                );
                shell.run_action("a", w, cx);
                assert!(shell.error.is_some(), "the refusal is shown");
                assert_eq!(shell.terminals.values().map(Vec::len).sum::<usize>(), docks);
                assert!(!shell.workspace.docks.contains_key("~"));
                shell.error = None;
                shell.new_terminal(w, cx);
                assert!(shell.error.is_some());
                assert!(!shell.workspace.docks.contains_key("~"));
            })
            .unwrap();
    }

    #[gpui::test]
    fn changing_the_current_project_under_all_keeps_the_list_scope(cx: &mut TestAppContext) {
        let (window, _, _) = super::super::tests::window(cx);
        window
            .update(cx, |shell, _, _| {
                let before = shell.sidebar_scope();
                shell.workspace.project = "/work/somewhere-else".into();
                assert_eq!(shell.sidebar_scope(), before);
                shell.workspace.session_filters.project = Some("/work/a".into());
                let filtered = shell.sidebar_scope();
                assert_ne!(filtered, before);
                shell.workspace.project = "/work/a".into();
                assert_eq!(shell.sidebar_scope(), filtered);
            })
            .unwrap();
    }
}
