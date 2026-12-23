//! Removing a Docker account never blocks. [`plan`] reads what the removal would touch (the
//! projects that name the account, the sandboxes recorded under it and which of those still
//! exist on the cloud); [`apply`] does it: resets the projects, drops the sandbox records and
//! deletes the saved token, optionally deleting the live sandboxes first.
//!
//! A sandbox is "gone" only when the account's own listing succeeded and does not name it.
//! A listing that fails (offline, rejected token) proves nothing: those sandboxes are
//! reported as unchecked, never dropped silently as gone.
use super::{account, as_account, SandboxInfo, SbxRunner};
use crate::cloud_sessions::{backend::CloudRef, docker_config, project_cloud};
use crate::docker_accounts::DockerAccounts;
use crate::store::Store;
use std::sync::{Mutex, MutexGuard};

fn locked(store: &Mutex<Store>) -> Result<MutexGuard<'_, Store>, String> {
    store
        .lock()
        .map_err(|_| "Native session store unavailable".to_string())
}

/// A recorded sandbox that still exists on the cloud.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveSandbox {
    pub name: String,
    pub id: String,
    pub state: String,
}

/// What removing one account touches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemovalPlan {
    /// Project cwds whose sandbox config names the account; they are reset to no account.
    pub projects: Vec<String>,
    /// Recorded sandboxes the cloud still lists. They keep running and billing under the
    /// account after it is removed from the app.
    pub live: Vec<LiveSandbox>,
    /// Recorded sandboxes whose existence could not be checked (the listing failed).
    pub unchecked: Vec<String>,
    /// Recorded sandboxes the cloud does not list: stale records, dropped silently.
    pub stale: Vec<String>,
    /// Why the cloud could not be asked, when `unchecked` is not empty.
    pub check_error: Option<String>,
}

/// Reads the plan. Only the sandbox listing talks to the network, and the store lock is not
/// held while it does.
pub fn plan(
    store: &Mutex<Store>,
    runner: &dyn SbxRunner,
    account_id: &str,
) -> Result<RemovalPlan, String> {
    let (projects, recorded) = {
        let store = locked(store)?;
        (
            project_cloud::projects_using_docker_account(&store, account_id)?,
            account::pinned_names(&store, account_id)?,
        )
    };
    let mut plan = RemovalPlan {
        projects,
        ..RemovalPlan::default()
    };
    if recorded.is_empty() {
        return Ok(plan);
    }
    match super::list(&as_account(runner, Some(account_id))) {
        Ok(listed) => {
            for name in recorded {
                match find(&listed, &name) {
                    Some(info) => plan.live.push(LiveSandbox {
                        name,
                        id: info.id.clone(),
                        state: info.state.clone(),
                    }),
                    None => plan.stale.push(name),
                }
            }
        }
        Err(error) => {
            plan.unchecked = recorded;
            plan.check_error = Some(super::redact(&error));
        }
    }
    Ok(plan)
}

fn find<'a>(listed: &'a [SandboxInfo], name: &str) -> Option<&'a SandboxInfo> {
    listed
        .iter()
        .find(|info| info.name == name && !is_deleted_state(&info.state))
}

fn is_deleted_state(state: &str) -> bool {
    matches!(
        state.trim().to_ascii_lowercase().as_str(),
        "deleted" | "terminated"
    )
}

/// What [`apply`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemovalReport {
    /// Sandboxes deleted on the cloud (only with `delete_sandboxes`).
    pub deleted: Vec<String>,
    /// Sandbox records dropped from the app.
    pub forgotten: usize,
    /// Projects reset to no Docker account.
    pub projects_reset: usize,
}

/// The answer of [`apply`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemovalOutcome {
    /// The account was removed.
    Done(RemovalReport),
    /// What the removal would touch now differs from what the user confirmed in a way that
    /// would act on something never shown. Nothing was changed: this is the plan to confirm
    /// instead.
    Changed(RemovalPlan),
}

/// Every sandbox name a plan records, whatever its state.
fn recorded_names(plan: &RemovalPlan) -> Vec<&str> {
    plan.live
        .iter()
        .map(|s| s.name.as_str())
        .chain(plan.unchecked.iter().map(String::as_str))
        .chain(plan.stale.iter().map(String::as_str))
        .collect()
}

/// True when acting on `fresh` would touch something `confirmed` did not show: a project, a
/// recorded sandbox or a live sandbox that is new.
fn shows_something_new(confirmed: &RemovalPlan, fresh: &RemovalPlan) -> bool {
    let known = recorded_names(confirmed);
    fresh
        .projects
        .iter()
        .any(|p| !confirmed.projects.contains(p))
        || recorded_names(fresh).iter().any(|n| !known.contains(n))
        || fresh.live.iter().any(|s| {
            !confirmed
                .live
                .iter()
                .any(|c| c.name == s.name && c.id == s.id)
        })
}

/// Removes account `account_id`, acting only on what `confirmed` (the plan the user saw)
/// named. The state is read again first; when it holds a project, a recorded sandbox or a live
/// sandbox the user was not shown, nothing is changed and the new plan is returned so it can be
/// confirmed. With `delete_sandboxes` the confirmed sandboxes the cloud still lists are
/// deleted first; one that fails to delete stops everything before anything is changed, so the
/// account stays and the user can try again. Then: confirmed projects reset, confirmed sandbox
/// records dropped, stored token wiped (last, so a failure leaves a state a retry completes).
pub fn apply(
    store: &Mutex<Store>,
    accounts: &DockerAccounts,
    runner: &dyn SbxRunner,
    account_id: &str,
    delete_sandboxes: bool,
    confirmed: &RemovalPlan,
) -> Result<RemovalOutcome, String> {
    let current = plan(store, runner, account_id)?;
    if shows_something_new(confirmed, &current) {
        return Ok(RemovalOutcome::Changed(current));
    }
    let mut report = RemovalReport::default();
    if delete_sandboxes {
        if current.check_error.is_some() {
            return Err(
                "Could not list the sandboxes of this account, so none were deleted. Try again, or remove the account without deleting them."
                    .into(),
            );
        }
        let bound = as_account(runner, Some(account_id));
        // `current.live` holds nothing outside `confirmed.live` here.
        for sandbox in &current.live {
            match super::delete(&bound, &sandbox.id) {
                Ok(()) => report.deleted.push(sandbox.name.clone()),
                Err(error) if super::is_deleted(&error, &sandbox.id) => {
                    report.deleted.push(sandbox.name.clone());
                }
                Err(error) => {
                    return Err(format!(
                        "Could not delete sandbox {}: {}. The account was not removed.",
                        sandbox.name,
                        super::redact(&error)
                    ));
                }
            }
        }
    }
    {
        let store = locked(store)?;
        let mut configs = docker_config::load_all(&store)?;
        for cwd in &confirmed.projects {
            // A project switched to another account meanwhile keeps that choice.
            if let Some(mut config) = configs.remove(cwd) {
                if config.docker_account.as_deref() != Some(account_id) {
                    continue;
                }
                config.docker_account = None;
                docker_config::save(&store, cwd, &config)?;
                report.projects_reset += 1;
            }
        }
        // A name pinned meanwhile was caught above; one that was unpinned meanwhile is
        // skipped, so only still-recorded confirmed names are forgotten.
        let pinned = account::pinned_names(&store, account_id)?;
        for name in recorded_names(confirmed) {
            if !pinned.iter().any(|p| p == name) {
                continue;
            }
            store.forget_cloud(&CloudRef::sandbox(name))?;
            // forget_cloud clears the pin best effort; a pin that stays would keep the
            // account "in use" for the sandbox, so make sure.
            account::clear_pin(&store, name)?;
            report.forgotten += 1;
        }
    }
    accounts.remove(account_id)?;
    Ok(RemovalOutcome::Done(report))
}

fn count(n: usize, noun: &str) -> String {
    match (n, noun.ends_with('x')) {
        (1, _) => format!("1 {noun}"),
        (_, true) => format!("{n} {noun}es"),
        _ => format!("{n} {noun}s"),
    }
}

/// What removing the account does, one line each, from what the plan found. Sandboxes whose
/// records are stale (gone from the cloud) are counted with the others in the line that says
/// their records and sessions are removed. `project_label` names a project cwd for display (the
/// desktop shows folder names). One text for the desktop dialog and the web confirmation.
pub fn consequences(
    docker_id: &str,
    plan: &RemovalPlan,
    project_label: &dyn Fn(&str) -> String,
) -> Vec<String> {
    let mut lines = Vec::new();
    if !plan.projects.is_empty() {
        let names: Vec<String> = plan.projects.iter().map(|cwd| project_label(cwd)).collect();
        lines.push(format!(
            "{} will be reset to no Docker account: {}.",
            count(plan.projects.len(), "project"),
            names.join(", ")
        ));
    }
    if !plan.live.is_empty() {
        let names: Vec<&str> = plan.live.iter().map(|s| s.name.as_str()).collect();
        lines.push(format!(
            "{} still exist on the cloud: {}. They keep running and billing under {docker_id} and can no longer be managed from zptah. Delete them first to avoid that.",
            count(plan.live.len(), "sandbox"),
            names.join(", ")
        ));
    }
    if !plan.unchecked.is_empty() {
        lines.push(format!(
            "Could not check the cloud, so these sandboxes may still exist and keep billing under {docker_id}: {}.{}",
            plan.unchecked.join(", "),
            plan.check_error
                .as_deref()
                .map(|e| format!(" ({e})"))
                .unwrap_or_default()
        ));
    }
    let records = plan.live.len() + plan.unchecked.len() + plan.stale.len();
    if records > 0 {
        lines.push(format!(
            "{} and their sessions are removed from zptah.",
            count(records, "sandbox record")
        ));
    }
    lines.push(format!("The stored token of {docker_id} is deleted."));
    lines
}

#[cfg(test)]
mod tests;
