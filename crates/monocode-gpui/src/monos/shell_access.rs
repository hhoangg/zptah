//! What Monos and the shell exchange: the plain types, and the `ShellAccess` trait object through
//! which `monos` and `workflows` reach a live shell. They name no item of the shell: the shell
//! re-exports the types under their old names and implements the trait in `shell::monos_access`.
use crate::conversation::Conversation;
use crate::pane_layout::Edge;
use crate::runtime::Database;
use crate::workflows::{WaitChoice, WorkflowDefaults};
use gpui::{AnyElement, App, AsyncApp, Entity, SharedString, Task, Window};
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
use std::{any::Any, ops::Deref, rc::Rc};

pub(crate) struct MonoSession {
    pub id: i64,
    pub title: String,
    pub cwd: String,
    pub busy: bool,
    pub has_messages: bool,
    pub archived: bool,
    pub updated_at: u64,
    pub needs_input: bool,
    /// Its codespace or sandbox failed to start; it waits for Retry and is not working.
    pub start_failed: bool,
    pub branch: Option<String>,
    pub model: SharedString,
    /// Runs on a codespace or a sandbox rather than on this machine.
    pub cloud: bool,
}

/// What a delete did about the provider session files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FilesOutcome {
    /// Something was removed from disk.
    Removed,
    /// There was nothing to remove, or the harness has no cleanup.
    Nothing,
    /// The session is deleted but these problems may have left files behind.
    Failed(Vec<String>),
}

/// Why an app archive did not finish, and whether the session got archived anyway (its local
/// copy was saved), so a caller undoes its own bookkeeping only when nothing was archived.
#[derive(Debug)]
pub(crate) struct ArchiveFailure {
    pub message: String,
    pub archived: bool,
}
impl ArchiveFailure {
    pub(crate) fn untouched(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            archived: false,
        }
    }
}

/// Where a new session opens: beside the session with this id, on this edge (`None`: a tab).
pub(crate) type Placement = Option<(i64, Edge)>;

/// Who asked for a remote update.
#[derive(Clone, Debug)]
pub(crate) enum UpdateOrigin {
    /// A Mono, from its chat session `session`.
    Mono {
        id: String,
        name: String,
        session: i64,
    },
    /// A paired web device or phone.
    Device { name: String },
}
impl UpdateOrigin {
    pub(crate) fn kind(&self) -> &'static str {
        match self {
            UpdateOrigin::Mono { .. } => "mono",
            UpdateOrigin::Device { .. } => "device",
        }
    }
    pub(crate) fn name(&self) -> &str {
        match self {
            UpdateOrigin::Mono { name, .. } | UpdateOrigin::Device { name } => name,
        }
    }
}

/// The answer to the caller, and what starts once it was sent.
pub(crate) struct UpdateReply {
    pub value: Value,
    pub begin: Option<UpdateBegin>,
}

/// An accepted update that has not started: what the shell keeps to start it, or to forget it.
pub(crate) trait PendingUpdate {
    /// The install can no longer start (the window is gone): forget the request, so nothing
    /// stays recorded or locked for an update that never began.
    fn abandon(self: Box<Self>, store: &Database, cx: &mut App);
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
}

/// A [`PendingUpdate`] handed through the reply; only the shell that made it can start it.
pub(crate) struct UpdateBegin(Box<dyn PendingUpdate>);
impl UpdateBegin {
    pub(crate) fn new(pending: impl PendingUpdate + 'static) -> Self {
        Self(Box::new(pending))
    }
    pub(crate) fn abandon(self, store: &Database, cx: &mut App) {
        self.0.abandon(store, cx)
    }
    pub(crate) fn into_any(self) -> Box<dyn Any> {
        self.0.into_any()
    }
}

/// What `monos` and `workflows` call on the live shell. A reader returns `None` when the shell
/// is gone; a mutator returns the result of updating the shell entity, which is an error then.
/// Each method is the shell method of the same name, called in the shell's own context, so the
/// order of borrows, re-entrancy and notifications are those of a direct call.
pub(crate) trait ShellAccess: 'static {
    /// The shell still exists.
    fn is_alive(&self) -> bool;
    /// The concrete link, for the test helper that reaches the shell entity behind a handle.
    #[allow(dead_code)]
    fn as_any(&self) -> &dyn Any;

    // Readers.
    fn mono_session_views(&self, cx: &App) -> Option<Vec<MonoSession>>;
    fn mono_session_entity(&self, id: i64, cx: &App) -> Option<Entity<Conversation>>;
    fn cloud_badge_of(&self, id: i64, cx: &App) -> Option<crate::cloud_mark::CloudBadge>;
    fn mono_cloud_badge(&self, id: i64, cx: &App) -> Option<AnyElement>;
    fn mono_cloud_label(&self, id: i64, cx: &App) -> Option<String>;
    fn mono_is_worker(&self, id: i64, cx: &App) -> Option<bool>;
    fn mono_groups(&self, project: &str, cx: &App) -> Option<Groups>;
    fn cloud_archive_in_progress(&self, id: i64, cx: &App) -> Option<bool>;
    fn cloud_busy_snapshot(&self, cx: &App) -> Option<crate::cloud_actions::LiveBusy>;
    fn refuse_new_session_on(&self, target: &CloudTarget, cx: &App) -> Option<Result<(), String>>;
    fn chief_known_projects(
        &self,
        mono_projects: Vec<String>,
        cx: &App,
    ) -> Option<Vec<(String, String)>>;
    fn chief_catalog(&self, cx: &App) -> Option<super::chief::Catalog>;
    /// The appearance saved for a project path, `None` when there is none or the shell is gone.
    fn project_appearance(&self, path: &str, cx: &App) -> Option<ProjectAppearance>;
    fn projects(&self, cx: &App) -> Option<Vec<String>>;
    fn api_move_status(&self, project: &str, id: i64, cx: &App) -> Option<Result<Value, String>>;
    fn workflow_session_line(&self, id: i64, cx: &App) -> Option<String>;
    fn workflow_project(&self, requested: &str, cx: &App) -> Option<String>;
    fn workflow_defaults(
        &self,
        project: &str,
        harness: Option<Kind>,
        surface: Surface,
        cx: &App,
    ) -> Option<WorkflowDefaults>;
    fn workflow_default_choice(
        &self,
        project: &str,
        harness: Option<Kind>,
        cx: &App,
    ) -> Option<(Kind, Option<String>)>;
    fn worktree_users(&self, path: &str, cx: &App) -> Option<Result<Vec<i64>, String>>;
    fn workflow_tui_summary(&self, id: i64, cx: &App) -> Option<Session>;
    fn workflow_tui_dir(&self, id: i64, cx: &App) -> Option<String>;

    // Mutators.
    fn app_placement(
        &self,
        input: &Value,
        caller: i64,
        project: &str,
        cx: &mut App,
    ) -> gpui::Result<Result<Placement, String>>;
    fn mono_ensure_session(
        &self,
        id: i64,
        cx: &mut App,
    ) -> gpui::Result<Option<Entity<Conversation>>>;
    fn mono_install_app(
        &self,
        summary: Session,
        settings: Settings,
        draft: bool,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn mono_link_started(&self, child: i64, parent: i64, cx: &mut App) -> gpui::Result<()>;
    fn mono_track_sessions(&self, ids: Vec<i64>, cx: &mut App) -> gpui::Result<()>;
    fn mono_apply_groups(
        &self,
        project: String,
        groups: Groups,
        cx: &mut App,
    ) -> gpui::Result<async_channel::Receiver<Result<(), String>>>;
    fn mono_archive(
        &self,
        id: i64,
        reply: async_channel::Sender<Result<Value, ArchiveFailure>>,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn api_move_to_cloud(
        &self,
        project: &str,
        request: MoveToCloud,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>>;
    fn api_cancel_move(
        &self,
        project: &str,
        id: i64,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>>;
    fn remote_update(
        &self,
        origin: UpdateOrigin,
        request: Request,
        cx: &mut App,
    ) -> gpui::Result<Task<Result<UpdateReply, String>>>;
    fn remote_update_begin(&self, begin: UpdateBegin, cx: &mut App) -> gpui::Result<()>;
    fn mono_projects_call(
        &self,
        mono: &str,
        action: &str,
        input: &Value,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>>;
    fn mono_terminals_call(
        &self,
        mono: &str,
        project: &str,
        action: &str,
        input: &Value,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>>;
    fn deliver_chief_notice(
        &self,
        session: i64,
        chief_name: &str,
        body: &str,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn chief_start_session(
        &self,
        cwd: &str,
        title: Option<&str>,
        text: String,
        cx: &mut App,
    ) -> gpui::Result<Result<(i64, String), String>>;
    fn keep_visible_idle_agents(&self, cx: &mut App) -> gpui::Result<()>;
    fn workflow_answer_wait(&self, id: i64, choice: WaitChoice, cx: &mut App) -> gpui::Result<()>;
    fn workflow_session_surface(&self, id: i64, cx: &mut App) -> gpui::Result<Option<AnyElement>>;
    fn workflow_step_started(
        &self,
        id: i64,
        persisted: &str,
        mark: WorkflowStepMark,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn workflow_install_tui(
        &self,
        summary: Session,
        settings: &Settings,
        prompt: &str,
        cx: &mut App,
    ) -> gpui::Result<bool>;
    fn worktree_detached(
        &self,
        detached: Vec<(Session, Settings)>,
        path: &str,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn worktree_reattached(
        &self,
        back: Vec<(Session, Settings)>,
        path: &str,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn workflow_notice(
        &self,
        session: Option<i64>,
        title: &str,
        body: &str,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn workflow_needs_you(&self, id: i64, body: &str, cx: &mut App) -> gpui::Result<()>;
    fn workflow_stop_tui(&self, id: i64, cx: &mut App) -> gpui::Result<()>;
    fn workflow_step_released(&self, local: i64, cx: &mut App) -> gpui::Result<()>;
    /// Notifies the shell entity (a redraw of what shows a workflow wait or a run).
    fn notify(&self, cx: &mut App) -> gpui::Result<()>;

    // Mutators that need the window.
    fn forget_deleted_cloud(
        &self,
        target: &CloudRef,
        ids: &[i64],
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn mono_delete_with_files(
        &self,
        id: i64,
        report: async_channel::Sender<Result<FilesOutcome, String>>,
        input: &Value,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn app_delete_removing_worktree(
        &self,
        id: i64,
        reply: async_channel::Sender<Result<Value, String>>,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn app_archive_cloud(
        &self,
        id: i64,
        choice: &str,
        backup: bool,
        reply: async_channel::Sender<Result<Value, ArchiveFailure>>,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn mono_remove(
        &self,
        id: i64,
        delete: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn app_place_launch(
        &self,
        id: i64,
        placement: Placement,
        reveal: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<()>;
    fn api_move_to_local(
        &self,
        project: &str,
        id: i64,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui::Result<Result<Value, String>>;
    fn settle_mono_focus(&self, window: &mut Window, cx: &mut App) -> gpui::Result<()>;
    #[cfg(any(target_os = "macos", test, feature = "test-support"))]
    fn request_quit(&self, window: &mut Window, cx: &mut App) -> gpui::Result<()>;
    #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
    fn mono_quick_compose(&self, window: &mut Window, cx: &mut App) -> gpui::Result<()>;
    /// Shows session `id`, as a click on it in the sidebar does.
    fn open(&self, id: i64, window: &mut Window, cx: &mut App) -> gpui::Result<()>;
    fn close_mono_tab(&self, id: &str, window: &mut Window, cx: &mut App) -> gpui::Result<()>;
    fn click_mono_tab(&self, id: &str, window: &mut Window, cx: &mut App) -> gpui::Result<()>;
    /// `Shell::close_mono_overview` from a task: in the window the shell is shown in.
    fn close_mono_overview_in(&self, cx: &mut AsyncApp) -> gpui::Result<()>;
    fn preview_local_path(&self, raw: &str, window: &mut Window, cx: &mut App) -> gpui::Result<()>;
}

/// The shell as `monos` and `workflows` hold it. Cloning shares the one link.
#[derive(Clone)]
pub(crate) struct ShellHandle(Rc<dyn ShellAccess>);
impl ShellHandle {
    pub(crate) fn new(access: impl ShellAccess) -> Self {
        Self(Rc::new(access))
    }
}
impl Deref for ShellHandle {
    type Target = dyn ShellAccess;
    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}
impl super::cards::LaunchSource for ShellHandle {
    fn mono_session_views(&self, cx: &App) -> Vec<MonoSession> {
        ShellAccess::mono_session_views(&**self, cx).unwrap_or_default()
    }
    fn mono_session_entity(&self, id: i64, cx: &App) -> Option<Entity<Conversation>> {
        ShellAccess::mono_session_entity(&**self, id, cx)
    }
    fn cloud_badge_of(&self, id: i64, cx: &App) -> Option<crate::cloud_mark::CloudBadge> {
        ShellAccess::cloud_badge_of(&**self, id, cx)
    }
}
