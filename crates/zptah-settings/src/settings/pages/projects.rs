//! ProjectsPage: each project's own settings, its worktrees and the archive. They were the
//! Worktrees and Archive pages, plus a way into the Project settings dialog.
use crate::settings::{
    SettingsEvent, SettingsView,
    widgets::{note, secondary_button},
};
use gpui::{AnyElement, Context, SharedString, div, prelude::*};

impl SettingsView {
    pub(super) fn projects_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut page = vec![self.project_settings_group(cx), self.worktrees_group(cx)];
        page.extend(self.archive_page(cx));
        page
    }

    /// One row per known project, each with a button that opens the Project settings dialog.
    fn project_settings_group(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let projects = self.ctx.projects.clone();
        let rows = if projects.is_empty() {
            vec![note("Add a project to open its settings.")]
        } else {
            projects
                .into_iter()
                .enumerate()
                .map(|(ix, (path, label))| {
                    let open = path.clone();
                    let controls = vec![
                        secondary_button(
                            SharedString::from(format!("open-project-settings-{ix}")),
                            format!("Open settings for {label}"),
                            false,
                            false,
                        )
                        .debug_selector(move || format!("open-project-settings-{ix}"))
                        .child("Open...")
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(SettingsEvent::OpenProjectSettings(open.clone()))
                        }))
                        .into_any_element(),
                    ];
                    self.row(
                        None,
                        ix == 0,
                        div().truncate().child(label),
                        Some(path.into()),
                        controls,
                    )
                })
                .collect()
        };
        self.group(
            Some("project-settings"),
            true,
            "Project settings",
            Some("Appearance, Cloud and Git identity of each project.".into()),
            None,
            rows,
        )
    }
}
