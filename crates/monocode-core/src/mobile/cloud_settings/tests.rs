use super::*;
use crate::cloud_sessions::docker_config::DockerProjectConfig;
use crate::docker_accounts::test_support::Installed;
use crate::mobile::policy::{self, Access};
use crate::sandboxes::test_support::AccountSbx;
use std::path::Path;

fn store() -> Mutex<Store> {
    Mutex::new(Store::open(Path::new(":memory:")).unwrap())
}

fn code(failure: &Failure) -> Option<Code> {
    policy::code_of_failure(failure)
}

/// A value shaped like a Docker token, built so the source holds no realistic token.
fn fake_pat() -> String {
    concat!("dckr_pat_", "exampleTokenValue1234567890").into()
}

fn save_sandbox(store: &Mutex<Store>, cwd: &str, account: Option<&str>) {
    let config = DockerProjectConfig {
        repo_url: "https://github.com/example/repo.git".into(),
        docker_account: account.map(Into::into),
        ..DockerProjectConfig::default()
    };
    docker_config::save(&store.lock().unwrap(), cwd, &config).unwrap();
}

fn record(store: &Mutex<Store>, name: &str, account: &str) {
    let store = store.lock().unwrap();
    account::pin(&store, name, Some(account)).unwrap();
    store
        .remember_cloud_ref_project(
            "env",
            &json!({"cwd": format!("/ws/{name}"), "id": name}),
            "/local/project",
            &crate::cloud_sessions::backend::CloudRef::sandbox(name),
        )
        .unwrap();
}

// ------------------------------------------------------------------------- the allow-list

#[test]
fn an_update_may_set_the_kit_and_a_projects_cloud_settings() {
    let update = parse_update(&json!({
        "copyClaudeSetup": true,
        "copyInstructions": false,
        "acknowledgeNotice": true,
        "projectId": "p1",
        "defaultBackend": "sandbox",
        "dockerAccount": "acc-1",
        "codespace": {
            "baseRef": "main",
            "devcontainerPath": ".devcontainer/devcontainer.json",
            "machine": null,
            "idleTimeoutMinutes": 60,
        },
    }))
    .unwrap();
    assert_eq!(update.copy_claude_setup, Some(true));
    assert_eq!(update.copy_instructions, Some(false));
    let project = update.project.unwrap();
    assert_eq!(project.default_backend, Some(DefaultBackend::Sandbox));
    assert_eq!(project.docker_account, Some(Some("acc-1".into())));
    assert_eq!(project.codespace.machine, Some(None));
    assert_eq!(project.codespace.idle_timeout_minutes, Some(60));
    // null clears the account.
    let cleared = parse_update(&json!({"projectId": "p1", "dockerAccount": null})).unwrap();
    assert_eq!(cleared.project.unwrap().docker_account, Some(None));
}

#[test]
fn every_field_that_could_carry_or_widen_access_is_forbidden() {
    for key in [
        "token",
        "pat",
        "dockerToken",
        "accessToken",
        "personalAccessToken",
        "password",
        "secret",
        "dockerId",
        "addAccount",
        "replaceToken",
        "githubToken",
        "ghToken",
        "credentialId",
        "repoUrl",
        "claudeAccount",
        "environment",
        "cpus",
        "memory",
        "authorization",
        "selection",
        "runtimeMode",
    ] {
        let mut params = json!({"copyInstructions": true});
        params[key] = json!("x");
        let refused = parse_update(&params).unwrap_err();
        assert_eq!(code(&refused), Some(Code::Forbidden), "{key}");
    }
    for key in [
        "token",
        "claudeAccount",
        "repoUrl",
        "environment",
        "machineToken",
    ] {
        let mut codespace = json!({"baseRef": "main"});
        codespace[key] = json!("x");
        let refused = parse_update(&json!({"projectId": "p", "codespace": codespace})).unwrap_err();
        assert_eq!(code(&refused), Some(Code::Forbidden), "codespace.{key}");
    }
}

#[test]
fn a_value_that_looks_like_a_token_is_refused_even_in_an_allowed_field() {
    let pat = fake_pat();
    let ghp = concat!("ghp_", "exampleExampleExample1234567890");
    for params in [
        json!({"projectId": "p", "codespace": {"baseRef": pat}}),
        json!({"projectId": "p", "codespace": {"devcontainerPath": ghp}}),
        json!({"projectId": "p", "codespace": {"machine": ghp}}),
        json!({"projectId": "p", "dockerAccount": pat}),
        json!({"projectId": pat, "defaultBackend": "sandbox"}),
    ] {
        let refused = parse_update(&params).unwrap_err();
        assert!(
            code(&refused) == Some(Code::Forbidden) || refused.error == "Invalid mobile parameters",
            "{params}: {refused:?}"
        );
        assert!(!refused.error.contains("dckr_pat_") && !refused.error.contains("ghp_"));
    }
    let leaked = parse_update(&json!({"projectId": "p", "codespace": {"baseRef": pat}}));
    assert_eq!(code(&leaked.unwrap_err()), Some(Code::Forbidden));
}

#[test]
fn malformed_updates_are_invalid_not_partly_applied() {
    for params in [
        json!(null),
        json!([]),
        json!({}),
        json!({"copyClaudeSetup": "yes"}),
        json!({"copyInstructions": 1}),
        json!({"projectId": "p"}),
        json!({"defaultBackend": "sandbox"}),
        json!({"projectId": "p", "defaultBackend": "cloud"}),
        json!({"projectId": "p", "dockerAccount": 7}),
        json!({"projectId": "p", "dockerAccount": "has space"}),
        json!({"projectId": "p", "codespace": {}}),
        json!({"projectId": "p", "codespace": {"idleTimeoutMinutes": "30"}}),
        json!({"projectId": "p", "codespace": {"idleTimeoutMinutes": -1}}),
        json!({"projectId": "p", "codespace": {"baseRef": "a\nb"}}),
        json!({"acknowledgeNotice": true}),
        json!({"copyClaudeSetup": false, "acknowledgeNotice": true}),
    ] {
        let refused = parse_update(&params).unwrap_err();
        assert_eq!(refused.error, "Invalid mobile parameters", "{params}");
    }
}

#[test]
fn removal_calls_take_only_their_own_fields() {
    assert_eq!(
        parse_remove_plan(&json!({"accountId": "acc-1"})).unwrap(),
        "acc-1"
    );
    for params in [
        json!({"accountId": "acc-1", "token": "x"}),
        json!({"accountId": "acc-1", "deleteSandboxes": true}),
    ] {
        assert_eq!(
            code(&parse_remove_plan(&params).unwrap_err()),
            Some(Code::Forbidden)
        );
    }
    assert!(parse_remove_plan(&json!({})).is_err());
    let ask =
        parse_remove(&json!({"accountId": "a1", "planId": "plan-1", "deleteSandboxes": false}))
            .unwrap();
    assert_eq!(
        ask,
        RemoveAsk {
            account_id: "a1".into(),
            plan_id: "plan-1".into(),
            delete_sandboxes: false
        }
    );
    // The delete choice must be explicit, and nothing else may ride along.
    assert!(parse_remove(&json!({"accountId": "a1", "planId": "plan-1"})).is_err());
    let extra = json!({"accountId": "a1", "planId": "p", "deleteSandboxes": true, "pat": "x"});
    assert_eq!(
        code(&parse_remove(&extra).unwrap_err()),
        Some(Code::Forbidden)
    );
}

#[test]
fn only_a_control_device_may_change_cloud_settings() {
    assert_eq!(
        policy::classify("cloudSettings.get", &json!({})),
        Some(Access::Read)
    );
    for method in [
        "cloudSettings.update",
        "cloudSettings.removePlan",
        "cloudSettings.removeAccount",
    ] {
        assert_eq!(
            policy::classify(method, &json!({})),
            Some(Access::Control),
            "{method}"
        );
    }
    for method in METHODS {
        assert!(
            super::super::host::APP_METHODS.contains(&method),
            "{method}"
        );
    }
}

// ------------------------------------------------------------------------- the kit

#[test]
fn turning_the_kit_on_needs_the_notice_accepted() {
    let mut prefs = CloudKitPrefs::default();
    let on = parse_update(&json!({"copyClaudeSetup": true})).unwrap();
    let refused = apply_kit(&mut prefs, &on).unwrap_err();
    assert!(refused.error.contains("accept the notice"));
    assert!(!prefs.enabled && !prefs.notice_acknowledged);

    let accepted =
        parse_update(&json!({"copyClaudeSetup": true, "acknowledgeNotice": true})).unwrap();
    apply_kit(&mut prefs, &accepted).unwrap();
    assert!(prefs.enabled && prefs.notice_acknowledged);

    // Once accepted, later switches need no notice.
    let off = parse_update(&json!({"copyClaudeSetup": false, "copyInstructions": false})).unwrap();
    apply_kit(&mut prefs, &off).unwrap();
    assert!(!prefs.enabled && !prefs.instructions && prefs.notice_acknowledged);
    apply_kit(&mut prefs, &on).unwrap();
    assert!(prefs.enabled);
}

#[test]
fn a_refused_kit_change_leaves_the_instructions_switch_alone() {
    let mut prefs = CloudKitPrefs::default();
    let update =
        parse_update(&json!({"copyClaudeSetup": true, "copyInstructions": false})).unwrap();
    assert!(apply_kit(&mut prefs, &update).is_err());
    assert!(prefs.instructions);
}

// ------------------------------------------------------------------------- reading

fn project(cwd: &str) -> ProjectRef {
    ProjectRef {
        project_id: format!("id-{}", folder_name(cwd)),
        cwd: cwd.into(),
    }
}

#[test]
fn the_view_names_accounts_and_projects_but_holds_no_token() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    save_sandbox(&store, "/code/app", Some(&id));
    record(&store, "box-1", &id);
    let accounts = installed.accounts.list().unwrap();
    let gh = AuthStatus {
        logged_in: true,
        user: Some("octo".into()),
        scopes: vec!["codespace".into(), "repo".into()],
        has_codespace_scope: true,
    };
    let guard = store.lock().unwrap();
    let view = view(
        &guard,
        &CloudKitPrefs::default(),
        Some(&gh),
        &accounts,
        &[project("/code/app"), project("/code/other")],
        true,
    );
    assert_eq!(view["scoped"], false);
    let shown = view.to_string();
    for secret in [
        &fake_pat()[..],
        "dckr_pat_",
        "eyJ",
        "ghp_",
        "scopes",
        "repoUrl",
        "github.com/example",
    ] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
    }
    assert_eq!(view["dockerAccounts"][0]["dockerId"], "alice");
    assert_eq!(view["dockerAccounts"][0]["status"], "valid");
    assert_eq!(
        view["dockerAccounts"][0]["usedBy"],
        json!(["app", "sandbox box-1"])
    );
    assert_eq!(
        view["github"],
        json!({"signedIn": true, "user": "octo", "codespaceScope": true})
    );
    assert_eq!(view["projects"][0]["dockerAccount"], id);
    assert_eq!(view["projects"][0]["sandboxConfigured"], true);
    assert_eq!(view["projects"][0]["defaultBackend"], "sandbox");
    assert_eq!(view["projects"][1]["sandboxConfigured"], false);
    assert_eq!(view["projects"][1]["defaultBackend"], "codespace");
    assert_eq!(view["projects"][1]["codespace"]["idleTimeoutMinutes"], 30);
    assert_eq!(view["copyClaudeSetup"]["notice"], kit_prefs::NOTICE);
    assert_eq!(view["codespaceIdleMinutes"], json!({"min": 5, "max": 240}));
    // Only the fields of the contract, nothing else rides along.
    let mut keys: Vec<&str> = view
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "codespaceIdleMinutes",
            "copyClaudeSetup",
            "dockerAccounts",
            "github",
            "projects",
            "scoped"
        ]
    );
    let account_keys: Vec<&str> = view["dockerAccounts"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for key in account_keys {
        assert!([
            "id",
            "dockerId",
            "status",
            "statusLabel",
            "expiresAt",
            "usedBy"
        ]
        .contains(&key));
    }
}

#[test]
fn a_device_limited_to_some_projects_does_not_learn_who_uses_an_account() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    save_sandbox(&store, "/code/secret-project", Some(&id));
    record(&store, "box-1", &id);
    let accounts = installed.accounts.list().unwrap();
    let guard = store.lock().unwrap();
    let view = view(
        &guard,
        &CloudKitPrefs::default(),
        None,
        &accounts,
        &[],
        false,
    );
    assert_eq!(view["dockerAccounts"][0]["usedBy"], json!([]));
    assert_eq!(
        view["scoped"], true,
        "the web app must know to hide the global controls"
    );
    assert!(!view.to_string().contains("secret-project"));
    assert_eq!(view["github"]["signedIn"], false);
}

// ------------------------------------------------------------------------- applying

fn accounts_of(installed: &Installed) -> Vec<DockerAccountSummary> {
    installed.accounts.list().unwrap()
}

#[test]
fn a_project_picks_a_saved_docker_account_and_changes_its_codespace_settings() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    save_sandbox(&store, "/code/app", None);
    let change = parse_update(&json!({
        "projectId": "p",
        "defaultBackend": "sandbox",
        "dockerAccount": id,
        "codespace": {"machine": "standardLinux32gb", "idleTimeoutMinutes": 90, "baseRef": "dev"},
    }))
    .unwrap()
    .project
    .unwrap();
    apply_project(
        &store.lock().unwrap(),
        "/code/app",
        &accounts_of(&installed),
        &change,
    )
    .unwrap();
    let saved = project_cloud::load(&store.lock().unwrap(), "/code/app").unwrap();
    assert_eq!(
        saved.sandbox.unwrap().docker_account.as_deref(),
        Some(id.as_str())
    );
    assert_eq!(saved.default_backend, Some(DefaultBackend::Sandbox));
    assert_eq!(
        saved.codespace.machine.as_deref(),
        Some("standardLinux32gb")
    );
    assert_eq!(saved.codespace.idle_timeout_minutes, 90);
    assert_eq!(saved.codespace.base_ref, "dev");
}

#[test]
fn an_unknown_account_or_a_project_without_sandbox_settings_is_refused() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let pick = |account: Option<String>| {
        parse_update(&json!({"projectId": "p", "dockerAccount": account}))
            .unwrap()
            .project
            .unwrap()
    };
    // No sandbox settings saved: nothing to point at an account.
    let refused = apply_project(
        &store.lock().unwrap(),
        "/code/none",
        &accounts_of(&installed),
        &pick(Some(id.clone())),
    )
    .unwrap_err();
    assert!(refused.error.contains("no Docker Sandbox settings"));
    assert!(docker_config::load(&store.lock().unwrap(), "/code/none")
        .unwrap()
        .is_none());
    // An account that is not saved.
    save_sandbox(&store, "/code/app", None);
    let refused = apply_project(
        &store.lock().unwrap(),
        "/code/app",
        &accounts_of(&installed),
        &pick(Some("not-an-account".into())),
    )
    .unwrap_err();
    assert!(refused.error.contains("no longer exists"));
    let saved = docker_config::load(&store.lock().unwrap(), "/code/app")
        .unwrap()
        .unwrap();
    assert_eq!(saved.docker_account, None);
}

#[test]
fn a_bad_codespace_value_changes_nothing() {
    let installed = Installed::new();
    let store = store();
    save_sandbox(&store, "/code/app", None);
    let change = parse_update(&json!({
        "projectId": "p",
        "defaultBackend": "sandbox",
        "codespace": {"idleTimeoutMinutes": 1, "baseRef": "dev"},
    }))
    .unwrap()
    .project
    .unwrap();
    assert!(apply_project(
        &store.lock().unwrap(),
        "/code/app",
        &accounts_of(&installed),
        &change
    )
    .is_err());
    let saved = project_cloud::load(&store.lock().unwrap(), "/code/app").unwrap();
    assert_eq!(saved.default_backend, None);
    assert_eq!(saved.codespace.base_ref, "");
}

// ------------------------------------------------------------------------- removal

fn pending() -> Mutex<PendingPlans> {
    Mutex::new(PendingPlans::default())
}

#[test]
fn removal_plans_then_applies_the_plan_the_device_saw() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    sbx.add("sbx_live1", "box-live", "running", Some(&id));
    record(&store, "box-live", &id);
    save_sandbox(&store, "/code/app", Some(&id));
    let pending = pending();

    let plan = remove_plan(&store, &installed.accounts, &sbx, &pending, "dev-1", &id).unwrap();
    assert_eq!(plan["dockerId"], "alice");
    assert_eq!(plan["projects"], json!(["app"]));
    assert_eq!(
        plan["live"],
        json!([{"name": "box-live", "state": "running"}])
    );
    let lines = plan["lines"].as_array().unwrap();
    assert!(lines
        .iter()
        .any(|l| l.as_str().unwrap().contains("still exist on the cloud")));
    assert!(lines
        .last()
        .unwrap()
        .as_str()
        .unwrap()
        .contains("stored token of alice is deleted"));
    // Nothing of the cloud's ids, paths or tokens reaches the device.
    let shown = plan.to_string();
    assert!(
        !shown.contains("sbx_live1") && !shown.contains("/code/app") && !shown.contains("dckr_")
    );

    let ask = RemoveAsk {
        account_id: id.clone(),
        plan_id: plan["planId"].as_str().unwrap().into(),
        delete_sandboxes: false,
    };
    let done = remove_account(&store, &installed.accounts, &sbx, &pending, "dev-1", &ask).unwrap();
    assert_eq!(done["outcome"], "done");
    assert_eq!(done["projectsReset"], 1);
    assert_eq!(done["forgotten"], 1);
    assert!(sbx.exists("sbx_live1"));
    assert!(installed.accounts.get(&id).is_err());
    // The plan is spent.
    assert!(remove_account(&store, &installed.accounts, &sbx, &pending, "dev-1", &ask).is_err());
}

#[test]
fn removal_can_delete_the_live_sandboxes_when_the_device_asks() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    sbx.add("sbx_live1", "box-live", "running", Some(&id));
    record(&store, "box-live", &id);
    let pending = pending();
    let plan = remove_plan(&store, &installed.accounts, &sbx, &pending, "dev-1", &id).unwrap();
    let ask = RemoveAsk {
        account_id: id.clone(),
        plan_id: plan["planId"].as_str().unwrap().into(),
        delete_sandboxes: true,
    };
    let done = remove_account(&store, &installed.accounts, &sbx, &pending, "dev-1", &ask).unwrap();
    assert_eq!(done["deleted"], json!(["box-live"]));
    assert!(!sbx.exists("sbx_live1"));
}

#[test]
fn a_removal_needs_a_plan_this_device_was_shown() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    let pending = pending();
    let ask = |plan_id: &str| RemoveAsk {
        account_id: id.clone(),
        plan_id: plan_id.into(),
        delete_sandboxes: true,
    };
    // No plan at all, and a made-up id.
    for plan_id in ["", "plan-1", "plan-999"] {
        let refused = remove_account(
            &store,
            &installed.accounts,
            &sbx,
            &pending,
            "dev-1",
            &ask(plan_id),
        )
        .unwrap_err();
        assert!(refused.error.contains("Plan again"), "{plan_id}");
    }
    let plan = remove_plan(&store, &installed.accounts, &sbx, &pending, "dev-1", &id).unwrap();
    let plan_id = plan["planId"].as_str().unwrap().to_owned();
    // Another device cannot confirm it.
    assert!(remove_account(
        &store,
        &installed.accounts,
        &sbx,
        &pending,
        "dev-2",
        &ask(&plan_id)
    )
    .is_err());
    assert!(installed.accounts.get(&id).is_ok());
    // A newer plan replaces the older one.
    let newer = remove_plan(&store, &installed.accounts, &sbx, &pending, "dev-1", &id).unwrap();
    assert_ne!(newer["planId"], plan["planId"]);
    assert!(remove_account(
        &store,
        &installed.accounts,
        &sbx,
        &pending,
        "dev-1",
        &ask(&plan_id)
    )
    .is_err());
    assert!(installed.accounts.get(&id).is_ok());
}

#[test]
fn something_new_since_the_plan_asks_again_and_changes_nothing() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    let pending = pending();
    let plan = remove_plan(&store, &installed.accounts, &sbx, &pending, "dev-1", &id).unwrap();
    // A project starts using the account after the device saw the plan.
    save_sandbox(&store, "/code/new", Some(&id));
    let ask = RemoveAsk {
        account_id: id.clone(),
        plan_id: plan["planId"].as_str().unwrap().into(),
        delete_sandboxes: false,
    };
    let again = remove_account(&store, &installed.accounts, &sbx, &pending, "dev-1", &ask).unwrap();
    assert_eq!(again["outcome"], "changed");
    assert_eq!(again["plan"]["projects"], json!(["new"]));
    assert!(installed.accounts.get(&id).is_ok());
    let config = docker_config::load(&store.lock().unwrap(), "/code/new")
        .unwrap()
        .unwrap();
    assert_eq!(config.docker_account.as_deref(), Some(id.as_str()));
    // Confirming the new plan goes through.
    let ask = RemoveAsk {
        plan_id: again["plan"]["planId"].as_str().unwrap().into(),
        ..ask
    };
    let done = remove_account(&store, &installed.accounts, &sbx, &pending, "dev-1", &ask).unwrap();
    assert_eq!(done["outcome"], "done");
    assert!(installed.accounts.get(&id).is_err());
}

#[test]
fn an_unknown_account_cannot_be_planned() {
    let installed = Installed::new();
    let store = store();
    let sbx = AccountSbx::new();
    let refused = remove_plan(
        &store,
        &installed.accounts,
        &sbx,
        &pending(),
        "dev-1",
        "nope",
    )
    .unwrap_err();
    assert!(refused.error.contains("no longer exists"));
    assert!(sbx.calls().is_empty());
}
