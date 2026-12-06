//! The plain types Monos and the shell exchange. They live here so `monos` and `workflows` name
//! no item of the shell: the shell re-exports them under their old names.
use crate::pane_layout::Edge;
use crate::runtime::Database;
use gpui::{App, SharedString};
use serde_json::Value;
use std::any::Any;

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
