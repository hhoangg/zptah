//! What the global workflow runner asks of the shell: which projects the app has, the defaults of
//! a new session, installing a session a run started, and the run summary notification.
use super::*;
use monocode_core::agent::Settings;

/// The settings a new workflow session starts from: the app's defaults for the harness (the
/// node's, else the app's default one), read on the UI thread.
pub(crate) struct WorkflowDefaults {
    defaults: session_loading::NewSessionDefaults,
    kind: Kind,
}

impl WorkflowDefaults {
    pub(crate) fn kind(&self) -> Kind {
        self.kind
    }

    /// Creates the (chat) session row and its starting settings. Call off the UI thread.
    pub(crate) fn create(
        self,
        store: &monocode_core::store::Store,
        cwd: &str,
    ) -> Result<(Session, Settings), String> {
        self.defaults.create(store, cwd, None)
    }
}

/// A session a workflow run started for one of its steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StepSession {
    /// The persisted id run files hold.
    pub persisted: String,
    pub mark: monocode_core::store::WorkflowStepMark,
}

impl Shell {
    /// Whether session `id` belongs to a workflow step. Such a session is never listed in the
    /// sidebar, the phone and web catalog or the title tabs: its run page shows it.
    pub(crate) fn is_workflow_step(&self, id: i64) -> bool {
        self.workflow_steps.contains_key(&id)
    }

    /// A workflow started session `id` for a step. The store marked it when the row was made;
    /// this marks it in the shell before the session is installed.
    pub(crate) fn workflow_step_started(
        &mut self,
        id: i64,
        persisted: &str,
        mark: monocode_core::store::WorkflowStepMark,
        cx: &mut Context<Self>,
    ) {
        let step = StepSession {
            persisted: persisted.to_owned(),
            mark,
        };
        if self.workflow_steps.insert(id, step.clone()) != Some(step) {
            self.notify_sidebar(cx);
        }
    }

    /// The run is done with step session `local`. A terminal step's CLI that nothing shows any
    /// more ends with it.
    pub(crate) fn workflow_step_released(&mut self, local: i64, cx: &mut Context<Self>) {
        if self.step_tuis.remove(&local) {
            self.update_chat_visibility(cx);
        }
    }

    /// Reads the marks the store holds, once at startup and before the first frame: the table is
    /// small, and a list drawn or pushed to a phone before the marks arrived would show the
    /// sessions of every step. They are not taken from the run files, so the sessions of a
    /// pruned run stay marked.
    pub(crate) fn load_workflow_steps(&mut self, cx: &mut Context<Self>) {
        let Ok(db) = locked(&self.store) else {
            return;
        };
        let Ok(marks) = db.workflow_step_sessions() else {
            return;
        };
        let steps: Vec<_> = marks
            .into_iter()
            .filter_map(|(persisted, mark)| {
                let id = db.resolve_workflow_session_id(&persisted)?;
                Some((id, StepSession { persisted, mark }))
            })
            .collect();
        drop(db);
        self.workflow_steps.extend(steps);
        self.notify_sidebar(cx);
    }

    /// The workflows entity (there is one per app).
    pub(crate) fn workflows(&self) -> Option<Entity<crate::workflows::Workflows>> {
        self.workflows.clone()
    }

    /// The app project a workflow step names, by full path or folder name. A project the app does
    /// not have is refused.
    pub(crate) fn workflow_project(&self, requested: &str) -> Option<String> {
        let requested = requested.trim();
        if requested.is_empty() {
            return None;
        }
        // The project that is open counts too, whether or not the rail lists it yet.
        let mut projects = self.workspace.projects.clone();
        if !self.workspace.project.is_empty() && !projects.contains(&self.workspace.project) {
            projects.push(self.workspace.project.clone());
        }
        monocode_core::mono::resolve_project(&projects, requested).ok()
    }

    /// The defaults of a new session in `project`: `harness` when the node names one, else the
    /// app's default harness for new sessions. The model, effort, account and access follow the
    /// app's own choices for that harness.
    pub(crate) fn workflow_defaults(
        &self,
        project: &str,
        harness: Option<Kind>,
        surface: Surface,
        cx: &App,
    ) -> WorkflowDefaults {
        let choice = match harness {
            Some(kind) => {
                new_chat_choice::NewChatChoice::explicit(&self.workspace.preferences, project, kind)
            }
            None => self.new_chat_choice(project),
        };
        let kind = choice.kind;
        WorkflowDefaults {
            defaults: session_loading::NewSessionDefaults::read(choice, project, surface, cx),
            kind,
        }
    }

    /// The harness and model a new session in `project` starts with: `harness` when the node
    /// names one, else the app's default harness, each with its default model.
    pub(crate) fn workflow_default_choice(
        &self,
        project: &str,
        harness: Option<Kind>,
    ) -> (Kind, Option<String>) {
        let choice = match harness {
            Some(kind) => {
                new_chat_choice::NewChatChoice::explicit(&self.workspace.preferences, project, kind)
            }
            None => self.new_chat_choice(project),
        };
        (choice.kind, choice.model)
    }

    /// Shows a run summary: attached to `session` as `agentFinished` (desktop and phone) when the
    /// run has one, else as a desktop notification of its own.
    pub(crate) fn workflow_notice(
        &mut self,
        session: Option<i64>,
        title: &str,
        body: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(summary) = session.and_then(|id| self.session_summaries.get(&id).cloned()) {
            self.deliver_session_notice(&summary, "agentFinished", body, None, cx);
            return;
        }
        self.deliver_plain_notice(title, body);
    }
}
