//! `cloudSettings.get`, `cloudSettings.update`, `cloudSettings.removePlan` and
//! `cloudSettings.removeAccount`: the Cloud settings a paired web device may read and change.
//! The rules (the allow-list, no token in or out, the removal plan and its confirmation) are in
//! `monocode_core::mobile::cloud_settings`; this gathers what they judge against, applies the
//! result and audits every call, refusals included.
//!
//! Web devices only. A device limited to some projects cannot change what is global (the kit,
//! Docker accounts) and sees no names of other projects.
use super::*;
use crate::settings::cloud_env::CloudServices;
use monocode_core::{
    codespaces,
    docker_accounts::DockerAccounts,
    mobile::cloud_settings::{self as remote, ProjectRef},
};

fn outcome_text<T>(result: &Result<T, Failure>) -> String {
    match result {
        Ok(_) => "ok".into(),
        Err(failure) => policy::code_of_failure(failure).map_or_else(
            || "error".to_owned(),
            |code| format!("refused: {}", code.as_str()),
        ),
    }
}

/// The names of a call's top-level fields, sorted, for the audit line.
fn field_names(params: &Value) -> String {
    let mut names: Vec<&str> = params
        .as_object()
        .map(|map| map.keys().map(String::as_str).collect())
        .unwrap_or_default();
    names.sort_unstable();
    names.join(",")
}

/// The account a removal call names, when its params parse. Taken before the call runs so a
/// refused removal still says which account was asked about. An id passed `valid_account_id`,
/// so it is never token-shaped.
fn removal_account(method: &str, params: &Value) -> Option<String> {
    match method {
        "cloudSettings.removePlan" => remote::parse_remove_plan(params).ok(),
        "cloudSettings.removeAccount" => {
            remote::parse_remove(params).ok().map(|ask| ask.account_id)
        }
        _ => None,
    }
}

impl Shell {
    pub(super) fn mobile_cloud_settings(&mut self, request: Request, cx: &mut Context<Self>) {
        let device = request.device.clone();
        let method = request.method.clone();
        // The audit line names the fields a call carried, never their values.
        let fields = field_names(&request.params);
        let account = removal_account(&method, &request.params);
        if let Err(failure) = self.cloud_settings_admit(&request) {
            audit::record_cloud_settings_with(
                &device,
                &method,
                &fields,
                account.as_deref(),
                &outcome_text::<()>(&Err(failure.clone())),
            );
            return request.reply(Err(failure));
        }
        let work = match method.as_str() {
            "cloudSettings.get" => Ok(self.cloud_settings_view(&device, cx)),
            "cloudSettings.update" => self.cloud_settings_update(&request, cx),
            "cloudSettings.removePlan" => self.cloud_settings_remove_plan(&request, cx),
            _ => self.cloud_settings_remove(&request, cx),
        };
        let task = match work {
            Ok(task) => task,
            Err(failure) => {
                audit::record_cloud_settings_with(
                    &device,
                    &method,
                    &fields,
                    account.as_deref(),
                    &outcome_text::<()>(&Err(failure.clone())),
                );
                return request.reply(Err(failure));
            }
        };
        cx.spawn(async move |_, _| {
            let result = task.await;
            if method != "cloudSettings.get" {
                audit::record_cloud_settings_with(
                    &device,
                    &method,
                    &fields,
                    account.as_deref(),
                    &outcome_text(&result),
                );
            }
            request.reply(result);
        })
        .detach();
    }

    /// Web devices only, and Control for everything but the read.
    fn cloud_settings_admit(&self, request: &Request) -> Result<(), Failure> {
        let device = &request.device;
        if device.kind != DeviceKind::Web {
            return Err(policy::Code::Unsupported.failure());
        }
        // The host already refuses a read-only device; the app does not rely on it.
        if request.method != "cloudSettings.get" && device.permission != policy::Permission::Control
        {
            return Err(policy::Code::ReadOnly.failure());
        }
        Ok(())
    }

    /// The reply of `cloudSettings.get`, read on a worker: `gh auth status` and the Docker
    /// accounts database are not for the app thread.
    fn cloud_settings_view(
        &self,
        device: &DeviceContext,
        cx: &mut Context<Self>,
    ) -> Task<Result<Value, Failure>> {
        let kit = self.workspace.preferences.cloud_kit.clone();
        let projects: Vec<ProjectRef> = self
            .mobile_projects(cx)
            .into_iter()
            .filter(|cwd| !cwd.starts_with(monocode_core::remote::REMOTE_PATH_PREFIX))
            .map(|cwd| ProjectRef {
                project_id: project_id(&cwd),
                cwd,
            })
            .filter(|project| in_selection(&device.projects, &project.project_id))
            .collect();
        let show_users = device.projects.is_none();
        let store = self.store.clone();
        let gh = CloudServices::get(cx).gh;
        cx.background_executor().spawn(async move {
            let status = codespaces::auth_status(&*gh).ok();
            let store = locked(&store).map_err(Failure::from)?;
            let accounts = DockerAccounts::for_store(&store)
                .and_then(|accounts| accounts.list())
                .unwrap_or_default();
            Ok(remote::view(
                &store,
                &kit,
                status.as_ref(),
                &accounts,
                &projects,
                show_users,
            ))
        })
    }

    fn cloud_settings_update(
        &mut self,
        request: &Request,
        cx: &mut Context<Self>,
    ) -> Result<Task<Result<Value, Failure>>, Failure> {
        let device = &request.device;
        let update = remote::parse_update(&request.params)?;
        // The kit and the Docker accounts are the desktop's, not one project's.
        if (update.copy_claude_setup.is_some() || update.copy_instructions.is_some())
            && device.projects.is_some()
        {
            return Err(not_selected());
        }
        let cwd = match &update.project {
            Some(project) => Some(self.mobile_project_path(&project.project_id, device, cx)?),
            None => None,
        };
        // Everything is checked before anything is written.
        let mut kit = self.workspace.preferences.cloud_kit.clone();
        remote::apply_kit(&mut kit, &update)?;
        if let (Some(change), Some(cwd)) = (&update.project, &cwd) {
            let store = locked(&self.store).map_err(Failure::from)?;
            let accounts = DockerAccounts::for_store(&store)
                .and_then(|accounts| accounts.list())
                .unwrap_or_default();
            remote::apply_project(&store, cwd, &accounts, change)?;
        }
        if kit != self.workspace.preferences.cloud_kit {
            self.workspace.preferences.cloud_kit = kit;
            self.apply_preferences(cx);
            self.persist(cx);
            self.sync_settings(cx);
            cx.notify();
        }
        Ok(self.cloud_settings_view(device, cx))
    }

    fn cloud_settings_remove_plan(
        &mut self,
        request: &Request,
        cx: &mut Context<Self>,
    ) -> Result<Task<Result<Value, Failure>>, Failure> {
        let device = &request.device;
        let account = remote::parse_remove_plan(&request.params)?;
        if device.projects.is_some() {
            return Err(not_selected());
        }
        let (store, runner) = (self.store.clone(), CloudServices::get(cx).sbx);
        let pending = self.mobile.cloud_plans.clone();
        let device_id = device.id.clone();
        Ok(cx.background_executor().spawn(async move {
            let accounts = DockerAccounts::for_store(&*locked(&store).map_err(Failure::from)?)
                .map_err(Failure::from)?;
            remote::remove_plan(&store, &accounts, &*runner, &pending, &device_id, &account)
        }))
    }

    fn cloud_settings_remove(
        &mut self,
        request: &Request,
        cx: &mut Context<Self>,
    ) -> Result<Task<Result<Value, Failure>>, Failure> {
        let device = &request.device;
        let ask = remote::parse_remove(&request.params)?;
        if device.projects.is_some() {
            return Err(not_selected());
        }
        let (store, runner) = (self.store.clone(), CloudServices::get(cx).sbx);
        let pending = self.mobile.cloud_plans.clone();
        let device_id = device.id.clone();
        Ok(cx.background_executor().spawn(async move {
            let accounts = DockerAccounts::for_store(&*locked(&store).map_err(Failure::from)?)
                .map_err(Failure::from)?;
            remote::remove_account(&store, &accounts, &*runner, &pending, &device_id, &ask)
        }))
    }
}
