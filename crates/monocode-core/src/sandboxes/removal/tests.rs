use super::*;
use crate::cloud_sessions::docker_config::DockerProjectConfig;
use crate::docker_accounts::test_support::Installed;
use crate::sandboxes::test_support::AccountSbx;
use std::path::Path;

fn store() -> Mutex<Store> {
    Mutex::new(Store::open(Path::new(":memory:")).unwrap())
}

fn done(outcome: RemovalOutcome) -> RemovalReport {
    match outcome {
        RemovalOutcome::Done(report) => report,
        RemovalOutcome::Changed(plan) => panic!("expected the removal to go ahead: {plan:?}"),
    }
}

fn project_using(store: &Mutex<Store>, cwd: &str, account: &str) {
    let config = DockerProjectConfig {
        repo_url: "https://github.com/example/repo.git".into(),
        docker_account: Some(account.into()),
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
            &serde_json::json!({"cwd": format!("/ws/{name}"), "id": name}),
            "/local/project",
            &CloudRef::sandbox(name),
        )
        .unwrap();
}

#[test]
fn the_plan_separates_live_sandboxes_from_stale_records() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    sbx.add("sbx_live1", "box-live", "running", Some(&id));
    record(&store, "box-live", &id);
    record(&store, "box-gone", &id);
    project_using(&store, "/code/app", &id);
    let plan = plan(&store, &sbx, &id).unwrap();
    assert_eq!(plan.projects, ["/code/app"]);
    assert_eq!(plan.live.len(), 1);
    assert_eq!(plan.live[0].name, "box-live");
    assert_eq!(plan.live[0].id, "sbx_live1");
    assert_eq!(plan.stale, ["box-gone"]);
    assert!(plan.unchecked.is_empty() && plan.check_error.is_none());
}

#[test]
fn a_failed_listing_leaves_the_sandboxes_unchecked_not_gone() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    record(&store, "box-a", &id);
    sbx.make_next_ls_fail();
    let plan = plan(&store, &sbx, &id).unwrap();
    assert_eq!(plan.unchecked, ["box-a"]);
    assert!(plan.stale.is_empty() && plan.live.is_empty());
    assert!(plan.check_error.is_some());
}

#[test]
fn an_account_nothing_records_asks_the_cloud_nothing() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    assert_eq!(plan(&store, &sbx, &id).unwrap(), RemovalPlan::default());
    assert!(sbx.calls().is_empty());
}

#[test]
fn apply_resets_projects_drops_records_and_wipes_the_token_but_keeps_live_sandboxes() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let other = installed.add("bob");
    let store = store();
    let sbx = AccountSbx::new();
    sbx.add("sbx_live1", "box-live", "running", Some(&id));
    record(&store, "box-live", &id);
    record(&store, "box-gone", &id);
    record(&store, "box-bob", &other);
    project_using(&store, "/code/app", &id);
    project_using(&store, "/code/other", &other);

    let confirmed = plan(&store, &sbx, &id).unwrap();

    let report = done(apply(&store, &installed.accounts, &sbx, &id, false, &confirmed).unwrap());

    assert!(report.deleted.is_empty());
    assert_eq!(report.forgotten, 2);
    assert_eq!(report.projects_reset, 1);
    // The sandbox keeps running on the cloud.
    assert!(sbx.exists("sbx_live1"));
    assert!(installed.accounts.get(&id).is_err());
    let configs = docker_config::load_all(&store.lock().unwrap()).unwrap();
    assert_eq!(configs["/code/app"].docker_account, None);
    assert_eq!(
        configs["/code/other"].docker_account.as_deref(),
        Some(other.as_str())
    );
    assert!(account::pinned_names(&store.lock().unwrap(), &id)
        .unwrap()
        .is_empty());
    assert_eq!(
        account::pinned_names(&store.lock().unwrap(), &other).unwrap(),
        ["box-bob"]
    );
    let remaining: Vec<String> = store
        .lock()
        .unwrap()
        .remote_projects()
        .unwrap()
        .into_values()
        .filter_map(|p| p.sandbox)
        .collect();
    assert_eq!(remaining, ["box-bob"]);
}

#[test]
fn apply_can_delete_the_live_sandboxes_first() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    sbx.add("sbx_live1", "box-live", "running", Some(&id));
    record(&store, "box-live", &id);
    record(&store, "box-gone", &id);

    let confirmed = plan(&store, &sbx, &id).unwrap();

    let report = done(apply(&store, &installed.accounts, &sbx, &id, true, &confirmed).unwrap());

    assert_eq!(report.deleted, ["box-live"]);
    assert!(!sbx.exists("sbx_live1"));
    assert!(installed.accounts.get(&id).is_err());
}

#[test]
fn deleting_stops_before_any_change_when_the_cloud_cannot_be_listed() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    record(&store, "box-a", &id);
    project_using(&store, "/code/app", &id);
    sbx.make_next_ls_fail();
    let confirmed = plan(&store, &sbx, &id).unwrap();
    sbx.make_next_ls_fail();

    let error = apply(&store, &installed.accounts, &sbx, &id, true, &confirmed).unwrap_err();

    assert!(error.contains("none were deleted"), "{error}");
    assert!(installed.accounts.get(&id).is_ok());
    assert_eq!(
        account::pinned_names(&store.lock().unwrap(), &id).unwrap(),
        ["box-a"]
    );
    assert_eq!(
        docker_config::load_all(&store.lock().unwrap()).unwrap()["/code/app"]
            .docker_account
            .as_deref(),
        Some(id.as_str())
    );
}

#[test]
fn removing_without_deleting_works_when_the_cloud_cannot_be_listed() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    record(&store, "box-a", &id);
    sbx.make_next_ls_fail();
    let confirmed = plan(&store, &sbx, &id).unwrap();
    sbx.make_next_ls_fail();

    done(apply(&store, &installed.accounts, &sbx, &id, false, &confirmed).unwrap());

    assert!(installed.accounts.get(&id).is_err());
    assert!(account::pinned_names(&store.lock().unwrap(), &id)
        .unwrap()
        .is_empty());
}

#[test]
fn a_sandbox_that_appeared_after_the_confirmation_is_neither_deleted_nor_forgotten() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    sbx.add("sbx_live1", "box-live", "running", Some(&id));
    record(&store, "box-live", &id);
    let confirmed = plan(&store, &sbx, &id).unwrap();
    // Another window creates box-b on the same account while the dialog is open.
    sbx.add("sbx_b", "box-b", "running", Some(&id));
    record(&store, "box-b", &id);

    let outcome = apply(&store, &installed.accounts, &sbx, &id, true, &confirmed).unwrap();

    let RemovalOutcome::Changed(fresh) = outcome else {
        panic!("expected to go back to the confirmation");
    };
    assert_eq!(fresh.live.len(), 2);
    assert!(sbx.exists("sbx_live1") && sbx.exists("sbx_b"));
    assert!(installed.accounts.get(&id).is_ok());
    assert_eq!(
        account::pinned_names(&store.lock().unwrap(), &id).unwrap(),
        ["box-b", "box-live"]
    );
}

#[test]
fn a_record_the_listing_omitted_but_that_reappears_is_not_deleted() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    record(&store, "box-a", &id);
    // One listing omitted box-a, so the dialog showed it as a stale record.
    let confirmed = plan(&store, &sbx, &id).unwrap();
    assert_eq!(confirmed.stale, ["box-a"]);
    sbx.add("sbx_a", "box-a", "running", Some(&id));

    let outcome = apply(&store, &installed.accounts, &sbx, &id, true, &confirmed).unwrap();

    assert!(matches!(outcome, RemovalOutcome::Changed(_)));
    assert!(sbx.exists("sbx_a"));
    assert_eq!(
        account::pinned_names(&store.lock().unwrap(), &id).unwrap(),
        ["box-a"]
    );
    assert!(installed.accounts.get(&id).is_ok());
}

#[test]
fn a_record_added_after_the_confirmation_is_not_forgotten_by_a_plain_removal() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let store = store();
    let sbx = AccountSbx::new();
    record(&store, "box-a", &id);
    let confirmed = plan(&store, &sbx, &id).unwrap();
    record(&store, "box-new", &id);

    let outcome = apply(&store, &installed.accounts, &sbx, &id, false, &confirmed).unwrap();

    assert!(matches!(outcome, RemovalOutcome::Changed(_)));
    assert_eq!(
        account::pinned_names(&store.lock().unwrap(), &id)
            .unwrap()
            .len(),
        2
    );
    assert!(installed.accounts.get(&id).is_ok());
}

#[test]
fn a_project_moved_to_another_account_after_the_confirmation_keeps_it() {
    let installed = Installed::new();
    let id = installed.add("alice");
    let other = installed.add("bob");
    let store = store();
    let sbx = AccountSbx::new();
    project_using(&store, "/code/app", &id);
    project_using(&store, "/code/kept", &id);
    let confirmed = plan(&store, &sbx, &id).unwrap();
    assert_eq!(confirmed.projects.len(), 2);
    // The user switches one project to bob while the dialog is open.
    project_using(&store, "/code/app", &other);

    let report = done(apply(&store, &installed.accounts, &sbx, &id, false, &confirmed).unwrap());

    assert_eq!(report.projects_reset, 1);
    let configs = docker_config::load_all(&store.lock().unwrap()).unwrap();
    assert_eq!(
        configs["/code/app"].docker_account.as_deref(),
        Some(other.as_str())
    );
    assert_eq!(configs["/code/kept"].docker_account, None);
}
