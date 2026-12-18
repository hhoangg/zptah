//! The 16 `workflows.*` app actions a Mono calls through its bridge: port of
//! `agentAppWorkflows.ts`. Field allow-lists, error strings and result shapes are the React
//! app's, because the Mono and the workflow guide read them.
//!
//! `handle` is pure over a `WorkflowHost`: the real one (`StoreHost`) reads and writes the Mono's
//! files; tests use an in-memory one. `run`, `stop` and `resumeRun` only write their request into
//! `workflows.json` (`runRequested`, `stopRequested`, `resumeRunId`) and call
//! `request_check_now`; the runner does the work. Two things can block: probing the model
//! catalog (`native_probe` bounds it) and, for `run`, `resumeRun` and `get` of a workflow with
//! `requires`, the preflight (`native_preflight` waits up to 12 s). Call `handle` off the UI
//! thread.
//!
//! Local times in results (`nextRunAt`, `startedAt`, `endedAt`) read `YYYY-MM-DD HH:MM` in the
//! machine's time zone, where React printed `toLocaleString()`.
use super::global::WorkflowsDir;
use super::guide::workflow_guide;
use super::model::{
    interrupted_instances, left_instances_text, new_workflow_id, with_run_values, Edge, InputValue,
    Node, NodeKind, ReportTo, RequirementKind, RunCaller, RunInstance, RunRequest, RunStatus,
    Workflow, WorkflowRun, QUEUED_RUNS_MAX, WORKFLOWS_MAX, WORKFLOW_DEFINITION_MAX_BYTES,
    WORKFLOW_DESCRIPTION_MAX, WORKFLOW_NAME_MAX,
};
use super::models::{harnesses_used, native_probe, workflow_issues, ModelCatalog, ModelProbe};
use super::ordered::{js_number_text, Json, OrderedMap};
use super::parse::{
    drop_stray_handles, parse_concurrency, parse_decision_model, parse_edge, parse_inputs,
    parse_node, parse_report_to, parse_workspace, read_requires,
};
use super::preflight::{likely_clis, native_preflight, union_requires, Preflight};
use super::queue::{cancel_queued, queue_position, queued_count, queued_fifo};
use super::store::{
    clear_runs, load_runs, load_workflows, to_json, update_workflows, workflow_json,
};
use super::template::js_trim;
use super::validate::{workflow_warnings, WorkflowIssue};
use super::yaml::{
    anchor_node, export_path_problem, export_workflow, finish_import, input_value_problems,
    preview_import, review_texts, summary_review_prompt, ReviewCommand, ReviewPrompt,
    WorkflowDraft,
};
use crate::mono::habits::Schedule;
use chrono::{Local, TimeZone};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// What the actions need from the app. `update` hands the host back to the edit so it can probe
/// the catalog without borrowing the host twice; the edit may run more than once (a save that
/// loses a race is re-applied), and nothing is written when it fails.
pub trait WorkflowHost: Sized {
    fn load(&mut self) -> Result<Vec<Workflow>, String>;
    fn update<T>(
        &mut self,
        edit: impl FnMut(&mut Self, Vec<Workflow>) -> Result<(Vec<Workflow>, T), String>,
    ) -> Result<T, String>;
    /// A workflow's runs, newest first.
    fn runs(&mut self, workflow_id: &str) -> Result<Vec<WorkflowRun>, String>;
    /// Drops the history of a removed workflow. Failing is harmless, so it never fails.
    fn clear_runs(&mut self, workflow_id: &str);
    /// The models and providers `w`'s session nodes are judged against. Blocks while a CLI is
    /// probed.
    fn catalog(&mut self, w: &Workflow) -> ModelCatalog;
    /// Whether a run of the workflow is going.
    fn is_running(&self, workflow_id: &str) -> bool;
    /// How many runs of the workflow are going (claims included).
    fn live_runs(&self, workflow_id: &str) -> usize {
        usize::from(self.is_running(workflow_id))
    }
    /// Cancels a queued run of the workflow: false when it is not queued (any more).
    fn cancel_queued(&mut self, _workflow_id: &str, _run_id: &str) -> Result<bool, String> {
        Ok(false)
    }
    /// Asks the runner to look at the workflow files now instead of at its next tick.
    fn request_check_now(&mut self);
    /// Milliseconds since the epoch.
    fn now(&self) -> u64;
    /// Whether this machine has what `w` declares in `requires`. Blocks while the checks run, so
    /// it must never be called inside `update` (the edit is hash-checked and may run twice).
    fn preflight(&mut self, w: &Workflow) -> Preflight;
    /// The assigned project an input value names (a full path, or a folder name), if any.
    fn project_path(&self, input: &str) -> Option<String>;
    /// The app's project paths, when the host knows them (the app's own pages do). Without them
    /// a project named in a workflow is not checked against the app until the run starts.
    fn app_projects(&self) -> Option<Vec<String>> {
        None
    }
    /// Why a cloud step cannot run with the Claude account `selector` (it names no account, or
    /// one without the setup token or API key an instance needs), if the host can tell. The
    /// answer never holds a credential. A host without the account book says nothing and the
    /// step is checked when it starts.
    fn account_problem(&mut self, _selector: &str) -> Option<String> {
        None
    }
    /// The Mono making the call; `None` when the user does (the app's own pages). A Mono reads
    /// every workflow but only adds, changes and runs those that use its own projects.
    fn caller(&self) -> Option<&MonoCaller> {
        None
    }
    /// Whether `id` was a workflow of the calling Mono's old per-Mono store (checked by reading
    /// ids only). Such an id gets a clear error instead of "No workflow with that id".
    fn is_legacy_id(&mut self, _id: &str) -> bool {
        false
    }
}

/// The Mono that makes a call: who the runs it starts are recorded under, and whose projects
/// bound what it may add, change and run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonoCaller {
    pub id: String,
    /// The Mono's assigned project paths.
    pub projects: Vec<String>,
}

/// The error a Mono gets for the id of a workflow from before workflows were global.
pub const LEGACY_ID_ERROR: &str =
    "This workflow was per Mono and is no longer used; recreate it in Workflows";
const NO_WORKFLOW: &str = "No workflow with that id; run workflows.list";

/// How the app judges an account selector for a cloud step: `None` when it can be used.
pub type AccountCheck = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// A cloud step whose account the host can tell is unusable, as validation issues. Only a step
/// that creates an instance takes an account (the others are reported by validation already).
pub fn account_issues<H: WorkflowHost>(host: &mut H, w: &Workflow) -> Vec<WorkflowIssue> {
    let mut issues = Vec::new();
    for node in &w.nodes {
        let NodeKind::Session {
            target: Some(target),
            account: Some(account),
            ..
        } = &node.kind
        else {
            continue;
        };
        if !matches!(target.instance, super::model::TargetInstance::New)
            || account.trim().is_empty()
        {
            continue;
        }
        if let Some(problem) = host.account_problem(account) {
            issues.push(WorkflowIssue {
                node_id: Some(node.id.clone()),
                message: format!("account: {problem}"),
            });
        }
    }
    issues
}

/// What drops the event claims of a removed workflow.
type ForgetClaims = Box<dyn Fn(&str) + Send + Sync>;

/// What the runner and the actions tell each other, shared as an `Arc`: the runner marks a run
/// live when it starts and releases it when it ends, and an action that wrote a request (`run`,
/// `stop`, `resumeRun`) calls `request_check_now`, which sets a flag and rings the waker the
/// scheduler installed, so the request is picked up at once and not on its next look.
#[derive(Default)]
pub struct Signals {
    /// The live runs of each workflow, by run id.
    running: Mutex<std::collections::HashMap<String, HashSet<String>>>,
    check_now: AtomicBool,
    waker: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// Called with the id of a removed workflow so its event claims are dropped (the claims live
    /// in the session database, which this crate's actions do not hold).
    forget_claims: Mutex<Option<ForgetClaims>>,
}

/// The id a `set_running(workflow, true)` call is counted under: one live run without an id.
const ANONYMOUS_RUN: &str = "";

impl Signals {
    /// Counts `run_id` as live in the workflow (a claim or a start).
    pub fn claim_run(&self, workflow_id: &str, run_id: &str) {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(workflow_id.to_string())
            .or_default()
            .insert(run_id.to_string());
    }
    /// The run is over (or never started): it no longer counts.
    pub fn release_run(&self, workflow_id: &str, run_id: &str) {
        let mut all = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(runs) = all.get_mut(workflow_id) {
            runs.remove(run_id);
            if runs.is_empty() {
                all.remove(workflow_id);
            }
        }
    }
    /// Marks the workflow as having one live run without naming it (all or nothing).
    pub fn set_running(&self, workflow_id: &str, running: bool) {
        if running {
            self.claim_run(workflow_id, ANONYMOUS_RUN);
        } else {
            self.release_run(workflow_id, ANONYMOUS_RUN);
        }
    }
    pub fn is_running(&self, workflow_id: &str) -> bool {
        self.live_runs(workflow_id) > 0
    }
    /// Whether `run_id` is counted as live in any workflow (claimed or started).
    pub fn has_run_anywhere(&self, run_id: &str) -> bool {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .any(|runs| runs.contains(run_id))
    }
    /// Whether `run_id` is counted as live in the workflow (claimed or started).
    pub fn has_run(&self, workflow_id: &str, run_id: &str) -> bool {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(workflow_id)
            .is_some_and(|runs| runs.contains(run_id))
    }
    /// How many runs of the workflow are live.
    pub fn live_runs(&self, workflow_id: &str) -> usize {
        self.running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(workflow_id)
            .map_or(0, HashSet::len)
    }
    /// Rung by every `request_check_now`. It must not block (it runs inside an action).
    pub fn set_waker(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(wake));
    }
    /// Installs what drops the event claims of a removed workflow.
    pub fn set_forget_claims(&self, forget: impl Fn(&str) + Send + Sync + 'static) {
        *self.forget_claims.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(forget));
    }
    /// Drops the event claims of a removed workflow, when something was installed to do it.
    pub fn forget_claims(&self, workflow_id: &str) {
        if let Some(forget) = self
            .forget_claims
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            forget(workflow_id);
        }
    }
    pub fn request_check_now(&self) {
        self.check_now.store(true, Ordering::SeqCst);
        if let Some(wake) = self
            .waker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            wake();
        }
    }
    /// True once per request.
    pub fn take_check_now(&self) -> bool {
        self.check_now.swap(false, Ordering::SeqCst)
    }
}

/// The global workflows on disk (`workflows.json`, `runs/`), through `workflows::store`.
pub struct StoreHost {
    dir: WorkflowsDir,
    signals: Arc<Signals>,
    probe: ModelProbe,
    preflight: fn(&Workflow) -> Preflight,
    /// The calling Mono; None is the user, who may name any project.
    caller: Option<MonoCaller>,
    /// Where the Monos' old per-Mono folders are, to recognise an old workflow id.
    legacy_root: Option<PathBuf>,
    accounts: Option<AccountCheck>,
    /// The app's project paths, when known.
    projects: Option<Vec<String>>,
}

impl StoreHost {
    pub fn new(dir: WorkflowsDir, signals: Arc<Signals>) -> Self {
        Self {
            dir,
            signals,
            probe: native_probe,
            preflight: native_preflight,
            caller: None,
            legacy_root: None,
            accounts: None,
            projects: None,
        }
    }
    /// Replaces how requirements are checked (tests must never reach real CLIs or shells).
    pub fn with_preflight(mut self, preflight: fn(&Workflow) -> Preflight) -> Self {
        self.preflight = preflight;
        self
    }
    /// The app's project paths: a project a workflow names must be one of them.
    pub fn with_app_projects(mut self, projects: Vec<String>) -> Self {
        self.projects = Some(projects);
        self
    }
    /// How cloud step accounts are judged (the app's account book is not in this crate).
    pub fn with_accounts(mut self, check: AccountCheck) -> Self {
        self.accounts = Some(check);
        self
    }
    /// The Mono that makes the calls: its projects bound what it may add, change and run, and
    /// the runs it starts record it as their caller.
    pub fn with_caller(mut self, caller: MonoCaller) -> Self {
        self.caller = Some(caller);
        self
    }
    /// The folder that holds the Monos' old per-Mono workflow files (`monos/`). They are only
    /// read, and only for their ids.
    pub fn with_legacy_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.legacy_root = Some(root.into());
        self
    }
    /// Replaces how a harness is probed (tests must never reach real CLIs).
    pub fn with_probe(mut self, probe: ModelProbe) -> Self {
        self.probe = probe;
        self
    }
}

impl WorkflowHost for StoreHost {
    fn load(&mut self) -> Result<Vec<Workflow>, String> {
        Ok(load_workflows(&self.dir)?.workflows)
    }
    fn update<T>(
        &mut self,
        mut edit: impl FnMut(&mut Self, Vec<Workflow>) -> Result<(Vec<Workflow>, T), String>,
    ) -> Result<T, String> {
        let dir = self.dir.clone();
        update_workflows(&dir, |list| edit(self, list))
    }
    fn runs(&mut self, workflow_id: &str) -> Result<Vec<WorkflowRun>, String> {
        load_runs(&self.dir, workflow_id)
    }
    fn clear_runs(&mut self, workflow_id: &str) {
        clear_runs(&self.dir, workflow_id);
        self.signals.forget_claims(workflow_id);
    }
    fn catalog(&mut self, w: &Workflow) -> ModelCatalog {
        ModelCatalog::for_harnesses(&harnesses_used(w), self.probe)
    }
    fn is_running(&self, workflow_id: &str) -> bool {
        self.signals.is_running(workflow_id)
    }
    fn live_runs(&self, workflow_id: &str) -> usize {
        self.signals.live_runs(workflow_id)
    }
    fn cancel_queued(&mut self, workflow_id: &str, run_id: &str) -> Result<bool, String> {
        cancel_queued(&self.dir, workflow_id, run_id, crate::time::now_ms())
    }
    fn request_check_now(&mut self) {
        self.signals.request_check_now();
    }
    fn now(&self) -> u64 {
        crate::time::now_ms()
    }
    fn preflight(&mut self, w: &Workflow) -> Preflight {
        (self.preflight)(w)
    }
    fn project_path(&self, input: &str) -> Option<String> {
        match &self.caller {
            None => Some(input.to_string()),
            Some(caller) => crate::mono::resolve_project(&caller.projects, input).ok(),
        }
    }
    fn app_projects(&self) -> Option<Vec<String>> {
        self.projects.clone()
    }
    fn account_problem(&mut self, selector: &str) -> Option<String> {
        self.accounts.as_ref().and_then(|check| check(selector))
    }
    fn caller(&self) -> Option<&MonoCaller> {
        self.caller.as_ref()
    }
    fn is_legacy_id(&mut self, id: &str) -> bool {
        let (Some(root), Some(caller)) = (&self.legacy_root, &self.caller) else {
            return false;
        };
        // A pure read: the Mono's folder is never created or adopted for this.
        if !crate::mono::files::valid_id(&caller.id) {
            return false;
        }
        let path = root
            .join(&caller.id)
            .join(crate::mono::files::WORKFLOWS_FILE);
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| super::parse::read_workflow_file(&text))
            .is_some_and(|old| old.workflows.iter().any(|w| w.id == id))
    }
}

/// The fields of a workflow definition the CLI accepts; the app owns everything else.
const DEFINITION_FIELDS: [&str; 12] = [
    "name",
    "description",
    "inputs",
    "requires",
    "decisionModel",
    "summaryTemplate",
    "reportTo",
    "inputValues",
    "nodes",
    "edges",
    "workspace",
    "concurrency",
];
const NOT_ENABLED: &str = "Resume the workflow before running it.";
const NEEDS_REVIEW: &str = "This workflow came from a file and the user has not reviewed it yet. Ask the user to review it and enable it in Workflows.";
const RUNS_DEFAULT: f64 = 5.0;
const RUNS_MAX: f64 = 20.0;

/// The fields each action takes, space separated. `project` is accepted like on other actions
/// and ignored. None for an action that is not a workflows action.
pub fn fields(action: &str) -> Option<&'static str> {
    Some(match action {
        "workflows.list" | "workflows.guide" => "project",
        "workflows.stop" => "id runId project",
        "workflows.get" | "workflows.pause" | "workflows.resume" | "workflows.remove"
        | "workflows.export" => "id project",
        "workflows.run" => "id values project",
        "workflows.add" => "workflow yaml values project",
        "workflows.validate" => "id workflow yaml values project",
        "workflows.update" => "id workflow project",
        "workflows.setInputs" => "id values project",
        "workflows.resumeRun" => "id runId project",
        "workflows.import" => "yaml values project",
        "workflows.runs" => "id limit project",
        _ => return None,
    })
}

// ---- small helpers ----------------------------------------------------------------------

fn st(text: impl Into<String>) -> Json {
    Json::String(text.into())
}

fn obj<const N: usize>(pairs: [(&str, Json); N]) -> Json {
    Json::Object(pairs.into_iter().collect())
}

fn ser<T: Serialize>(value: &T) -> Json {
    to_json(value).unwrap_or(Json::Null)
}

/// The length JS reports for a string: UTF-16 units.
fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `text()` of the React file: a non-empty string within `max`, trimmed.
fn text(value: Option<&Json>, name: &str, max: usize) -> Result<String, String> {
    match value {
        Some(Json::String(s)) if !js_trim(s).is_empty() && js_len(s) <= max => {
            Ok(js_trim(s).to_string())
        }
        _ => Err(format!(
            "{name} must be a non-empty string under {max} characters"
        )),
    }
}

/// `String(value)` for the few places the message prints a value it did not check.
fn js_string(value: Option<&Json>) -> String {
    match value {
        None => "undefined".into(),
        Some(Json::Null) => "null".into(),
        Some(Json::Bool(b)) => b.to_string(),
        Some(Json::Number(n)) => js_number_text(*n),
        Some(Json::String(s)) => s.clone(),
        Some(Json::Array(items)) => items
            .iter()
            .map(|i| match i {
                Json::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Json::Object(_)) => "[object Object]".into(),
    }
}

/// `YYYY-MM-DD HH:MM` in the machine's time zone.
fn stamp(ms: u64) -> String {
    i64::try_from(ms)
        .ok()
        .and_then(|ms| Local.timestamp_millis_opt(ms).single())
        .map(|at| at.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn issues_text(issues: &[WorkflowIssue]) -> String {
    issues
        .iter()
        .map(|issue| issue.message.as_str())
        .collect::<Vec<_>>()
        .join("; ")
}

fn issue_json(issue: &WorkflowIssue) -> Json {
    match &issue.node_id {
        Some(node) => obj([("nodeId", st(node)), ("message", st(&issue.message))]),
        None => obj([("message", st(&issue.message))]),
    }
}

fn issues_json(issues: &[WorkflowIssue]) -> Json {
    Json::Array(issues.iter().map(issue_json).collect())
}

fn commands_json(commands: &[ReviewCommand]) -> Json {
    Json::Array(
        commands
            .iter()
            .map(|c| obj([("nodeId", st(&c.node_id)), ("command", st(&c.command))]))
            .collect(),
    )
}

fn prompts_json(prompts: &[ReviewPrompt]) -> Json {
    Json::Array(
        prompts
            .iter()
            .map(|p| obj([("nodeId", st(&p.node_id)), ("text", st(&p.text))]))
            .collect(),
    )
}

fn find<'a>(list: &'a [Workflow], input: &Json) -> Result<&'a Workflow, String> {
    let id = text(input.get("id"), "id", 128)?;
    list.iter()
        .find(|w| w.id == id)
        .ok_or_else(|| "No workflow with that id; run workflows.list".into())
}

/// Swaps `next` in for the workflow with its id.
fn replace(list: Vec<Workflow>, next: Workflow) -> Vec<Workflow> {
    list.into_iter()
        .map(|w| if w.id == next.id { next.clone() } else { w })
        .collect()
}

/// Problems that keep a workflow from running: its graph, the models it names, and its input
/// values.
fn problems<H: WorkflowHost>(host: &mut H, w: &Workflow) -> Vec<WorkflowIssue> {
    let catalog = host.catalog(w);
    let mut issues = workflow_issues(w, &catalog);
    issues.extend(
        input_value_problems(&w.inputs, &w.input_values)
            .into_iter()
            .map(|message| WorkflowIssue {
                node_id: None,
                message,
            }),
    );
    // A cloud account the host explains is not reported twice: its own issue says why, the
    // catalog's generic one goes.
    let account_issues = account_issues(host, w);
    issues.retain(|known| {
        !(known.message.starts_with("Account \"")
            && account_issues
                .iter()
                .any(|own| own.node_id == known.node_id))
    });
    issues.extend(account_issues);
    if let Some(projects) = host.app_projects() {
        issues.extend(super::validate::unknown_project_issues(w, &projects));
    }
    issues
}

/// What `workflows.add` tells the Mono to do next. With problems the workflow cannot run, so
/// fixing comes first.
fn add_note(issues: &[WorkflowIssue], from_file: bool, enabled: bool) -> String {
    if !issues.is_empty() {
        return format!(
            "Saved paused, but it has problems and cannot run yet. Fix the issues first: change the definition, check it with workflows.validate, and save it with workflows.update.{}",
            if from_file { " Check the commands and prompts with the user too." } else { "" }
        );
    }
    if from_file {
        "Saved paused. Check the commands and prompts with the user; only the user can enable it, in Workflows.".into()
    } else if enabled {
        "Saved and enabled: it runs on its triggers from now on, and each run is logged in Workflows.".into()
    } else {
        "Saved paused. Enable it in Workflows, or with workflows.update and enabled: true.".into()
    }
}

/// The values of the inputs that are declared; the rest belong to inputs that are gone.
fn declared_values(
    inputs: &OrderedMap<super::model::WorkflowInput>,
    values: &OrderedMap<InputValue>,
) -> OrderedMap<InputValue> {
    inputs
        .keys()
        .filter_map(|name| values.get(name).map(|v| (name.clone(), v.clone())))
        .collect()
}

/// The workflow with `nextRunAt` right for its enabled state and schedules.
fn scheduled(w: &Workflow, now: u64) -> Result<Workflow, String> {
    super::schedule::scheduled(w, now)
}

fn trigger_json(node: &super::model::Node) -> Json {
    match &node.kind {
        NodeKind::Schedule { schedule } => obj([
            ("node", st(&node.id)),
            ("type", st("schedule")),
            ("schedule", st(schedule.label())),
        ]),
        NodeKind::Event(event) => {
            let mut fields = vec![
                ("node", st(&node.id)),
                ("type", st("event")),
                ("source", st(&event.source)),
                ("event", st(&event.event)),
            ];
            if let Some(project) = &event.project {
                fields.push(("project", st(project)));
            }
            if !event.repos.is_empty() {
                fields.push(("repos", Json::Array(event.repos.iter().map(st).collect())));
            }
            Json::Object(fields.into_iter().collect())
        }
        _ => obj([("node", st(&node.id)), ("type", st("manual"))]),
    }
}

/// The triggers of a workflow: a list, because any of them can start a run.
fn trigger_view(w: &Workflow) -> Json {
    Json::Array(w.triggers().into_iter().map(trigger_json).collect())
}

fn run_summary_fields(run: &WorkflowRun) -> Vec<(&'static str, Json)> {
    let mut fields = vec![
        ("id", st(&run.id)),
        ("status", ser(&run.status)),
        ("caller", ser(&run.caller)),
        ("startedAt", st(stamp(run.started_at))),
    ];
    if let Some(number) = run.number {
        fields.push(("number", Json::Number(number as f64)));
    }
    if let Some(tree) = &run.worktree {
        let mut shown = vec![("path", st(&tree.path)), ("branch", st(&tree.branch))];
        if let Some(at) = tree.removed_at {
            shown.push(("removedAt", st(stamp(at))));
        }
        fields.push(("worktree", Json::Object(shown.into_iter().collect())));
    }
    if let Some(ended) = run.ended_at.filter(|at| *at != 0) {
        fields.push(("endedAt", st(stamp(ended))));
    }
    if let Some(error) = run.error.as_ref().filter(|e| !e.is_empty()) {
        fields.push(("error", st(error)));
    }
    if !run.cloud_instances.is_empty() {
        fields.push(("cloudInstances", instances_json(&run.cloud_instances)));
    }
    if let Some(warning) = run.left_instances_warning() {
        fields.push(("cloudInstancesWarning", st(warning)));
    }
    fields
}

/// The cloud instances of a run: what the Mono needs to find and stop or delete them.
fn instances_json(instances: &[RunInstance]) -> Json {
    Json::Array(
        instances
            .iter()
            .map(|i| {
                obj([
                    ("kind", st(&i.kind)),
                    ("name", st(&i.name)),
                    ("createdByRun", Json::Bool(i.created)),
                    (
                        "steps",
                        Json::Array(i.nodes.iter().map(|n| st(n.as_str())).collect()),
                    ),
                ])
            })
            .collect(),
    )
}

fn run_summary(run: &WorkflowRun) -> Json {
    Json::Object(run_summary_fields(run).into_iter().collect())
}

/// A run with each node's status per branch (a branch is one item of a forEach).
fn run_detail(run: &WorkflowRun) -> Json {
    let nodes = run
        .nodes
        .iter()
        .map(|node| {
            let mut fields = vec![
                ("nodeId", st(&node.node_id)),
                ("branch", st(&node.branch)),
                ("status", ser(&node.status)),
                ("round", Json::Number(node.round as f64)),
            ];
            if let Some(error) = node.error.as_ref().filter(|e| !e.is_empty()) {
                fields.push(("error", st(error)));
            }
            Json::Object(fields.into_iter().collect())
        })
        .collect();
    let mut fields = run_summary_fields(run);
    fields.push(("nodes", Json::Array(nodes)));
    Json::Object(fields.into_iter().collect())
}

// ---- what a Mono may touch ---------------------------------------------------------------

/// The project paths a workflow uses, and whether some step takes its project from somewhere the
/// definition does not fix (a previous step). The value of every project input counts, and so
/// does every literal `project` of a step; a step that names `{{inputs.X}}` is covered by the
/// value of X.
pub fn workflow_projects(w: &Workflow) -> (Vec<String>, bool) {
    let mut projects: Vec<String> = Vec::new();
    let mut add = |path: &str| {
        let path = path.trim();
        if !path.is_empty() && !projects.iter().any(|p| p == path) {
            projects.push(path.to_string());
        }
    };
    for (name, input) in w.inputs.iter() {
        if input.ty != super::model::InputType::Project && !used_as_project(w, name) {
            continue;
        }
        if let Some(InputValue::String(value)) = w.input_values.get(name) {
            add(value);
        }
    }
    let mut dynamic = false;
    // The workspace project counts like a step's: a run works in it, so a Mono may only add,
    // change and run workflows whose workspace project is its own.
    let steps = w
        .nodes
        .iter()
        .filter_map(|node| match &node.kind {
            NodeKind::Session { project, .. } | NodeKind::Command { project, .. } => {
                Some(project.as_str())
            }
            NodeKind::Event(event) => event.project.as_deref(),
            _ => None,
        })
        .chain(std::iter::once(w.workspace.project.as_str()));
    for project in steps {
        let project = project.trim();
        match project
            .strip_prefix("{{")
            .and_then(|rest| rest.strip_suffix("}}"))
            .map(str::trim)
        {
            Some(reference) if reference.starts_with("inputs.") => {}
            Some(_) => dynamic = true,
            None if project.contains("{{") => dynamic = true,
            None => add(project),
        }
    }
    (projects, dynamic)
}

/// Whether some step's project cannot be told from the definition: it comes from a previous step,
/// or from an input that is not declared or has no value. The mobile link hides such a workflow
/// from a device that sees only some projects.
pub fn has_unresolved_project(w: &Workflow) -> bool {
    // A folder a step is sent to that is made from a variable cannot be told either.
    let existing_unknown = w.nodes.iter().any(|node| {
        matches!(
            &node.kind,
            NodeKind::Session { checkout: super::model::Checkout::Existing(path), .. }
                if path.contains("{{")
        )
    });
    // The workspace project may be empty (the steps name theirs), but when it is set it counts.
    let workspace_unknown = !w.workspace.project.trim().is_empty()
        && project_unresolved(w, w.workspace.project.trim(), false);
    existing_unknown
        || workspace_unknown
        || w.nodes.iter().any(|node| match &node.kind {
            NodeKind::Session { project, .. } | NodeKind::Command { project, .. } => {
                project_unresolved(w, project.trim(), true)
            }
            NodeKind::Event(event) => event
                .project
                .as_deref()
                .is_some_and(|project| project_unresolved(w, project.trim(), false)),
            _ => false,
        })
}

/// The literal folders steps are sent to with `checkout: existing`.
pub fn workflow_existing_paths(w: &Workflow) -> Vec<String> {
    w.nodes
        .iter()
        .filter_map(|node| match &node.kind {
            NodeKind::Session {
                checkout: super::model::Checkout::Existing(path),
                ..
            } if !path.contains("{{") && !path.trim().is_empty() => Some(path.trim().to_string()),
            _ => None,
        })
        .collect()
}

/// Whether the project text of a step (or of the workspace) cannot be told from the definition.
fn project_unresolved(w: &Workflow, project: &str, empty_is_unknown: bool) -> bool {
    {
        match project
            .strip_prefix("{{")
            .and_then(|rest| rest.strip_suffix("}}"))
            .map(str::trim)
        {
            Some(reference) => match reference.strip_prefix("inputs.") {
                Some(name) => !matches!(
                    w.input_values.get(name),
                    Some(InputValue::String(value)) if !value.trim().is_empty()
                ),
                None => true,
            },
            None => project.contains("{{") || (empty_is_unknown && project.is_empty()),
        }
    }
}

/// Whether a step names `{{inputs.<name>}}` as its `project`, whatever the input's declared type.
fn used_as_project(w: &Workflow, name: &str) -> bool {
    let names = |project: &str| {
        project
            .trim()
            .strip_prefix("{{")
            .and_then(|rest| rest.strip_suffix("}}"))
            .map(str::trim)
            .and_then(|r| r.strip_prefix("inputs."))
            == Some(name)
    };
    names(&w.workspace.project)
        || w.nodes.iter().any(|node| match &node.kind {
            NodeKind::Session { project, .. } | NodeKind::Command { project, .. } => names(project),
            NodeKind::Event(event) => event.project.as_deref().is_some_and(names),
            _ => false,
        })
}

/// Why the calling Mono may not add, change or run `w`, if it may not. The user is never limited.
fn scope_problem(caller: Option<&MonoCaller>, w: &Workflow) -> Option<String> {
    let caller = caller?;
    let (projects, dynamic) = workflow_projects(w);
    let outside: Vec<String> = projects
        .into_iter()
        .filter(|p| crate::mono::resolve_project(&caller.projects, p).is_err())
        .collect();
    if !outside.is_empty() {
        return Some(format!(
            "This workflow uses projects that are not this Mono's: {}. A Mono only adds, changes and runs workflows whose projects are all its own",
            outside.join(", ")
        ));
    }
    dynamic.then(|| "A step takes its project from a previous step, so it cannot be checked against this Mono's projects. A Mono only adds, changes and runs workflows whose projects are fixed and its own".to_string())
}

fn check_scope(caller: Option<&MonoCaller>, w: &Workflow) -> Result<(), String> {
    scope_problem(caller, w).map_or(Ok(()), Err)
}

/// A Mono may name only itself in `reportTo`; the user may name any Mono.
fn check_report_to(
    caller: Option<&MonoCaller>,
    report_to: Option<&ReportTo>,
) -> Result<(), String> {
    let (Some(caller), Some(named)) = (caller, report_to.and_then(|r| r.mono.as_deref())) else {
        return Ok(());
    };
    if named == caller.id {
        return Ok(());
    }
    Err(format!(
        "reportTo.mono can only be this Mono (\"{}\"): a Mono cannot send summaries to another Mono",
        caller.id
    ))
}

/// Who a run asked for through this host is recorded as: the calling Mono, through the
/// workflow's manual trigger (or its first one). The user's runs have no recorded caller and
/// start as manual.
fn run_caller_of(caller: Option<&MonoCaller>, w: &Workflow) -> Option<RunCaller> {
    let caller = caller?;
    let node = w
        .nodes
        .iter()
        .find(|n| n.parent.is_none() && matches!(n.kind, NodeKind::Manual))
        .or_else(|| w.first_trigger());
    Some(RunCaller::mono(
        caller.id.clone(),
        node.map_or("", |n| n.id.as_str()),
    ))
}

// ---- reading a definition ---------------------------------------------------------------

/// A schedule node may be written like a habit's schedule (`{"kind":"daily"}`) or as stored.
fn schedule_node_input(raw: &Json) -> Result<Json, String> {
    let (Json::Object(fields), Some(schedule @ Json::Object(inner))) = (raw, raw.get("schedule"))
    else {
        return Ok(raw.clone());
    };
    if !inner.contains_key("kind") {
        return Ok(raw.clone());
    }
    let parsed = Schedule::from_cli(&schedule.to_value())
        .map_err(|e| format!("Node \"{}\": {e}", js_string(raw.get("id"))))?;
    let mut fields = fields.clone();
    fields.insert("schedule", ser(&parsed));
    Ok(Json::Object(fields))
}

fn input_values(value: Option<&Json>, name: &str) -> Result<OrderedMap<InputValue>, String> {
    let Some(Json::Object(map)) = value else {
        return Err(format!("{name} must be an object of values"));
    };
    let mut values = OrderedMap::new();
    for (key, entry) in map.iter() {
        let value = match entry {
            Json::String(s) => InputValue::String(s.clone()),
            Json::Bool(b) => InputValue::Bool(*b),
            Json::Number(n) if n.is_finite() => InputValue::Number(*n),
            _ => {
                return Err(format!(
                    "{name}.{key} must be text, a number or true or false"
                ))
            }
        };
        values.insert(key.clone(), value);
    }
    Ok(values)
}

struct Parsed {
    definition: WorkflowDraft,
    report_to: Option<ReportTo>,
    values: Option<OrderedMap<InputValue>>,
    /// Whether the definition said anything about `requires`; an update that does not keeps the
    /// stored list.
    requires_given: bool,
    /// Whether the definition said anything about `decisionModel` or `summaryTemplate`; an
    /// update that does not keeps the stored ones.
    decision_model_given: bool,
    summary_template_given: bool,
    report_to_given: bool,
    workspace_given: bool,
    concurrency_given: bool,
}

/// The longest `summaryTemplate` the CLI takes.
const SUMMARY_TEMPLATE_MAX: usize = 20_000;

fn definition_from(raw: Option<&Json>, now: u64, allowed: &[&str]) -> Result<Parsed, String> {
    let Some(raw @ Json::Object(map)) = raw else {
        return Err("workflow must be an object".into());
    };
    let unknown: Vec<&str> = map
        .keys()
        .map(String::as_str)
        .filter(|key| !allowed.contains(key))
        .collect();
    if !unknown.is_empty() {
        return Err(format!(
            "Unknown workflow fields: {}. Allowed: {}; the id, creation time and run state are managed by the app",
            unknown.join(", "),
            allowed.join(", ")
        ));
    }
    if js_len(&raw.stringify(false)) > WORKFLOW_DEFINITION_MAX_BYTES {
        return Err("The workflow is too large (over 512 KiB)".into());
    }
    let name = text(map.get("name"), "workflow.name", WORKFLOW_NAME_MAX)?;
    let description = match map.get("description") {
        None => None,
        some => Some(text(
            some,
            "workflow.description",
            WORKFLOW_DESCRIPTION_MAX,
        )?),
    };
    let entries = match map.get("nodes") {
        Some(Json::Array(nodes)) if !nodes.is_empty() => nodes,
        _ => return Err("workflow.nodes must be a list of nodes".into()),
    };
    let mut nodes: Vec<Node> = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let is_schedule = entry.get("type").and_then(Json::as_str) == Some("schedule");
        let readable = if is_schedule {
            schedule_node_input(entry)?
        } else {
            entry.clone()
        };
        let Some(node) = parse_node(&readable) else {
            let id = entry
                .get("id")
                .and_then(Json::as_str)
                .filter(|id| !id.is_empty());
            return Err(format!(
                "nodes[{index}]{} has an unknown type, lacks a required field or has one of the wrong type",
                id.map(|id| format!(" (\"{id}\")")).unwrap_or_default()
            ));
        };
        nodes.push(anchor_node(node, now));
    }
    let mut edges: Vec<Edge> = match map.get("edges") {
        None => Vec::new(),
        Some(Json::Array(entries)) => {
            let mut edges = Vec::with_capacity(entries.len());
            for (index, entry) in entries.iter().enumerate() {
                edges.push(parse_edge(entry).ok_or_else(|| {
                    format!("edges[{index}] needs \"from\" and \"to\" (and a valid loop with maxRounds and decide, if any)")
                })?);
            }
            edges
        }
        Some(_) => return Err("workflow.edges must be a list".into()),
    };
    drop_stray_handles(&nodes, &mut edges);
    let inputs = match map.get("inputs") {
        None => OrderedMap::new(),
        Some(raw @ Json::Object(declared)) => {
            let inputs = parse_inputs(Some(raw));
            let lost: Vec<&str> = declared
                .keys()
                .map(String::as_str)
                .filter(|key| !inputs.contains_key(key))
                .collect();
            if !lost.is_empty() {
                return Err(format!(
                    "Invalid inputs: {} (use letters, digits and underscores, and a type of project, string, number or boolean)",
                    lost.join(", ")
                ));
            }
            inputs
        }
        Some(_) => return Err("workflow.inputs must be an object".into()),
    };
    let requires = read_requires(map.get("requires")).map_err(|e| format!("workflow.{e}"))?;
    let values = match map.get("inputValues") {
        None => None,
        some => Some(input_values(some, "workflow.inputValues")?),
    };
    let decision_model = match map.get("decisionModel") {
        None | Some(Json::Null) => None,
        some => match parse_decision_model(some) {
            Some(model) => model,
            None => return Err("workflow.decisionModel must be {\"harness\": ..., \"model\": ..., \"effort\"?: ...}".into()),
        },
    };
    let summary_template = match map.get("summaryTemplate") {
        None | Some(Json::Null) => None,
        some => Some(text(
            some,
            "workflow.summaryTemplate",
            SUMMARY_TEMPLATE_MAX,
        )?),
    };
    let report_to = match parse_report_to(map.get("reportTo")) {
        Some(report_to) => report_to,
        None => return Err("workflow.reportTo must be {\"mono\": \"<Mono id>\"}".into()),
    };
    let workspace = parse_workspace(map.get("workspace")).ok_or(
        "workflow.workspace must be {\"mode\": \"perRun\" | \"none\", \"project\"?: <path or {{inputs.x}}>, \"baseBranch\"?: <branch>}",
    )?;
    let concurrency = parse_concurrency(map.get("concurrency"))
        .ok_or("workflow.concurrency must be {\"max\": <1 to 10>}")?;
    Ok(Parsed {
        report_to,
        definition: WorkflowDraft {
            name,
            description,
            inputs,
            requires,
            decision_model,
            summary_template,
            ui: None,
            workspace,
            concurrency,
            nodes,
            edges,
        },
        values,
        requires_given: map.contains_key("requires"),
        decision_model_given: map.contains_key("decisionModel"),
        summary_template_given: map.contains_key("summaryTemplate"),
        report_to_given: map.contains_key("reportTo"),
        workspace_given: map.contains_key("workspace"),
        concurrency_given: map.contains_key("concurrency"),
    })
}

/// What a workflow made from a file asks the user to review.
struct Review {
    commands: Vec<ReviewCommand>,
    prompts: Vec<ReviewPrompt>,
    /// What the import changed to fit this app.
    warnings: Vec<String>,
}

fn warnings_json(warnings: &[String]) -> Json {
    Json::Array(warnings.iter().map(st).collect())
}

/// The definition a `workflows.add` or `workflows.validate` call describes, from a JSON
/// `workflow` or a YAML file. Both actions parse through here so they cannot disagree.
fn new_workflow_from(
    input: &Json,
    now: u64,
    caller: Option<&MonoCaller>,
) -> Result<(Workflow, Option<Review>), String> {
    if input.get("workflow").is_none() == input.get("yaml").is_none() {
        return Err("Pass either workflow (an object) or yaml (text), not both".into());
    }
    let from_yaml = input.get("yaml").is_some();
    let (definition, values, review);
    let mut report_to = None;
    if !from_yaml {
        if input.get("values").is_some() {
            return Err("values goes with yaml; put inputValues in the workflow".into());
        }
        let parsed = definition_from(input.get("workflow"), now, &DEFINITION_FIELDS)?;
        definition = parsed.definition;
        values = parsed.values.unwrap_or_default();
        report_to = parsed.report_to;
        review = None;
    } else {
        let yaml = text(input.get("yaml"), "yaml", WORKFLOW_DEFINITION_MAX_BYTES)?;
        let preview = preview_import(&yaml, &ModelCatalog::unprobed())?;
        definition = WorkflowDraft {
            nodes: preview
                .workflow
                .nodes
                .into_iter()
                .map(|node| anchor_node(node, now))
                .collect(),
            ..preview.workflow
        };
        values = match input.get("values") {
            None => OrderedMap::new(),
            given => declared_values(&definition.inputs, &input_values(given, "values")?),
        };
        review = Some(Review {
            commands: preview.commands,
            prompts: preview.prompts,
            warnings: preview.warnings,
        });
    }
    check_report_to(caller, report_to.as_ref())?;
    // A Mono's own workflow is saved enabled (issue #316: only payments ask); one from a file
    // waits for the user's review, and one the CLI creates without a Mono starts paused.
    let mut draft = Workflow::new(new_workflow_id(), definition.name);
    draft.description = definition.description;
    draft.inputs = definition.inputs;
    draft.requires = definition.requires;
    draft.decision_model = definition.decision_model;
    draft.summary_template = definition.summary_template;
    draft.report_to = report_to;
    draft.workspace = definition.workspace;
    draft.concurrency = definition.concurrency;
    draft.input_values = values;
    draft.nodes = definition.nodes;
    draft.edges = definition.edges;
    draft.ui = definition.ui;
    draft.created_at = now;
    // Only the user may enable what came from a file.
    draft.needs_review = from_yaml;
    draft.enabled = !from_yaml && caller.is_some();
    Ok((draft, review))
}

// ---- the actions ------------------------------------------------------------------------

/// Runs one `workflows.*` action. `Err` is the message the Mono reads.
pub fn handle<H: WorkflowHost>(action: &str, input: &Json, host: &mut H) -> Result<Json, String> {
    let Some(allowed) = fields(action) else {
        return Err(format!("Unknown app action: {action}"));
    };
    let Json::Object(given) = input else {
        return Err("Input must be an object".into());
    };
    let unknown: Vec<&str> = given
        .keys()
        .map(String::as_str)
        .filter(|key| !allowed.split_whitespace().any(|f| f == *key))
        .collect();
    if !unknown.is_empty() {
        return Err(format!("Unknown {action} fields: {}", unknown.join(", ")));
    }
    let now = host.now();
    let outcome = match action {
        "workflows.list" => list(host),
        "workflows.get" => get(host, input),
        "workflows.add" => add(host, input, now),
        "workflows.validate" => validate(host, input, now),
        "workflows.guide" => Ok(obj([("guide", st(workflow_guide()))])),
        "workflows.update" => update(host, input, now),
        "workflows.setInputs" => set_inputs(host, input),
        "workflows.run" => run(host, input),
        "workflows.stop" => stop(host, input),
        "workflows.pause" => pause(host, input),
        "workflows.resume" => resume(host, input, now),
        "workflows.resumeRun" => resume_run(host, input),
        "workflows.remove" => remove(host, input),
        "workflows.export" => export(host, input),
        "workflows.import" => import(host, input, now),
        _ => runs(host, input),
    };
    outcome.map_err(|error| {
        // An id from before workflows were global gets its own answer.
        let old = error == NO_WORKFLOW
            && input
                .get("id")
                .and_then(Json::as_str)
                .is_some_and(|id| host.is_legacy_id(id));
        if old {
            LEGACY_ID_ERROR.to_string()
        } else {
            error
        }
    })
}

/// `handle` over serde_json values, for the app's bridge.
pub fn handle_value<H: WorkflowHost>(
    action: &str,
    input: &Value,
    host: &mut H,
) -> Result<Value, String> {
    handle(action, &Json::from(input), host).map(|result| result.to_value())
}

fn list<H: WorkflowHost>(host: &mut H) -> Result<Json, String> {
    let workflows = host.load()?;
    let mut out = Vec::with_capacity(workflows.len());
    for w in &workflows {
        let last = host.runs(&w.id)?.into_iter().next();
        out.push(obj([
            ("id", st(&w.id)),
            ("name", st(&w.name)),
            ("enabled", Json::Bool(w.enabled)),
            ("triggers", trigger_view(w)),
            (
                "nextRunAt",
                match w.next_run_at {
                    Some(at) if w.enabled => st(stamp(at)),
                    _ => Json::Null,
                },
            ),
            ("running", Json::Bool(host.is_running(&w.id))),
            (
                "lastRun",
                last.map_or(Json::Null, |run| {
                    obj([
                        ("id", st(&run.id)),
                        ("status", ser(&run.status)),
                        ("startedAt", st(stamp(run.started_at))),
                    ])
                }),
            ),
        ]));
    }
    Ok(obj([("workflows", Json::Array(out))]))
}

/// `[{kind,name,hint?,met,detail?}]`: every requirement with whether this machine has it.
fn requires_status(check: &Preflight) -> Json {
    Json::Array(
        check
            .statuses
            .iter()
            .map(|s| {
                let mut o = OrderedMap::new();
                o.insert("kind", st(s.requirement.kind.key()));
                o.insert("name", st(&s.requirement.name));
                if let Some(hint) = &s.requirement.hint {
                    o.insert("hint", st(hint));
                }
                o.insert("met", Json::Bool(s.met));
                if let Some(detail) = &s.detail {
                    o.insert("detail", st(detail));
                }
                Json::Object(o)
            })
            .collect(),
    )
}

fn get<H: WorkflowHost>(host: &mut H, input: &Json) -> Result<Json, String> {
    let workflows = host.load()?;
    let w = find(&workflows, input)?;
    let runs = host.runs(&w.id)?;
    let stored = workflow_json(w)?;
    let part = |key: &str| stored.get(key).cloned().unwrap_or(Json::Null);
    let mut out = vec![("id", st(&w.id)), ("name", st(&w.name))];
    if let Some(description) = &w.description {
        out.push(("description", st(description)));
    }
    out.push(("enabled", Json::Bool(w.enabled)));
    out.push(("triggers", trigger_view(w)));
    out.push(("running", Json::Bool(host.is_running(&w.id))));
    out.push(("inputs", part("inputs")));
    out.push(("inputValues", part("inputValues")));
    if !w.requires.is_empty() {
        out.push(("requires", part("requires")));
        let check = host.preflight(w);
        out.push(("requiresStatus", requires_status(&check)));
    }
    for key in [
        "decisionModel",
        "reportTo",
        "summaryTemplate",
        "workspace",
        "concurrency",
    ] {
        if !matches!(part(key), Json::Null) {
            out.push((key, part(key)));
        }
    }
    out.push(("nodes", part("nodes")));
    out.push(("edges", part("edges")));
    out.push(("issues", issues_json(&problems(host, w))));
    let warnings = workflow_warnings(w);
    if !warnings.is_empty() {
        out.push(("warnings", issues_json(&warnings)));
    }
    let waiting = queued_count(&runs);
    if waiting > 0 {
        out.push(("queuedRuns", Json::Number(waiting as f64)));
    }
    out.push((
        "runs",
        Json::Array(runs.iter().take(5).map(run_summary).collect()),
    ));
    // Every interrupted run counts, not only the last five: such a run never reports, so its
    // record is the only place that names the instances it left running.
    let left = interrupted_instances(&runs);
    if !left.is_empty() {
        out.push(("cloudInstancesLeft", instances_json(&left)));
        out.push((
            "cloudInstancesLeftNote",
            st(left_instances_text(
                "The interrupted runs of this workflow",
                &left,
            )),
        ));
    }
    Ok(Json::Object(out.into_iter().collect()))
}

fn add<H: WorkflowHost>(host: &mut H, input: &Json, now: u64) -> Result<Json, String> {
    let (mut draft, review) = new_workflow_from(input, now, host.caller())?;
    check_scope(host.caller(), &draft)?;
    // Judged before the save: a cold model probe can take a while and must not sit inside the
    // hash-checked edit.
    let issues = problems(host, &draft);
    // A workflow that cannot run is saved paused rather than left to fail on its schedule.
    draft.enabled = draft.enabled && issues.is_empty();
    let draft = scheduled(&draft, now)?;
    host.update(|_, mut list| {
        if list.len() >= WORKFLOWS_MAX {
            return Err(format!("At most {WORKFLOWS_MAX} workflows can exist"));
        }
        let mut result = vec![
            ("id", st(&draft.id)),
            ("enabled", Json::Bool(draft.enabled)),
            ("issues", issues_json(&issues)),
            (
                "note",
                st(add_note(&issues, review.is_some(), draft.enabled)),
            ),
        ];
        let warnings = workflow_warnings(&draft);
        if !warnings.is_empty() {
            result.push(("warnings", issues_json(&warnings)));
        }
        if let Some(review) = &review {
            result.push(("commands", commands_json(&review.commands)));
            result.push(("prompts", prompts_json(&review.prompts)));
            if !review.warnings.is_empty() {
                result.push(("importWarnings", warnings_json(&review.warnings)));
            }
        }
        list.push(draft.clone());
        Ok((list, Json::Object(result.into_iter().collect())))
    })
}

/// Every warning about a definition: the structural ones (`workflow_warnings`) and the CLIs a
/// command seems to call without declaring them.
fn all_warnings(w: &Workflow) -> Json {
    let mut out: Vec<Json> = workflow_warnings(w)
        .iter()
        .map(|warning| {
            obj([
                ("nodeId", warning.node_id.as_deref().map_or(Json::Null, st)),
                ("message", st(&warning.message)),
            ])
        })
        .collect();
    if let Json::Array(clis) = undeclared_cli_warnings(w) {
        out.extend(clis);
    }
    Json::Array(out)
}

/// Command steps that seem to call a CLI that `requires` does not declare. Advice only: it never
/// blocks a save or a run, because the guess can be wrong.
fn undeclared_cli_warnings(w: &Workflow) -> Json {
    let mut out = Vec::new();
    for node in &w.nodes {
        let NodeKind::Command { command, .. } = &node.kind else {
            continue;
        };
        for cli in likely_clis(command) {
            let declared = w
                .requires
                .iter()
                .any(|r| r.kind == RequirementKind::Cli && r.name == cli);
            if declared {
                continue;
            }
            out.push(obj([
                ("nodeId", st(&node.id)),
                ("cli", st(&cli)),
                (
                    "message",
                    st(format!(
                        "This step seems to run \"{cli}\", which requires does not declare. Add {{\"cli\": \"{cli}\"}} to requires so a missing install is reported before the run starts."
                    )),
                ),
            ]));
        }
    }
    Json::Array(out)
}

fn validate<H: WorkflowHost>(host: &mut H, input: &Json, now: u64) -> Result<Json, String> {
    // The same parse and checks as workflows.add, without saving anything.
    let (parsed, review) = new_workflow_from(input, now, host.caller())?;
    let list = host.load()?;
    let existing = match input.get("id") {
        None => None,
        Some(_) => {
            let id = text(input.get("id"), "id", 128)?;
            list.iter().find(|w| w.id == id)
        }
    };
    // Checking a change to an existing workflow (`id`) judges the values as update would: when
    // the change gives none, the stored values of the inputs it still declares stay.
    let given = match input.get("workflow") {
        Some(Json::Object(w)) => w.contains_key("inputValues"),
        _ => input.get("values").is_some(),
    };
    let mut draft = parsed;
    if let Some(existing) = existing {
        if !given {
            draft.input_values = declared_values(&draft.inputs, &existing.input_values);
        }
        // A JSON change that does not mention `requires` keeps the stored list, as update does.
        let requires_given = match input.get("workflow") {
            Some(Json::Object(w)) => w.contains_key("requires"),
            _ => true,
        };
        if !requires_given {
            draft.requires = existing.requires.clone();
        }
    }
    // Read only: add would be refused at the limit, so say so here instead of at save time.
    let mut issues = problems(host, &draft);
    // Checking a change to an existing workflow adds nothing, so the limit does not apply.
    if existing.is_none() && list.len() >= WORKFLOWS_MAX {
        issues.push(WorkflowIssue {
            node_id: None,
            message: format!(
                "At most {WORKFLOWS_MAX} workflows can exist; remove one before adding another"
            ),
        });
    }
    if let Some(problem) = scope_problem(host.caller(), &draft) {
        issues.push(WorkflowIssue {
            node_id: None,
            message: problem,
        });
    }
    let (commands, mut prompts) = review_texts(&draft.nodes);
    prompts.extend(summary_review_prompt(draft.summary_template.as_deref()));
    Ok(obj([
        ("issues", issues_json(&issues)),
        ("warnings", all_warnings(&draft)),
        ("commands", commands_json(&commands)),
        ("prompts", prompts_json(&prompts)),
        (
            "importWarnings",
            warnings_json(&review.map(|r| r.warnings).unwrap_or_default()),
        ),
    ]))
}

fn update<H: WorkflowHost>(host: &mut H, input: &Json, now: u64) -> Result<Json, String> {
    let mut allowed = DEFINITION_FIELDS.to_vec();
    allowed.push("enabled");
    let parsed = definition_from(input.get("workflow"), now, &allowed)?;
    let wanted = match input.get("workflow").and_then(|w| w.get("enabled")) {
        None => None,
        Some(Json::Bool(b)) => Some(*b),
        Some(_) => return Err("enabled must be true or false".into()),
    };
    check_report_to(host.caller(), parsed.report_to.as_ref())?;
    host.update(|host, list| {
        let current = find(&list, input)?.clone();
        if current.needs_review && wanted == Some(true) {
            return Err(NEEDS_REVIEW.into());
        }
        check_scope(host.caller(), &current)?;
        // Only the definition is replaced; the id, creation time and run state stay.
        let mut draft = current.clone();
        draft.name = parsed.definition.name.clone();
        draft.description = parsed.definition.description.clone();
        draft.inputs = parsed.definition.inputs.clone();
        if parsed.requires_given {
            draft.requires = parsed.definition.requires.clone();
        }
        if parsed.decision_model_given {
            draft.decision_model = parsed.definition.decision_model.clone();
        }
        if parsed.summary_template_given {
            draft.summary_template = parsed.definition.summary_template.clone();
        }
        if parsed.report_to_given {
            draft.report_to = parsed.report_to.clone();
        }
        if parsed.workspace_given {
            draft.workspace = parsed.definition.workspace.clone();
        }
        if parsed.concurrency_given {
            draft.concurrency = parsed.definition.concurrency;
        }
        draft.nodes = parsed.definition.nodes.clone();
        draft.edges = parsed.definition.edges.clone();
        // Values of inputs the new definition dropped go with them; given ones are checked as given.
        draft.input_values = match &parsed.values {
            Some(values) => values.clone(),
            None => declared_values(&draft.inputs, &current.input_values),
        };
        draft.enabled = wanted.unwrap_or(current.enabled);
        check_scope(host.caller(), &draft)?;
        let issues = problems(host, &draft);
        // A workflow that cannot run is paused rather than left to fail on its schedule.
        let enabled = draft.enabled && issues.is_empty();
        draft.enabled = enabled;
        let schedules = |w: &Workflow| -> Vec<(String, Schedule)> {
            super::schedule::schedule_triggers(w)
                .into_iter()
                .map(|(node, schedule)| (node.id.clone(), schedule.clone()))
                .collect()
        };
        let same_schedule = schedules(&current) == schedules(&draft);
        // A new schedule, or turning it back on, counts from now; otherwise the time stands.
        let next =
            if enabled && (!current.enabled || !same_schedule || current.next_run_at.is_none()) {
                scheduled(&draft, now)?
            } else {
                draft
            };
        let mut result = obj([
            ("id", st(&next.id)),
            ("enabled", Json::Bool(enabled)),
            ("issues", issues_json(&issues)),
        ]);
        let warnings = workflow_warnings(&next);
        if let (false, Json::Object(map)) = (warnings.is_empty(), &mut result) {
            map.insert("warnings", issues_json(&warnings));
        }
        Ok((replace(list, next), result))
    })
}

fn set_inputs<H: WorkflowHost>(host: &mut H, input: &Json) -> Result<Json, String> {
    let values = input_values(input.get("values"), "values")?;
    host.update(|host, list| {
        let current = find(&list, input)?.clone();
        // Only the values given are checked here; the rest may still be missing.
        let declared: OrderedMap<_> = values
            .keys()
            .filter_map(|key| current.inputs.get(key).map(|i| (key.clone(), i.clone())))
            .collect();
        let bad = input_value_problems(&declared, &values);
        if !bad.is_empty() {
            let names: Vec<&str> = current.inputs.keys().map(String::as_str).collect();
            return Err(format!(
                "{}. Declared inputs: {}",
                bad.join("; "),
                if names.is_empty() {
                    "none".to_string()
                } else {
                    names.join(", ")
                }
            ));
        }
        check_scope(host.caller(), &current)?;
        let mut next = current;
        for (key, value) in values.iter() {
            next.input_values.insert(key.clone(), value.clone());
        }
        check_scope(host.caller(), &next)?;
        let result = obj([
            ("id", st(&next.id)),
            ("inputValues", ser(&next.input_values)),
            ("issues", issues_json(&problems(host, &next))),
        ]);
        Ok((replace(list, next), result))
    })
}

/// The error for a start path that found requirements missing: a sentence, then the missing
/// list as compact JSON so the Mono can read which ones and what to tell the user.
fn missing_requirements(check: &Preflight) -> String {
    format!(
        "The workflow cannot run yet. Missing requirements: {}",
        check.missing_json().stringify(false)
    )
}

/// The per-run values of `workflows.run`, checked against the declared inputs the way
/// `setInputs` checks them, with each `project` value resolved to an assigned project.
fn run_values<H: WorkflowHost>(
    host: &H,
    w: &Workflow,
    input: &Json,
) -> Result<OrderedMap<InputValue>, String> {
    match input.get("values") {
        None => Ok(OrderedMap::new()),
        given => checked_run_values(host, w, input_values(given, "values")?),
    }
}

/// `values` for one run, checked against the declared inputs of `w` the way `setInputs` checks
/// them, with each `project` value resolved to an assigned project. The one rule behind
/// `workflows.run` and the app's Run dialog.
pub fn checked_run_values<H: WorkflowHost>(
    host: &H,
    w: &Workflow,
    mut values: OrderedMap<InputValue>,
) -> Result<OrderedMap<InputValue>, String> {
    let declared: OrderedMap<_> = values
        .keys()
        .filter_map(|key| w.inputs.get(key).map(|i| (key.clone(), i.clone())))
        .collect();
    let bad = input_value_problems(&declared, &values);
    if !bad.is_empty() {
        let names: Vec<&str> = w.inputs.keys().map(String::as_str).collect();
        return Err(format!(
            "{}. Declared inputs: {}",
            bad.join("; "),
            if names.is_empty() {
                "none".to_string()
            } else {
                names.join(", ")
            }
        ));
    }
    for (name, input) in w.inputs.iter() {
        if input.ty != super::model::InputType::Project {
            continue;
        }
        if let Some(InputValue::String(given)) = values.get(name).cloned() {
            let path = host
                .project_path(&given)
                .ok_or("Choose one of this Mono's assigned projects by full path")?;
            values.insert(name.clone(), InputValue::String(path));
        }
    }
    Ok(values)
}

fn run<H: WorkflowHost>(host: &mut H, input: &Json) -> Result<Json, String> {
    let workflows = host.load()?;
    let current = find(&workflows, input)?.clone();
    if current.needs_review {
        return Err(NEEDS_REVIEW.into());
    }
    // A workflow starts up to concurrency.max runs at once and queues the rest.
    let waiting = queued_count(&host.runs(&current.id)?);
    // Requests not claimed yet will queue too: they count against the cap.
    let unclaimed = usize::from(current.run_requested) + current.run_backlog.len();
    if waiting + unclaimed >= QUEUED_RUNS_MAX {
        return Err(format!(
            "That workflow already has {QUEUED_RUNS_MAX} runs waiting in its queue, the most it keeps. Wait for some to start, or cancel some with workflows.stop and a runId"
        ));
    }
    let values = run_values(host, &current, input)?;
    let mut asked = current.clone();
    asked.run_values = Some(values.clone());
    let effective = with_run_values(&asked);
    check_scope(host.caller(), &effective)?;
    let issues = problems(host, &effective);
    if !issues.is_empty() {
        return Err(format!(
            "The workflow cannot run yet: {}",
            issues_text(&issues)
        ));
    }
    // A paused workflow is paused on purpose; running it would go around that.
    if !current.enabled {
        return Err(NOT_ENABLED.into());
    }
    // Outside the edit below: checking can take seconds, and the edit may run twice.
    if !effective.requires.is_empty() {
        let check = host.preflight(&effective);
        if !check.all_met() {
            return Err(missing_requirements(&check));
        }
    }
    let caller = host.caller().cloned();
    host.update(|_, list| {
        let mut latest = find(&list, input)?.clone();
        if latest.needs_review {
            return Err(NEEDS_REVIEW.into());
        }
        if !latest.enabled {
            return Err(NOT_ENABLED.into());
        }
        let request = RunRequest {
            caller: run_caller_of(caller.as_ref(), &latest),
            // Only for the run that is about to start; never written to the stored input values.
            values: (!values.is_empty()).then(|| values.clone()),
        };
        // Several calls in one turn: each waits behind the one before it.
        if latest.run_requested && latest.run_backlog.len() + 1 + waiting >= QUEUED_RUNS_MAX {
            return Err(format!(
                "That workflow already has {QUEUED_RUNS_MAX} runs waiting, the most it keeps. Wait for some to start, or cancel some with workflows.stop and a runId"
            ));
        }
        latest.push_run_request(request);
        Ok((replace(list, latest), ()))
    })?;
    host.request_check_now();
    let queued =
        waiting + unclaimed > 0 || host.live_runs(&current.id) >= current.concurrency.limit();
    let mut result = vec![("id", st(&current.id))];
    if queued {
        let position = waiting + unclaimed + 1;
        result.push(("queued", Json::Bool(true)));
        result.push(("position", Json::Number(position as f64)));
        result.push((
            "note",
            st(format!(
                "All {} slots are busy, so the run waits in the queue (place {position}) and starts on its own when a run ends.",
                current.concurrency.limit()
            )),
        ));
    } else {
        result.push(("queued", Json::Bool(false)));
        result.push((
            "note",
            st(if host.caller().is_some() {
                "It starts now, on its own. Its summary is posted to your chat when it finishes."
            } else {
                "It starts now, on its own."
            }),
        ));
    }
    Ok(Json::Object(result.into_iter().collect()))
}

fn stop<H: WorkflowHost>(host: &mut H, input: &Json) -> Result<Json, String> {
    let workflows = host.load()?;
    let current = find(&workflows, input)?.clone();
    check_scope(host.caller(), &current)?;
    let runs = host.runs(&current.id).unwrap_or_default();
    // One run of the workflow, named by its id; a queued one is cancelled on the spot.
    let named = match input.get("runId") {
        None | Some(Json::Null) => None,
        given => Some(text(given, "runId", 128)?),
    };
    if let Some(run_id) = &named {
        let run = runs
            .iter()
            .find(|r| r.id == *run_id)
            .ok_or("No run with that id; run workflows.runs")?;
        match run.status {
            RunStatus::Queued => {
                if !host.cancel_queued(&current.id, run_id)? {
                    return Err("That run is no longer queued".into());
                }
                return Ok(obj([
                    ("id", st(&current.id)),
                    ("runId", st(run_id)),
                    (
                        "note",
                        st("The queued run was cancelled; it never started."),
                    ),
                ]));
            }
            RunStatus::Running if host.is_running(&current.id) => {}
            _ => return Err("That run is not going or queued".into()),
        }
    } else {
        // A Mono takes back only the runs it asked for; the user takes back all of them.
        let mine = host.caller().map(|c| c.id.clone());
        let pending = match &mine {
            Some(mono) => current.pending_requests_of(mono),
            None => current.pending_requests(),
        };
        if !host.is_running(&current.id) && pending > 0 {
            // Runs asked for and not claimed yet: stopping them takes the requests back.
            let dropped = host.update(|_, list| {
                let mut dropped = 0;
                let list = list
                    .into_iter()
                    .map(|mut w| {
                        if w.id == current.id {
                            dropped = match &mine {
                                Some(mono) => w.cancel_requests_of(mono),
                                None => w.cancel_requests(),
                            };
                        }
                        w
                    })
                    .collect();
                Ok((list, dropped))
            })?;
            let waiting = queued_count(&runs);
            let mut note =
                "The runs that were asked for and had not started were cancelled.".to_string();
            if waiting > 0 {
                note.push_str(&format!(
                    " {waiting} queued run{} still wait{}; cancel with workflows.stop and a runId.",
                    if waiting == 1 { "" } else { "s" },
                    if waiting == 1 { "s" } else { "" }
                ));
            }
            return Ok(obj([
                ("id", st(&current.id)),
                ("cancelledRequests", Json::Number(dropped as f64)),
                ("queuedRemaining", Json::Number(waiting as f64)),
                ("note", st(note)),
            ]));
        }
        if !host.is_running(&current.id) {
            let waiting: Vec<String> = queued_fifo(&runs).iter().map(|r| r.id.clone()).collect();
            return Err(if waiting.is_empty() {
                "That workflow is not running".into()
            } else {
                format!(
                    "That workflow has no run going, only queued ones. Pass runId to cancel one: {}",
                    waiting.join(", ")
                )
            });
        }
        let going: Vec<&str> = runs
            .iter()
            .filter(|r| r.status == RunStatus::Running)
            .map(|r| r.id.as_str())
            .collect();
        if going.len() > 1 {
            return Err(format!(
                "{} runs of that workflow are going. Pass runId to stop one: {}",
                going.len(),
                going.join(", ")
            ));
        }
    }
    host.update(|_, list| {
        let list = list
            .into_iter()
            .map(|mut w| {
                if w.id == current.id {
                    match &named {
                        Some(run_id) => {
                            if !w.stop_run_ids.contains(run_id) {
                                w.stop_run_ids.push(run_id.clone());
                            }
                        }
                        None => w.stop_requested = true,
                    }
                }
                w
            })
            .collect();
        Ok((list, ()))
    })?;
    host.request_check_now();
    let mut result = vec![
        ("id", st(&current.id)),
        ("note", st("Stop requested; the run ends within seconds.")),
    ];
    if let Some(run_id) = &named {
        result.push(("runId", st(run_id)));
    }
    // A stop never stops or deletes a cloud instance: say which ones the run leaves.
    let stopping = runs.iter().find(|r| match &named {
        Some(run_id) => r.id == *run_id,
        None => r.status == RunStatus::Running,
    });
    if let Some(run) = stopping.filter(|r| !r.cloud_instances.is_empty()) {
        result.push(("cloudInstances", instances_json(&run.cloud_instances)));
        result.push((
            "cloudInstancesNote",
            st(left_instances_text("This run", &run.cloud_instances)),
        ));
    }
    Ok(Json::Object(result.into_iter().collect()))
}

fn pause<H: WorkflowHost>(host: &mut H, input: &Json) -> Result<Json, String> {
    host.update(|host, list| {
        let mut next = find(&list, input)?.clone();
        check_scope(host.caller(), &next)?;
        next.enabled = false;
        let result = obj([("id", st(&next.id)), ("enabled", Json::Bool(false))]);
        Ok((replace(list, next), result))
    })
}

fn resume<H: WorkflowHost>(host: &mut H, input: &Json, now: u64) -> Result<Json, String> {
    host.update(|host, list| {
        let mut current = find(&list, input)?.clone();
        if current.needs_review {
            return Err(NEEDS_REVIEW.into());
        }
        check_scope(host.caller(), &current)?;
        let issues = problems(host, &current);
        if !issues.is_empty() {
            return Err(format!(
                "The workflow cannot be resumed yet: {}",
                issues_text(&issues)
            ));
        }
        current.enabled = true;
        let next = scheduled(&current, now)?;
        let result = obj([("id", st(&next.id)), ("enabled", Json::Bool(true))]);
        Ok((replace(list, next), result))
    })
}

fn resume_run<H: WorkflowHost>(host: &mut H, input: &Json) -> Result<Json, String> {
    let run_id = text(input.get("runId"), "runId", 128)?;
    let workflows = host.load()?;
    let current = find(&workflows, input)?.clone();
    if current.needs_review {
        return Err(NEEDS_REVIEW.into());
    }
    check_scope(host.caller(), &current)?;
    let max = current.concurrency.limit();
    if host.live_runs(&current.id) >= max {
        return Err(if max == 1 {
            "That workflow is already running".to_string()
        } else {
            format!("That workflow already has {max} runs going, the most it allows")
        });
    }
    let run = host
        .runs(&current.id)?
        .into_iter()
        .find(|run| run.id == run_id)
        .ok_or("No run with that id; run workflows.runs")?;
    if run.status != super::model::RunStatus::Interrupted {
        let status = ser(&run.status);
        return Err(format!(
            "Only an interrupted run can be resumed; this one is {}",
            status.as_str().unwrap_or_default()
        ));
    }
    // A worktree the user removed is made again from its branch; without the branch the run
    // has nowhere to continue.
    if let Some(problem) = super::run_worktree::resume_problem(&run) {
        return Err(problem);
    }
    // What the run was made with and what the workflow asks now both have to be there.
    // The run executes its own snapshot with its effective values, so that is what is checked.
    check_scope(host.caller(), &with_run_values(&run.definition))?;
    let mut stored = run.definition.clone();
    stored.requires = union_requires(&run.definition.requires, &current.requires);
    if !stored.requires.is_empty() {
        let check = host.preflight(&stored);
        if !check.all_met() {
            return Err(missing_requirements(&check));
        }
    }
    host.update(|_, list| {
        let list = list
            .into_iter()
            .map(|mut w| {
                if w.id == current.id {
                    w.resume_run_id = Some(run.id.clone());
                }
                w
            })
            .collect();
        Ok((list, ()))
    })?;
    host.request_check_now();
    Ok(obj([
        ("id", st(&current.id)),
        ("runId", st(&run.id)),
        ("note", st("It continues from where it stopped.")),
    ]))
}

fn remove<H: WorkflowHost>(host: &mut H, input: &Json) -> Result<Json, String> {
    let workflows = host.load()?;
    let current = find(&workflows, input)?.clone();
    check_scope(host.caller(), &current)?;
    if host.is_running(&current.id) {
        return Err("Stop the workflow before removing it".into());
    }
    let waiting = queued_count(&host.runs(&current.id).unwrap_or_default());
    if waiting > 0 {
        return Err(format!(
            "Cancel its {waiting} queued run{} before removing it (workflows.stop with a runId)",
            if waiting == 1 { "" } else { "s" }
        ));
    }
    host.update(|_, list| {
        Ok((
            list.into_iter().filter(|w| w.id != current.id).collect(),
            (),
        ))
    })?;
    // An interrupted run never reported, so its history is the only place that names the cloud
    // instances it left. They are not stopped or deleted: they are named in the answer.
    let history = host.runs(&current.id).unwrap_or_default();
    let left = interrupted_instances(&history);
    // The worktrees of its runs stay on disk: the history that named them goes with the workflow.
    let trees = worktrees_left(&history);
    // The history of a workflow that is gone is of no use; losing the cleanup is harmless.
    host.clear_runs(&current.id);
    let mut result = vec![("removed", st(&current.name))];
    if !trees.is_empty() {
        result.push((
            "worktreesKept",
            Json::Array(
                trees
                    .iter()
                    .map(|(path, branch)| obj([("path", st(path)), ("branch", st(branch))]))
                    .collect(),
            ),
        ));
        result.push(("worktreesNote", st(worktrees_left_text(&trees))));
    }
    if !left.is_empty() {
        result.push(("cloudInstances", instances_json(&left)));
        result.push((
            "cloudInstancesNote",
            st(left_instances_text(
                "The interrupted runs of this workflow",
                &left,
            )),
        ));
    }
    Ok(Json::Object(result.into_iter().collect()))
}

/// The worktrees the runs of a workflow leave on disk, as `(path, branch)`, each once.
pub fn worktrees_left(runs: &[WorkflowRun]) -> Vec<(String, String)> {
    let mut seen: Vec<(String, String)> = Vec::new();
    for tree in runs.iter().flat_map(super::run_worktree::kept_worktrees) {
        if !seen.contains(&tree) {
            seen.push(tree);
        }
    }
    seen
}

/// What the removal of a workflow says about the worktrees its runs leave.
pub fn worktrees_left_text(trees: &[(String, String)]) -> String {
    let list: Vec<String> = trees
        .iter()
        .map(|(path, branch)| format!("{path} ({branch})"))
        .collect();
    format!(
        "{} worktree{} of its runs stay on disk, with their branches, because the run history that names them is removed: {}. Remove them with git when you no longer need them.",
        trees.len(),
        if trees.len() == 1 { "" } else { "s" },
        list.join("; ")
    )
}

fn export<H: WorkflowHost>(host: &mut H, input: &Json) -> Result<Json, String> {
    let workflows = host.load()?;
    let current = find(&workflows, input)?;
    if let Some(problem) = export_path_problem(current) {
        return Err(format!("This workflow cannot be exported: {problem}"));
    }
    Ok(obj([("yaml", st(export_workflow(current)))]))
}

fn import<H: WorkflowHost>(host: &mut H, input: &Json, now: u64) -> Result<Json, String> {
    let yaml = text(input.get("yaml"), "yaml", WORKFLOW_DEFINITION_MAX_BYTES)?;
    let preview = preview_import(&yaml, &ModelCatalog::unprobed())?;
    let values = match input.get("values") {
        None => OrderedMap::new(),
        given => input_values(given, "values")?,
    };
    let mut created = finish_import(&preview, &values, now)?;
    created.nodes = created
        .nodes
        .into_iter()
        .map(|node| anchor_node(node, now))
        .collect();
    // Only the user may enable what came from a file.
    created.needs_review = true;
    check_scope(host.caller(), &created)?;
    host.update(|_, mut list| {
        if list.len() >= WORKFLOWS_MAX {
            return Err(format!("At most {WORKFLOWS_MAX} workflows can exist"));
        }
        list.push(created.clone());
        Ok((list, ()))
    })?;
    Ok(obj([
        ("id", st(&created.id)),
        ("name", st(&created.name)),
        ("enabled", Json::Bool(false)),
        ("issues", issues_json(&problems(host, &created))),
        ("commands", commands_json(&preview.commands)),
        ("prompts", prompts_json(&preview.prompts)),
        ("importWarnings", warnings_json(&preview.warnings)),
        (
            "note",
            st("Saved paused. Check the commands and prompts with the user; only the user can enable it, in Workflows."),
        ),
    ]))
}

fn runs<H: WorkflowHost>(host: &mut H, input: &Json) -> Result<Json, String> {
    let workflows = host.load()?;
    let current = find(&workflows, input)?;
    let limit = match input.get("limit") {
        None | Some(Json::Null) => RUNS_DEFAULT,
        Some(Json::Number(n)) if n.fract() == 0.0 && (1.0..=RUNS_MAX).contains(n) => *n,
        Some(_) => return Err(format!("limit must be a whole number from 1 to {RUNS_MAX}")),
    };
    let runs = host.runs(&current.id)?;
    let detailed = runs.iter().take(limit as usize).map(|run| {
        let mut detail = run_detail(run);
        if let (Some(place), Json::Object(map)) = (queue_position(&runs, &run.id), &mut detail) {
            map.insert("queuePosition", Json::Number(place as f64));
        }
        detail
    });
    let mut out = vec![("runs", Json::Array(detailed.collect()))];
    // Runs asked for that no claim has answered yet; workflows.stop takes them back.
    if current.pending_requests() > 0 {
        out.push((
            "pendingRequests",
            Json::Number(current.pending_requests() as f64),
        ));
    }
    Ok(Json::Object(out.into_iter().collect()))
}
