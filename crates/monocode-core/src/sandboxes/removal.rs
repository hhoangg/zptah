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

/// True when the cloud listing names sandbox `name` and it is not already deleted.
pub fn is_listed(listed: &[SandboxInfo], name: &str) -> bool {
    find(listed, name).is_some()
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

/// Removes account `account_id`. With `delete_sandboxes` the sandboxes the cloud still lists
/// are deleted first; one that fails to delete stops everything before anything is changed,
/// so the account stays and the user can try again. Then: projects reset, sandbox records
/// dropped, stored token wiped (last, so a failure leaves a state a retry completes).
pub fn apply(
    store: &Mutex<Store>,
    accounts: &DockerAccounts,
    runner: &dyn SbxRunner,
    account_id: &str,
    delete_sandboxes: bool,
) -> Result<RemovalReport, String> {
    let current = plan(store, runner, account_id)?;
    let mut report = RemovalReport::default();
    if delete_sandboxes {
        if current.check_error.is_some() {
            return Err(
                "Could not list the sandboxes of this account, so none were deleted. Try again, or remove the account without deleting them."
                    .into(),
            );
        }
        let bound = as_account(runner, Some(account_id));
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
        for cwd in &current.projects {
            if let Some(mut config) = configs.remove(cwd) {
                config.docker_account = None;
                docker_config::save(&store, cwd, &config)?;
                report.projects_reset += 1;
            }
        }
        for name in account::pinned_names(&store, account_id)? {
            store.forget_cloud(&CloudRef::sandbox(&name))?;
            // forget_cloud clears the pin best effort; a pin that stays would keep the
            // account "in use" for the sandbox, so make sure.
            account::clear_pin(&store, &name)?;
            report.forgotten += 1;
        }
    }
    accounts.remove(account_id)?;
    Ok(report)
}

#[cfg(test)]
mod tests;
