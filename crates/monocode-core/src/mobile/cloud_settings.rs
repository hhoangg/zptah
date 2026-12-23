//! Cloud settings for a paired web device: `cloudSettings.get`, `cloudSettings.update`,
//! `cloudSettings.removePlan` and `cloudSettings.removeAccount`.
//!
//! A remote device may read the Docker accounts (Docker ID, status, expiry, what uses them),
//! pick an account per project, change a project's codespace settings and default backend,
//! switch "Copy my Claude setup" and its instructions, and remove an account after the same
//! plan and confirmation the desktop shows. It can never add or replace an account, check a
//! token, sign in to GitHub, or send or receive a token (security findings H-03, G4, H1):
//!
//! * [`parse_update`] is an allow-list. A key outside [`UPDATE_KEYS`] (or
//!   [`CODESPACE_KEYS`]) is `forbidden`, as is any text that looks like a token.
//! * Nothing here reads a token: the account list is [`DockerAccountSummary`], which has none,
//!   and [`view`] builds every reply field by field.
//! * The removal runs through `sandboxes::removal`, the desktop's own plan and apply, against a
//!   plan this host kept (the device cannot make up the plan it confirms).
use super::policy::{Code, Failure};
use crate::cloud_sessions::{
    docker_config,
    kit_prefs::{self, CloudKitPrefs, Enable},
    project_cloud::{self, DefaultBackend},
};
use crate::codespaces::{self, AuthStatus};
use crate::docker_accounts::{DockerAccountSummary, DockerAccounts};
use crate::sandboxes::{
    account,
    removal::{self, RemovalOutcome, RemovalPlan},
    SbxRunner,
};
use crate::store::Store;
use serde_json::{json, Map, Value};
use std::path::Path;
use std::sync::Mutex;

/// The relay methods of this module.
pub const METHODS: [&str; 4] = [
    "cloudSettings.get",
    "cloudSettings.update",
    "cloudSettings.removePlan",
    "cloudSettings.removeAccount",
];

/// `cloudSettings.update` fields a remote device may send. Everything else is refused: there is
/// no field for a token, a Docker ID to add, a repository, a credential or a Claude account.
pub const UPDATE_KEYS: [&str; 7] = [
    "copyClaudeSetup",
    "copyInstructions",
    "acknowledgeNotice",
    "projectId",
    "defaultBackend",
    "dockerAccount",
    "codespace",
];
/// The `codespace` fields of `cloudSettings.update`.
pub const CODESPACE_KEYS: [&str; 4] = [
    "baseRef",
    "devcontainerPath",
    "machine",
    "idleTimeoutMinutes",
];
const REMOVE_PLAN_KEYS: [&str; 1] = ["accountId"];
const REMOVE_KEYS: [&str; 3] = ["accountId", "planId", "deleteSandboxes"];
/// The most characters of any text a device may send here.
const TEXT_MAX: usize = 256;
/// Plans kept for confirmation; the oldest go first.
const PENDING_MAX: usize = 16;

fn forbidden() -> Failure {
    Code::Forbidden.failure()
}

fn invalid() -> Failure {
    Failure::from("Invalid mobile parameters")
}

/// Text that is a token or carries one, by the same rules that mask secrets in CLI output.
fn looks_secret(text: &str) -> bool {
    crate::sandboxes::redact(text) != text
}

/// A text value of a device's call: bounded, no control characters, never token-shaped.
fn text(value: &Value) -> Result<String, Failure> {
    let text = value.as_str().ok_or_else(invalid)?;
    if text.chars().count() > TEXT_MAX || text.chars().any(char::is_control) {
        return Err(invalid());
    }
    if looks_secret(text) {
        return Err(forbidden());
    }
    Ok(text.to_owned())
}

/// An account or project id: non-empty and without white space.
fn id(value: &Value) -> Result<String, Failure> {
    let id = text(value)?;
    if id.is_empty() || id.chars().any(char::is_whitespace) || !docker_config::valid_account_id(&id)
    {
        return Err(invalid());
    }
    Ok(id)
}

fn object<'a>(params: &'a Value, allowed: &[&str]) -> Result<&'a Map<String, Value>, Failure> {
    let map = params.as_object().ok_or_else(invalid)?;
    if map.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(forbidden());
    }
    Ok(map)
}

fn flag(map: &Map<String, Value>, key: &str) -> Result<Option<bool>, Failure> {
    map.get(key)
        .map(|value| value.as_bool().ok_or_else(invalid))
        .transpose()
}

// ---------------------------------------------------------------------------------------- update

/// What a `cloudSettings.update` asks for, after the allow-list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Update {
    pub copy_claude_setup: Option<bool>,
    pub copy_instructions: Option<bool>,
    pub acknowledge_notice: bool,
    pub project: Option<ProjectChange>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectChange {
    pub project_id: String,
    pub default_backend: Option<DefaultBackend>,
    /// `Some(None)` clears the account.
    pub docker_account: Option<Option<String>>,
    pub codespace: CodespaceChange,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodespaceChange {
    pub base_ref: Option<String>,
    pub devcontainer_path: Option<String>,
    /// `Some(None)` goes back to the default machine.
    pub machine: Option<Option<String>>,
    pub idle_timeout_minutes: Option<u32>,
}

impl CodespaceChange {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// Reads a `cloudSettings.update`. Any key or value outside the allow-list is refused whole:
/// nothing is applied from a call that names a field a remote device may not set.
pub fn parse_update(params: &Value) -> Result<Update, Failure> {
    let map = object(params, &UPDATE_KEYS)?;
    let mut update = Update {
        copy_claude_setup: flag(map, "copyClaudeSetup")?,
        copy_instructions: flag(map, "copyInstructions")?,
        acknowledge_notice: flag(map, "acknowledgeNotice")?.unwrap_or(false),
        project: None,
    };
    let has_project_field = ["defaultBackend", "dockerAccount", "codespace"]
        .iter()
        .any(|key| map.contains_key(*key));
    match (map.get("projectId"), has_project_field) {
        (Some(project_id), _) => {
            let project_id = text(project_id)?;
            if project_id.is_empty() {
                return Err(invalid());
            }
            let default_backend = match map.get("defaultBackend").map(Value::as_str) {
                None => None,
                Some(Some("codespace")) => Some(DefaultBackend::Codespace),
                Some(Some("sandbox")) => Some(DefaultBackend::Sandbox),
                Some(_) => return Err(invalid()),
            };
            let docker_account = match map.get("dockerAccount") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(account) => Some(Some(id(account)?)),
            };
            let codespace = match map.get("codespace") {
                None => CodespaceChange::default(),
                Some(change) => parse_codespace(change)?,
            };
            if default_backend.is_none() && docker_account.is_none() && codespace.is_empty() {
                return Err(invalid());
            }
            update.project = Some(ProjectChange {
                project_id,
                default_backend,
                docker_account,
                codespace,
            });
        }
        (None, true) => return Err(invalid()),
        (None, false) => {}
    }
    if update.acknowledge_notice && update.copy_claude_setup != Some(true) {
        return Err(invalid());
    }
    if update.copy_claude_setup.is_none()
        && update.copy_instructions.is_none()
        && update.project.is_none()
    {
        return Err(invalid());
    }
    Ok(update)
}

fn parse_codespace(value: &Value) -> Result<CodespaceChange, Failure> {
    let map = object(value, &CODESPACE_KEYS)?;
    let mut change = CodespaceChange::default();
    if let Some(value) = map.get("baseRef") {
        change.base_ref = Some(text(value)?);
    }
    if let Some(value) = map.get("devcontainerPath") {
        change.devcontainer_path = Some(text(value)?);
    }
    change.machine = match map.get("machine") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(value) => Some(Some(text(value)?)),
    };
    if let Some(value) = map.get("idleTimeoutMinutes") {
        let minutes = value
            .as_u64()
            .and_then(|m| u32::try_from(m).ok())
            .ok_or_else(invalid)?;
        change.idle_timeout_minutes = Some(minutes);
    }
    if change.is_empty() {
        return Err(invalid());
    }
    Ok(change)
}

/// Applies the kit part of an update to the saved preferences. Turning the kit on copies the
/// user's MCP secrets to cloud workspaces, so it needs the desktop's notice accepted first: here
/// by the device saying so in the same call, after showing the notice text.
pub fn apply_kit(prefs: &mut CloudKitPrefs, update: &Update) -> Result<(), Failure> {
    let mut next = prefs.clone();
    match update.copy_claude_setup {
        Some(true) => {
            if update.acknowledge_notice {
                next.acknowledge_notice();
            } else if next.request_enable() == Enable::NeedsNotice {
                return Err(Failure::from(
                    "Read and accept the notice before turning this on.",
                ));
            }
        }
        Some(false) => next.disable(),
        None => {}
    }
    if let Some(on) = update.copy_instructions {
        next.instructions = on;
    }
    *prefs = next;
    Ok(())
}

/// Applies the project part of an update. Everything is validated before anything is written, so
/// a refused change leaves the project as it was.
pub fn apply_project(
    store: &Store,
    cwd: &str,
    accounts: &[DockerAccountSummary],
    change: &ProjectChange,
) -> Result<(), Failure> {
    let mut project = project_cloud::load(store, cwd).map_err(Failure::from)?;
    if let Some(backend) = change.default_backend {
        project.default_backend = Some(backend);
    }
    if let Some(wanted) = &change.docker_account {
        match (wanted, project.sandbox.as_mut()) {
            (Some(id), Some(sandbox)) => {
                if !accounts.iter().any(|account| account.id == *id) {
                    return Err(Failure::from("That Docker account no longer exists."));
                }
                sandbox.docker_account = Some(id.clone());
            }
            (None, Some(sandbox)) => sandbox.docker_account = None,
            (None, None) => {}
            (Some(_), None) => {
                return Err(Failure::from(
                    "This project has no Docker Sandbox settings yet. Set them up on the desktop first.",
                ));
            }
        }
    }
    let codespace = &change.codespace;
    if let Some(value) = &codespace.base_ref {
        project.codespace.base_ref = value.clone();
    }
    if let Some(value) = &codespace.devcontainer_path {
        project.codespace.devcontainer_path = value.clone();
    }
    if let Some(value) = &codespace.machine {
        project.codespace.machine = value.clone();
    }
    if let Some(minutes) = codespace.idle_timeout_minutes {
        project.codespace.idle_timeout_minutes = minutes;
    }
    project_cloud::save(store, cwd, &project).map_err(Failure::from)?;
    Ok(())
}

// ---------------------------------------------------------------------------------------- view

/// A rail project: its id on the wire and its folder.
#[derive(Clone, Debug)]
pub struct ProjectRef {
    pub project_id: String,
    pub cwd: String,
}

/// The folder name of a project, as the desktop lists it.
pub fn folder_name(cwd: &str) -> String {
    Path::new(cwd).file_name().map_or_else(
        || cwd.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn users_of(store: &Store, account_id: &str) -> Vec<String> {
    let mut users: Vec<String> = project_cloud::projects_using_docker_account(store, account_id)
        .unwrap_or_default()
        .iter()
        .map(|cwd| folder_name(cwd))
        .collect();
    users.extend(
        account::sandboxes_pinned_to(store, account_id)
            .unwrap_or_default()
            .into_iter()
            .map(|name| format!("sandbox {name}")),
    );
    users
}

/// The `cloudSettings.get` reply, built field by field: no token, no path, no repository URL.
/// `show_users` is false for a device limited to some projects (see `usedBy`); the reply then
/// says `scoped: true` so the web app does not offer what the desktop would refuse.
pub fn view(
    store: &Store,
    kit: &CloudKitPrefs,
    gh: Option<&AuthStatus>,
    accounts: &[DockerAccountSummary],
    projects: &[ProjectRef],
    show_users: bool,
) -> Value {
    let accounts: Vec<Value> = accounts
        .iter()
        .map(|account| {
            json!({
                "id": account.id,
                "dockerId": account.docker_id,
                "status": account.status.as_str(),
                "statusLabel": account.status.label(),
                "expiresAt": account.expires_at,
                // A device limited to some projects must not learn the names of the others.
                "usedBy": if show_users { users_of(store, &account.id) } else { Vec::new() },
            })
        })
        .collect();
    let projects: Vec<Value> = projects
        .iter()
        .filter_map(|project| {
            let loaded = project_cloud::load(store, &project.cwd).ok()?;
            Some(json!({
                "projectId": project.project_id,
                "name": folder_name(&project.cwd),
                "defaultBackend": match loaded.effective_default_backend() {
                    DefaultBackend::Codespace => "codespace",
                    DefaultBackend::Sandbox => "sandbox",
                },
                "sandboxConfigured": loaded.sandbox.is_some(),
                "dockerAccount": loaded.sandbox.as_ref().and_then(|s| s.docker_account.clone()),
                "codespace": {
                    "baseRef": loaded.codespace.base_ref,
                    "devcontainerPath": loaded.codespace.devcontainer_path,
                    "machine": loaded.codespace.machine,
                    "idleTimeoutMinutes": loaded.codespace.idle_timeout_minutes,
                },
            }))
        })
        .collect();
    let range = codespaces::IDLE_TIMEOUT_MINUTES;
    json!({
        "copyClaudeSetup": {
            "enabled": kit.enabled,
            "instructions": kit.instructions,
            "noticeAccepted": kit.notice_acknowledged,
            "notice": kit_prefs::NOTICE,
        },
        "github": {
            "signedIn": gh.is_some_and(|gh| gh.logged_in),
            "user": gh.and_then(|gh| gh.user.clone()),
            "codespaceScope": gh.is_some_and(|gh| gh.has_codespace_scope),
        },
        "dockerAccounts": accounts,
        "projects": projects,
        "codespaceIdleMinutes": {"min": range.start(), "max": range.end()},
        // The kit and the Docker accounts are refused (`not_selected`) for such a device.
        "scoped": !show_users,
    })
}

// ---------------------------------------------------------------------------------------- removal

/// Plans waiting for their confirmation, per device and account. A removal acts only on the
/// plan this host made: the device sends back the id of the plan it was shown.
#[derive(Default)]
pub struct PendingPlans {
    next: u64,
    plans: Vec<(String, String, String, RemovalPlan)>,
}

impl PendingPlans {
    fn put(&mut self, device: &str, account: &str, plan: RemovalPlan) -> String {
        self.next += 1;
        let plan_id = format!("plan-{}", self.next);
        self.plans
            .retain(|(d, a, ..)| !(d == device && a == account));
        self.plans
            .push((device.to_owned(), account.to_owned(), plan_id.clone(), plan));
        if self.plans.len() > PENDING_MAX {
            self.plans.remove(0);
        }
        plan_id
    }

    fn get(&self, device: &str, account: &str, plan_id: &str) -> Option<RemovalPlan> {
        self.plans
            .iter()
            .find(|(d, a, p, _)| d == device && a == account && p == plan_id)
            .map(|(.., plan)| plan.clone())
    }

    fn drop_for(&mut self, device: &str, account: &str) {
        self.plans
            .retain(|(d, a, ..)| !(d == device && a == account));
    }
}

/// The account id of a `cloudSettings.removePlan`.
pub fn parse_remove_plan(params: &Value) -> Result<String, Failure> {
    let map = object(params, &REMOVE_PLAN_KEYS)?;
    id(map.get("accountId").ok_or_else(invalid)?)
}

/// What a `cloudSettings.removeAccount` names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoveAsk {
    pub account_id: String,
    pub plan_id: String,
    pub delete_sandboxes: bool,
}

pub fn parse_remove(params: &Value) -> Result<RemoveAsk, Failure> {
    let map = object(params, &REMOVE_KEYS)?;
    Ok(RemoveAsk {
        account_id: id(map.get("accountId").ok_or_else(invalid)?)?,
        plan_id: text(map.get("planId").ok_or_else(invalid)?)?,
        delete_sandboxes: flag(map, "deleteSandboxes")?.ok_or_else(invalid)?,
    })
}

fn plan_view(plan_id: &str, account: &DockerAccountSummary, plan: &RemovalPlan) -> Value {
    json!({
        "planId": plan_id,
        "accountId": account.id,
        "dockerId": account.docker_id,
        "lines": removal::consequences(&account.docker_id, plan, &folder_name),
        "projects": plan.projects.iter().map(|cwd| folder_name(cwd)).collect::<Vec<_>>(),
        "live": plan.live.iter().map(|s| json!({"name": s.name, "state": s.state})).collect::<Vec<_>>(),
        "unchecked": plan.unchecked,
        "stale": plan.stale,
        "checkError": plan.check_error,
    })
}

fn account_of(
    accounts: &DockerAccounts,
    account_id: &str,
) -> Result<DockerAccountSummary, Failure> {
    accounts
        .list()
        .map_err(Failure::from)?
        .into_iter()
        .find(|account| account.id == account_id)
        .ok_or_else(|| Failure::from("That Docker account no longer exists."))
}

/// `cloudSettings.removePlan`: reads what removing the account touches (this asks the cloud which
/// recorded sandboxes still exist) and keeps the plan for the confirmation.
pub fn remove_plan(
    store: &Mutex<Store>,
    accounts: &DockerAccounts,
    runner: &dyn SbxRunner,
    pending: &Mutex<PendingPlans>,
    device: &str,
    account_id: &str,
) -> Result<Value, Failure> {
    let summary = account_of(accounts, account_id)?;
    let plan = removal::plan(store, runner, account_id).map_err(Failure::from)?;
    let plan_id = lock(pending)?.put(device, account_id, plan.clone());
    Ok(plan_view(&plan_id, &summary, &plan))
}

/// `cloudSettings.removeAccount`: applies the plan the device confirmed. When something new
/// appeared since (a project or sandbox it was not shown), nothing changes and the new plan comes
/// back to be confirmed again.
pub fn remove_account(
    store: &Mutex<Store>,
    accounts: &DockerAccounts,
    runner: &dyn SbxRunner,
    pending: &Mutex<PendingPlans>,
    device: &str,
    ask: &RemoveAsk,
) -> Result<Value, Failure> {
    let confirmed = lock(pending)?
        .get(device, &ask.account_id, &ask.plan_id)
        .ok_or_else(|| Failure::from("That removal plan is out of date. Plan again."))?;
    let summary = account_of(accounts, &ask.account_id)?;
    match removal::apply(
        store,
        accounts,
        runner,
        &ask.account_id,
        ask.delete_sandboxes,
        &confirmed,
    )
    .map_err(Failure::from)?
    {
        RemovalOutcome::Done(report) => {
            lock(pending)?.drop_for(device, &ask.account_id);
            Ok(json!({
                "outcome": "done",
                "deleted": report.deleted,
                "forgotten": report.forgotten,
                "projectsReset": report.projects_reset,
            }))
        }
        RemovalOutcome::Changed(plan) => {
            let plan_id = lock(pending)?.put(device, &ask.account_id, plan.clone());
            Ok(json!({"outcome": "changed", "plan": plan_view(&plan_id, &summary, &plan)}))
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, Failure> {
    mutex
        .lock()
        .map_err(|_| Failure::from("Desktop is busy; try again"))
}

#[cfg(test)]
mod tests;
