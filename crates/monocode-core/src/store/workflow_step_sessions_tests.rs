use super::*;

fn mark(run: &str) -> WorkflowStepMark {
    WorkflowStepMark {
        workflow_id: "w1".into(),
        run_id: run.into(),
        node_id: "n1".into(),
    }
}

#[test]
fn marks_survive_a_reopen_and_keep_the_first_mark() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("monocode.db");
    let store = Store::open_monocode(&path).unwrap();
    assert!(store.workflow_step_sessions().unwrap().is_empty());
    store.mark_workflow_step_session("7", &mark("r1")).unwrap();
    store.mark_workflow_step_session("7", &mark("r2")).unwrap();
    drop(store);
    let store = Store::open_monocode(&path).unwrap();
    let marks = store.workflow_step_sessions().unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks["7"], mark("r1"));
}

#[test]
fn opening_a_legacy_database_never_creates_the_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.db");
    let store = Store::open(&path).unwrap();
    assert!(store.workflow_step_sessions().unwrap().is_empty());
    let conn = rusqlite::Connection::open(&path).unwrap();
    let exists = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE name = 'workflow_step_sessions'",
            [],
            |_| Ok(()),
        )
        .is_ok();
    assert!(!exists);
}

fn cloud_session(store: &Store) -> i64 {
    let cloud = crate::cloud_sessions::CloudRef::sandbox("sbx-1");
    let project =
        crate::store::pending_cloud_project("/Users/me/widgets", &cloud, "/workspaces/widgets");
    store
        .create_pending_cloud_session("claude", project)
        .unwrap()
        .id
}

#[test]
fn a_cloud_steps_remote_id_resolves_before_and_after_the_host_gives_it_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let store = open_shared(&dir);
    let local = cloud_session(&store);
    assert!(local < 0);
    // The id the run file and the mark hold while the start is going.
    let early = store.persisted_session_id(local).unwrap();
    assert!(early.starts_with("remote:"), "{early}");
    store
        .mark_workflow_step_session(&early, &mark("r1"))
        .unwrap();
    assert_eq!(store.resolve_workflow_session_id(&early), Some(local));
    // The host names the session: its persisted id changes, and the early one still resolves.
    let mut remote = store.remote_session(local).unwrap().unwrap();
    remote.session_id = Some("host-9".into());
    store.save_remote_session(&remote).unwrap();
    let later = store.persisted_session_id(local).unwrap();
    assert_ne!(later, early);
    assert_eq!(store.resolve_workflow_session_id(&later), Some(local));
    assert_eq!(store.resolve_workflow_session_id(&early), Some(local));
    // A mark read back at startup resolves to the same session.
    let marks = store.workflow_step_sessions().unwrap();
    let resolved: Vec<_> = marks
        .keys()
        .filter_map(|id| store.resolve_workflow_session_id(id))
        .collect();
    assert_eq!(resolved, vec![local]);
    assert_eq!(store.resolve_workflow_session_id("remote:gone:-1"), None);
}

fn open_shared(dir: &tempfile::TempDir) -> Store {
    Store::open_monocode(&dir.path().join("monocode.db")).unwrap()
}
