//! The shell's side of `ShellAccess`: every method calls the shell method of the same name on the
//! shell entity, in the shell's own context, as `monos` and `workflows` did before they held a
//! handle instead of the entity.
use super::Shell;
use crate::conversation::Conversation;
use crate::monos::{
    ArchiveFailure, FilesOutcome, MonoSession, ShellAccess, ShellHandle, UpdateBegin, UpdateOrigin,
    UpdateReply, shell_access::Placement,
};
use crate::workflows::{WaitChoice, WorkflowDefaults};
use gpui::{AnyElement, App, AsyncApp, Entity, Task, WeakEntity, Window};
use monocode_core::{
    agent::Settings,
    app_update::remote::Request,
    cloud_sessions::CloudRef,
    mono::{cloud_api::CloudTarget, move_api::MoveToCloud},
    project_appearance::ProjectAppearance,
    provider::Kind,
    session_groups::Groups,
    store::{Session, WorkflowStepMark},
    surface::Surface,
};
use serde_json::Value;
use std::any::Any;

pub(crate) struct ShellLink(WeakEntity<Shell>);
impl ShellLink {
    pub(crate) fn handle(shell: WeakEntity<Shell>) -> ShellHandle {
        ShellHandle::new(Self(shell))
    }
}

/// Tests reach the shell behind a handle the way they did behind the weak entity.
#[cfg(test)]
pub(crate) trait OwnerShell {
    fn upgrade(&self) -> Option<Entity<Shell>>;
}
#[cfg(test)]
impl OwnerShell for ShellHandle {
    fn upgrade(&self) -> Option<Entity<Shell>> {
        self.as_any().downcast_ref::<ShellLink>()?.0.upgrade()
    }
}

impl ShellAccess for ShellLink {
    fn is_alive(&self) -> bool {
        self.0.upgrade().is_some()
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn mono_session_views(&self, cx: &App) -> Option<Vec<MonoSession>> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).mono_session_views(cx))
    }
    fn mono_session_entity(&self, id: i64, cx: &App) -> Option<Entity<Conversation>> {
        self.0.upgrade()?.read(cx).mono_session_entity(id)
    }
    fn cloud_badge_of(&self, id: i64, cx: &App) -> Option<crate::cloud_mark::CloudBadge> {
        self.0.upgrade()?.read(cx).cloud_badge_of(id)
    }
    fn mono_cloud_badge(&self, id: i64, cx: &App) -> Option<AnyElement> {
        self.0.upgrade()?.read(cx).mono_cloud_badge(id)
    }
    fn mono_cloud_label(&self, id: i64, cx: &App) -> Option<String> {
        self.0.upgrade()?.read(cx).mono_cloud_label(id)
    }
    fn mono_is_worker(&self, id: i64, cx: &App) -> Option<bool> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).mono_is_worker(id))
    }
    fn mono_groups(&self, project: &str, cx: &App) -> Option<Groups> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).mono_groups(project))
    }
    fn cloud_archive_in_progress(&self, id: i64, cx: &App) -> Option<bool> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).cloud_archive_in_progress(id))
    }
    fn cloud_busy_snapshot(&self, cx: &App) -> Option<crate::cloud_actions::LiveBusy> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).cloud_busy_snapshot(cx))
    }
    fn refuse_new_session_on(&self, target: &CloudTarget, cx: &App) -> Option<Result<(), String>> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).refuse_new_session_on(target))
    }
    fn chief_known_projects(
        &self,
        mono_projects: Vec<String>,
        cx: &App,
    ) -> Option<Vec<(String, String)>> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).chief_known_projects(mono_projects))
    }
    fn chief_catalog(&self, cx: &App) -> Option<crate::monos::chief::Catalog> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).chief_catalog(cx))
    }
    fn project_appearance(&self, path: &str, cx: &App) -> Option<ProjectAppearance> {
        self.0
            .upgrade()?
            .read(cx)
            .workspace
            .project_appearance
            .get(path)
            .cloned()
    }
    fn projects(&self, cx: &App) -> Option<Vec<String>> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).workspace.projects.clone())
    }
    fn api_move_status(&self, project: &str, id: i64, cx: &App) -> Option<Result<Value, String>> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).api_move_status(project, id))
    }
    fn workflow_session_line(&self, id: i64, cx: &App) -> Option<String> {
        self.0.upgrade()?.read(cx).workflow_session_line(id, cx)
    }
    fn workflow_project(&self, requested: &str, cx: &App) -> Option<String> {
        self.0.upgrade()?.read(cx).workflow_project(requested)
    }
    fn workflow_defaults(
        &self,
        project: &str,
        harness: Option<Kind>,
        surface: Surface,
        cx: &App,
    ) -> Option<WorkflowDefaults> {
        self.0.upgrade().map(|shell| {
            shell
                .read(cx)
                .workflow_defaults(project, harness, surface, cx)
        })
    }
    fn workflow_default_choice(
        &self,
        project: &str,
        harness: Option<Kind>,
        cx: &App,
    ) -> Option<(Kind, Option<String>)> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).workflow_default_choice(project, harness))
    }
    fn worktree_users(&self, path: &str, cx: &App) -> Option<Result<Vec<i64>, String>> {
        self.0
            .upgrade()
            .map(|shell| shell.read(cx).worktree_users(path, cx))
    }
    fn workflow_tui_summary(&self, id: i64, cx: &App) -> Option<Session> {
        self.0.upgrade()?.read(cx).workflow_tui_summary(id)
    }
    fn workflow_tui_dir(&self, id: i64, cx: &App) -> Option<String> {
        self.0.upgrade()?.read(cx).workflow_tui_dir(id)
    }
    fn app_placement(
        &self,
        input: &Value,
        caller: i64,
        project: &str,
        cx: &mut App,
    ) -> gpui::Result<Result<Placement, String>> {
        self.0.update(cx, |shell, cx| {
            shell.app_placement(input, caller, project, cx)
        })
    }
    fn mono_ensure_session(
        &self,
        id: i64,
        cx: &mut App,
    ) -> gpui::Result<Option<Entity<Conversation>>> {
        self.0
            .update(cx, |shell, cx| shell.mono_ensure_session(id, cx))
    }
    fn mono_install_app(
        &self,
        summary: Session,
        settings: Settings,
        draft: bool,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| {
            shell.mono_install_app(summary, settings, draft, cx)
        })
    }
    fn mono_link_started(&self, child: i64, parent: i64, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.mono_link_started(child, parent, cx))
    }
    fn mono_track_sessions(&self, ids: Vec<i64>, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.mono_track_sessions(ids, cx))
    }
    fn mono_apply_groups(
        &self,
        project: String,
        groups: Groups,
        cx: &mut App,
    ) -> gpui::Result<async_channel::Receiver<Result<(), String>>> {
        self.0
            .update(cx, |shell, cx| shell.mono_apply_groups(project, groups, cx))
    }
    fn mono_archive(
        &self,
        id: i64,
        reply: async_channel::Sender<Result<Value, ArchiveFailure>>,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.mono_archive(id, reply, cx))
    }
    fn api_move_to_cloud(
        &self,
        project: &str,
        request: MoveToCloud,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>> {
        self.0.update(cx, |shell, cx| {
            shell.api_move_to_cloud(project, request, cx)
        })
    }
    fn api_cancel_move(
        &self,
        project: &str,
        id: i64,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>> {
        self.0
            .update(cx, |shell, cx| shell.api_cancel_move(project, id, cx))
    }
    fn remote_update(
        &self,
        origin: UpdateOrigin,
        request: Request,
        cx: &mut App,
    ) -> gpui::Result<Task<Result<UpdateReply, String>>> {
        self.0
            .update(cx, |shell, cx| shell.remote_update(origin, request, cx))
    }
    fn remote_update_begin(&self, begin: UpdateBegin, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.remote_update_begin(begin, cx))
    }
    fn mono_projects_call(
        &self,
        mono: &str,
        action: &str,
        input: &Value,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>> {
        self.0.update(cx, |shell, cx| {
            shell.mono_projects_call(mono, action, input, cx)
        })
    }
    fn mono_terminals_call(
        &self,
        mono: &str,
        project: &str,
        action: &str,
        input: &Value,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>> {
        self.0.update(cx, |shell, cx| {
            shell.mono_terminals_call(mono, project, action, input, cx)
        })
    }
    fn deliver_chief_notice(
        &self,
        session: i64,
        chief_name: &str,
        body: &str,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| {
            shell.deliver_chief_notice(session, chief_name, body, cx)
        })
    }
    fn chief_start_session(
        &self,
        cwd: &str,
        title: Option<&str>,
        text: String,
        cx: &mut App,
    ) -> gpui::Result<Result<(i64, String), String>> {
        self.0.update(cx, |shell, cx| {
            shell.chief_start_session(cwd, title, text, cx)
        })
    }
    fn keep_visible_idle_agents(&self, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.keep_visible_idle_agents(cx))
    }
    fn workflow_answer_wait(&self, id: i64, choice: WaitChoice, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.workflow_answer_wait(id, choice, cx))
    }
    fn workflow_session_surface(&self, id: i64, cx: &mut App) -> gpui::Result<Option<AnyElement>> {
        self.0
            .update(cx, |shell, cx| shell.workflow_session_surface(id, cx))
    }
    fn workflow_step_started(
        &self,
        id: i64,
        persisted: &str,
        mark: WorkflowStepMark,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| {
            shell.workflow_step_started(id, persisted, mark, cx)
        })
    }
    fn workflow_install_tui(
        &self,
        summary: Session,
        settings: &Settings,
        prompt: &str,
        cx: &mut App,
    ) -> gpui::Result<bool> {
        self.0.update(cx, |shell, cx| {
            shell.workflow_install_tui(summary, settings, prompt, cx)
        })
    }
    fn worktree_detached(
        &self,
        detached: Vec<(Session, Settings)>,
        path: &str,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.worktree_detached(detached, path, cx))
    }
    fn worktree_reattached(
        &self,
        back: Vec<(Session, Settings)>,
        path: &str,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.worktree_reattached(back, path, cx))
    }
    fn workflow_notice(
        &self,
        session: Option<i64>,
        title: &str,
        body: &str,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| {
            shell.workflow_notice(session, title, body, cx)
        })
    }
    fn workflow_needs_you(&self, id: i64, body: &str, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.workflow_needs_you(id, body, cx))
    }
    fn workflow_stop_tui(&self, id: i64, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.workflow_stop_tui(id, cx))
    }
    fn workflow_step_released(&self, local: i64, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.workflow_step_released(local, cx))
    }
    fn notify(&self, cx: &mut App) -> gpui::Result<()> {
        self.0.update(cx, |_, cx| cx.notify())
    }
    fn forget_deleted_cloud(
        &self,
        target: &CloudRef,
        ids: &[i64],
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| {
            shell.forget_deleted_cloud(target, ids, window, cx)
        })
    }
    fn mono_delete_with_files(
        &self,
        id: i64,
        report: async_channel::Sender<Result<FilesOutcome, String>>,
        input: &Value,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| {
            shell.mono_delete_with_files(id, report, input, window, cx)
        })
    }
    fn app_delete_removing_worktree(
        &self,
        id: i64,
        reply: async_channel::Sender<Result<Value, String>>,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| {
            shell.app_delete_removing_worktree(id, reply, window, cx)
        })
    }
    fn app_archive_cloud(
        &self,
        id: i64,
        choice: &str,
        backup: bool,
        reply: async_channel::Sender<Result<Value, ArchiveFailure>>,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| {
            shell.app_archive_cloud(id, choice, backup, reply, window, cx)
        })
    }
    fn mono_remove(
        &self,
        id: i64,
        delete: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.mono_remove(id, delete, window, cx))
    }
    fn app_place_launch(
        &self,
        id: i64,
        placement: Placement,
        reveal: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| {
            shell.app_place_launch(id, placement, reveal, window, cx)
        })
    }
    fn api_move_to_local(
        &self,
        project: &str,
        id: i64,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>> {
        self.0.update(cx, |shell, cx| {
            shell.api_move_to_local(project, id, window, cx)
        })
    }
    fn settle_mono_focus(&self, window: &mut Window, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.settle_mono_focus(window, cx))
    }
    #[cfg(any(target_os = "macos", test, feature = "test-support"))]
    fn request_quit(&self, window: &mut Window, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.request_quit(window, cx))
    }
    #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
    fn mono_quick_compose(&self, window: &mut Window, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.mono_quick_compose(window, cx))
    }
    fn open(&self, id: i64, window: &mut Window, cx: &mut App) -> gpui::Result<()> {
        self.0.update(cx, |shell, cx| shell.open(id, window, cx))
    }
    fn close_mono_tab(&self, id: &str, window: &mut Window, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.close_mono_tab(id, window, cx))
    }
    fn click_mono_tab(&self, id: &str, window: &mut Window, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.click_mono_tab(id, window, cx))
    }
    fn close_mono_overview_in(&self, cx: &mut AsyncApp) -> gpui::Result<()> {
        self.0.update_in(cx, |shell, window, cx| {
            shell.close_mono_overview(window, cx)
        })
    }
    fn preview_local_path(&self, raw: &str, window: &mut Window, cx: &mut App) -> gpui::Result<()> {
        self.0
            .update(cx, |shell, cx| shell.preview_local_path(raw, window, cx))
    }
}

impl crate::monos::cards::LaunchSource for Shell {
    fn mono_session_views(&self, cx: &App) -> Vec<MonoSession> {
        Shell::mono_session_views(self, cx)
    }
    fn mono_session_entity(&self, id: i64, _cx: &App) -> Option<Entity<Conversation>> {
        Shell::mono_session_entity(self, id)
    }
    fn cloud_badge_of(&self, id: i64, _cx: &App) -> Option<crate::cloud_mark::CloudBadge> {
        Shell::cloud_badge_of(self, id)
    }
}
