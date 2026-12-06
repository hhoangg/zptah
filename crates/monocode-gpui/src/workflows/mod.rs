//! Workflows: the app-wide runner, its clock and the session start that has no Mono behind it.
//! The files are the global store (`<app data>/workflows/`); the entity owns the runner, what the
//! app keeps while runs go, and the checks that start what is due. The pages (`monos::workflows_ui`)
//! and the Monos' `workflows.*` actions call into it; neither owns a run.
use crate::{
    monos::{Monos, ShellHandle},
    runtime::Database,
};
use gpui::{App, AppContext as _, Context, Entity, WeakEntity};
use monocode_core::mono::workflows::{
    cli::{Signals, StoreHost},
    global::WorkflowsDir,
    model::{Workflow, WorkflowRun},
    models::ModelProbe,
    preflight::Preflight,
};
use std::sync::Arc;

mod decide;
pub(crate) mod events;
mod extract;
mod runner;
mod schedule;
mod sessions;
mod summary;
mod terminal;
mod waits;
pub(crate) mod worktrees;

pub(crate) use runner::{Live, WaitChoice, WorkflowRunner};
#[cfg(any(test, feature = "test-support"))]
pub(crate) use runner::{SessionRequest, WaitNotice};
pub(crate) use schedule::begin_quit;
pub(crate) use sessions::WorkflowDefaults;
pub(crate) use waits::WaitBanner;

/// How the app judges what a workflow needs, injected so tests never reach real CLIs, shells or
/// MCP servers.
#[derive(Clone, Copy)]
pub(crate) struct Probes {
    /// How a harness is probed for the model catalog.
    pub(crate) models: ModelProbe,
    /// How a workflow's `requires` are checked.
    pub(crate) requirements: fn(&Workflow) -> Preflight,
    /// Whether a step's session only gets its prompt in the composer and no turn runs. Tests set
    /// it so no step ever reaches a real CLI; the run then waits for a turn that never comes.
    /// The field does not exist in a real build, so no setting can put a run's prompt aside.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) draft_sessions: bool,
}

impl Probes {
    pub(crate) fn new() -> Self {
        #[cfg(any(test, feature = "test-support"))]
        return Self {
            models: runner::trusting_probe,
            requirements: runner::trusting_preflight,
            draft_sessions: true,
        };
        #[cfg(not(any(test, feature = "test-support")))]
        Self {
            models: monocode_core::mono::workflows::models::native_probe,
            requirements: monocode_core::mono::workflows::preflight::native_preflight,
        }
    }

    /// How a harness is probed when a workflow's models are checked.
    pub(crate) fn probe(&self) -> ModelProbe {
        self.models
    }

    /// How a workflow's `requires` are checked before a run starts.
    pub(crate) fn preflight(&self) -> fn(&Workflow) -> Preflight {
        self.requirements
    }

    /// Swaps how requirements are checked, for a test that wants some missing.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_preflight(&mut self, preflight: fn(&Workflow) -> Preflight) {
        self.requirements = preflight;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_probe(mut self, probe: ModelProbe) -> Self {
        self.models = probe;
        self
    }
}

impl Default for Probes {
    fn default() -> Self {
        Self::new()
    }
}

/// The app's workflows: one runner for every workflow, no Mono owning anything.
pub(crate) struct Workflows {
    pub(in crate::workflows) shell: ShellHandle,
    pub(in crate::workflows) monos: WeakEntity<Monos>,
    pub(in crate::workflows) store: Database,
    pub(in crate::workflows) dir: WorkflowsDir,
    /// What the `workflows.*` actions and the runner tell each other (see `Signals`). Shared with
    /// `Monos`, whose actions read `is_running` and ring `request_check_now`.
    pub(crate) signals: Arc<Signals>,
    pub(in crate::workflows) runner: WorkflowRunner,
    pub(in crate::workflows) live: Live,
    pub(in crate::workflows) checks: schedule::Checks,
    /// How workflows are judged (model catalog and requirements); a test swaps it in one place.
    probes: Probes,
}

impl Workflows {
    /// Makes the entity. It drives the runner and the signals `monos` made (the pages and the
    /// Monos' actions read them there). Called once, when the shell is made.
    pub(crate) fn create(
        store: Database,
        shell: ShellHandle,
        monos: &Entity<Monos>,
        cx: &mut App,
    ) -> Entity<Self> {
        let (signals, runner, dir) = {
            let monos = monos.read(cx);
            (
                monos.workflow_signals.clone(),
                monos.workflows.clone(),
                monos.workflow_dir.clone(),
            )
        };
        let monos_weak = monos.downgrade();
        let this = cx.new(|cx| Self::new(store, shell, monos_weak, signals, runner, dir, cx));
        let weak = this.downgrade();
        monos.update(cx, |monos, _| monos.workflows_entity = Some(weak));
        this
    }

    fn new(
        store: Database,
        shell: ShellHandle,
        monos: WeakEntity<Monos>,
        signals: Arc<Signals>,
        runner: WorkflowRunner,
        dir: WorkflowsDir,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            shell,
            monos,
            store,
            dir,
            runner,
            signals,
            live: Live::new(),
            checks: Default::default(),
            probes: Probes::new(),
        };
        cx.set_global(schedule::QuitTarget(this.runner.clone()));
        this.release_unclaimed_events();
        this.forget_claims_on_removal();
        this.start_workflow_checks(cx);
        this
    }

    /// What the app judges workflows with.
    pub(crate) fn probes(&self) -> Probes {
        self.probes
    }

    /// What the app judges workflows with, for a test to swap.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn probes_mut(&mut self) -> &mut Probes {
        &mut self.probes
    }

    /// The global files, as a host the `workflows.*` actions run on. Blocks (files, CLI probes):
    /// use it off the UI thread. Without a caller it is the user: any app project may be named.
    pub(crate) fn store_host(&self, cx: &App) -> StoreHost {
        let probes = self.probes;
        let host = StoreHost::new(self.dir.clone(), self.signals.clone())
            .with_probe(probes.probe())
            .with_preflight(probes.preflight());
        match crate::monos::workflow_account_check(cx) {
            Some(check) => host.with_accounts(check),
            None => host,
        }
    }

    pub(crate) fn dir(&self) -> &WorkflowsDir {
        &self.dir
    }

    /// Whether the app has any workflow, including entries this version cannot read. It fails
    /// open: a file that is missing is none, but one that cannot be read or is not a JSON list
    /// counts as having workflows, so nobody loses the entry over a file this check cannot judge.
    pub(crate) fn any_workflow(&self) -> bool {
        use monocode_core::mono::{files::WORKFLOWS_FILE, workflows::store::MonoFiles as _};
        has_workflows(self.dir.read(WORKFLOWS_FILE).map(|file| file.text))
    }

    /// Whether the runner holds the run (going, stopping) or a start or resume was claimed for it.
    pub(crate) fn run_is_held(&self, run_id: &str) -> bool {
        self.runner.is_run_live(run_id) || self.signals.has_run_anywhere(run_id)
    }

    /// Whether a resume was asked for the run and is waiting to be claimed. A file that cannot be
    /// read counts as asked: the caller refuses on a guess.
    pub(crate) fn resume_asked_for(&self, run_id: &str) -> bool {
        monocode_core::mono::workflows::store::load_workflows(&self.dir).map_or(true, |file| {
            file.workflows
                .iter()
                .any(|w| w.resume_run_id.as_deref() == Some(run_id))
        })
    }

    /// Whether a run of the workflow is going.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn is_running(&self, workflow_id: &str) -> bool {
        self.runner.is_running(workflow_id)
    }

    /// Workflow runs going now, as `(run id, workflow name)`.
    pub(crate) fn running_workflows(&self) -> Vec<(String, String)> {
        self.runner
            .running()
            .into_iter()
            .map(|(workflow, run)| {
                let name = self
                    .runner
                    .with_run_id(&run, |run| run.definition.name.clone())
                    .unwrap_or(workflow);
                (run, name)
            })
            .collect()
    }

    /// Runs `run` (made by the engine's `start_run`). False when the workflow has no free slot.
    pub(crate) fn start_run(&mut self, run: WorkflowRun, cx: &mut Context<Self>) -> bool {
        let host = self.workflow_host(cx);
        self.runner.start(host, &cx.to_async(), run)
    }

    /// Continues an interrupted run. False when the workflow is running or the run was not
    /// interrupted.
    pub(crate) fn resume_run(&mut self, stored: &WorkflowRun, cx: &mut Context<Self>) -> bool {
        let host = self.workflow_host(cx);
        self.runner.resume(host, &cx.to_async(), stored)
    }

    /// A `workflow.output` call (see `WorkflowRunner::record_output`): the step the caller
    /// session is running gets the values, and the reply says what it still lacks. `ids` are
    /// every id the caller goes by (its local id and the persisted one).
    pub(crate) fn accept_output(
        &mut self,
        ids: &[String],
        input: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        let values = monocode_core::mono::workflows::ordered::Json::from(input);
        let done = self.runner.record_output(ids, &values)?;
        Ok(serde_json::json!({
            "step": done.node_id,
            "round": done.round,
            "recorded": done.recorded,
            "missing": done.missing,
        }))
    }

    /// Stops the run `run_id` of the workflow, or every run it has going when none is named.
    /// False when none was going.
    pub(crate) fn stop_run(&mut self, workflow_id: &str, run_id: Option<&str>) -> bool {
        self.runner.stop(workflow_id, run_id)
    }
}

/// The decision behind `Workflows::any_workflow`, from what reading workflows.json gave.
fn has_workflows(read: Result<Option<String>, String>) -> bool {
    match read {
        // Not there: the user never made one.
        Ok(None) => false,
        Ok(Some(text)) => monocode_core::mono::workflows::parse::read_workflow_file(&text)
            // Not a JSON list: something is there that this check cannot judge.
            .is_none_or(|file| !file.workflows.is_empty() || !file.unreadable.is_empty()),
        // An error other than "not found" (the folder maps that to `Ok(None)`).
        Err(_) => true,
    }
}

#[cfg(test)]
mod has_workflows_tests {
    use super::has_workflows;

    #[test]
    fn a_missing_or_empty_file_has_none() {
        assert!(!has_workflows(Ok(None)));
        assert!(!has_workflows(Ok(Some(String::new()))));
        assert!(!has_workflows(Ok(Some("  \n".into()))));
        assert!(!has_workflows(Ok(Some("[]".into()))));
    }

    #[test]
    fn an_entry_even_an_unreadable_one_counts() {
        assert!(has_workflows(Ok(Some(r#"[{"id": "wf-bbbbbbbb"}]"#.into()))));
        assert!(has_workflows(Ok(Some("[7]".into()))));
    }

    #[test]
    fn a_file_that_cannot_be_judged_fails_open() {
        assert!(has_workflows(Ok(Some("not json".into()))));
        assert!(has_workflows(Ok(Some(r#"{"id": "wf-aaaaaaaa"}"#.into()))));
        assert!(has_workflows(Err("permission denied".into())));
    }
}
