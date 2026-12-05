//! The sync API of the Contributors page: one function per Tauri sync command
//! (`contributors_read_config` ... `contributors_clear`), with the same
//! arguments and error strings. All of them block (git, disk, SQLite), so the
//! UI calls them on the background executor.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::db::ContributorsDb;
use super::fetch::{self, FetchOutcome, FetchRegistry};
use super::jobs::{self, DbRunner, EventSink, JobManager, LoadResponse, Runner, SyncEvent};
use super::sync::Estimate;
use super::{
    default_gh, first_commit as git_first_commit, list_branches, now_epoch, read_config as config,
    read_git_user, read_mailmap as mailmap, write_config as save_config, ContributorsBranches,
    GitUser,
};

/// The Contributors state of the app: its database and the sync jobs.
///
/// Open it after the shell `Store`: the store creates a new database file with
/// the full schema first, and `ContributorsDb` only adds the `contrib_*`
/// tables to it. Never open it for a read-only store (`--check-data`): it
/// creates tables and starts writing.
pub struct Contributors {
    db: Arc<ContributorsDb>,
    jobs: JobManager,
    fetches: FetchRegistry,
}

impl Contributors {
    /// Opens the Contributors database at `path` (`Store::database_path()`;
    /// `:memory:` gives a private in-memory database). `sink` receives every
    /// sync event and may not block.
    pub fn open(path: &Path, sink: Arc<dyn EventSink>) -> Result<Self, String> {
        let db = Arc::new(ContributorsDb::open(path)?);
        Ok(Self::new(db, sink))
    }

    pub fn new(db: Arc<ContributorsDb>, sink: Arc<dyn EventSink>) -> Self {
        let runner = DbRunner(db.clone());
        Self::with_parts(db, runner, sink)
    }

    pub(super) fn with_parts(
        db: Arc<ContributorsDb>,
        runner: impl Runner + 'static,
        sink: Arc<dyn EventSink>,
    ) -> Self {
        Self {
            db,
            jobs: JobManager::new(Arc::new(runner), sink),
            fetches: FetchRegistry::default(),
        }
    }

    pub fn db(&self) -> &Arc<ContributorsDb> {
        &self.db
    }
}

/// Every cwd a caller gives may start with `~`.
fn cwd_path(cwd: &str) -> PathBuf {
    crate::scm::expand_home(Path::new(cwd))
}

/// `<repo root>/.monoptah/contributors.json`, or `None` when there is none.
pub fn read_config(cwd: &str) -> Result<Option<String>, String> {
    config(&cwd_path(cwd))
}

/// `<repo root>/.mailmap`, or `None` when there is none.
pub fn read_mailmap(cwd: &str) -> Result<Option<String>, String> {
    mailmap(&cwd_path(cwd))
}

pub fn write_config(cwd: &str, content: &str) -> Result<(), String> {
    save_config(&cwd_path(cwd), content)
}

pub fn branches(cwd: &str) -> Result<ContributorsBranches, String> {
    list_branches(&cwd_path(cwd))
}

/// The date (ISO) of the first commit of `branch` (the current one when
/// `None`), or `None` for an empty history.
pub fn first_commit(cwd: &str, branch: Option<&str>) -> Result<Option<String>, String> {
    git_first_commit(&cwd_path(cwd), branch)
}

pub fn git_user(cwd: &str) -> Result<GitUser, String> {
    read_git_user(&cwd_path(cwd))
}

/// A period read from the store. Starts no git or GitHub work beyond listing
/// the period's commit hashes.
pub fn load(
    contributors: &Contributors,
    cwd: &str,
    branch: Option<&str>,
    since: &str,
    until: &str,
) -> Result<LoadResponse, String> {
    jobs::load_response(
        &contributors.db,
        &cwd_path(cwd),
        branch,
        since,
        until,
        now_epoch(),
    )
}

pub fn sync_estimate(
    contributors: &Contributors,
    cwd: &str,
    branch: Option<&str>,
    from: &str,
    to: &str,
) -> Result<Estimate, String> {
    jobs::estimate_response(
        &contributors.db,
        &default_gh(),
        &cwd_path(cwd),
        branch,
        from,
        to,
        now_epoch(),
    )
}

/// Queues a sync. Returns at once; progress comes through the event sink.
/// `mode` is `full`, `github` or `topup` (which needs `old_head`).
pub fn sync_start(
    contributors: &Contributors,
    cwd: &str,
    branch: Option<&str>,
    from: &str,
    to: &str,
    mode: &str,
    old_head: Option<&str>,
) -> Result<(), String> {
    let spec = jobs::prepare_job(&cwd_path(cwd), branch, from, to, mode, old_head)?;
    contributors.jobs.start(spec)
}

/// Brings the remote-tracking ref of `branch` (the default branch when `None`)
/// up to date from `origin`. It is the only call that fetches a branch; loads,
/// estimates and sync jobs never do (a job may still ask the remote for PR
/// heads). `Err` only for a path that is not a repository.
pub fn fetch_origin(
    contributors: &Contributors,
    cwd: &str,
    branch: Option<&str>,
) -> Result<FetchOutcome, String> {
    fetch::fetch_origin(&contributors.fetches, &cwd_path(cwd), branch)
}

/// Stops the running sync of the repository and drops the ones queued behind
/// it, and the fetch of `origin` when one runs.
pub fn sync_cancel(contributors: &Contributors, cwd: &str) -> Result<(), String> {
    let key = jobs::repo_key(&cwd_path(cwd))?;
    contributors.fetches.cancel(&key);
    contributors.jobs.cancel(&key);
    Ok(())
}

/// The last event of every running and queued sync, for a view that was
/// opened after they started.
pub fn sync_status(contributors: &Contributors) -> Vec<SyncEvent> {
    contributors.jobs.status()
}

/// Deletes everything synced for the repository; refused while a sync of it runs.
pub fn clear(contributors: &Contributors, cwd: &str) -> Result<(), String> {
    jobs::clear_repo(&contributors.jobs, &contributors.db, &cwd_path(cwd))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use super::super::jobs::JobState;
    use super::super::sync::{Reporter, SyncOutcome};
    use super::super::tests::{TestRepo, ALICE};
    use super::*;

    const SINCE: &str = "2026-01-01T00:00:00Z";
    const UNTIL: &str = "2026-01-31T23:59:59Z";

    #[derive(Default)]
    struct Recording(Mutex<Vec<SyncEvent>>);

    impl EventSink for Recording {
        fn emit(&self, event: &SyncEvent) {
            self.0.lock().unwrap().push(event.clone());
        }
    }

    impl Recording {
        fn has(&self, state: JobState) -> bool {
            self.0.lock().unwrap().iter().any(|e| e.state == state)
        }
    }

    /// Polls `ready` for up to 10 s.
    fn wait_for(what: &str, ready: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn repo() -> TestRepo {
        let repo = TestRepo::new();
        repo.commit(
            &[("a.txt", "a\n")],
            "one",
            ALICE,
            "2026-01-05T10:00:00+0000",
        );
        repo.commit(
            &[("b.txt", "b\n")],
            "two",
            ALICE,
            "2026-01-06T10:00:00+0000",
        );
        repo
    }

    fn app() -> (Contributors, Arc<Recording>) {
        let sink = Arc::new(Recording::default());
        let db = Arc::new(ContributorsDb::open_in_memory().unwrap());
        let app = Contributors::new(db, sink.clone());
        (app, sink)
    }

    fn cwd(repo: &TestRepo) -> String {
        repo.path().to_string_lossy().into_owned()
    }

    #[test]
    fn an_in_memory_path_opens_one_database_that_reads_see() {
        let repo = repo();
        let cwd = cwd(&repo);
        let sink = Arc::new(Recording::default());
        let app = Contributors::open(Path::new(":memory:"), sink.clone()).unwrap();
        sync_start(&app, &cwd, None, SINCE, UNTIL, "full", None).unwrap();
        wait_for("the sync to finish", || sink.has(JobState::Done));
        wait_for("the worker to leave", || sync_status(&app).is_empty());
        assert!(load(&app, &cwd, None, SINCE, UNTIL).unwrap().covered);
        assert_eq!(
            sync_estimate(&app, &cwd, None, SINCE, UNTIL)
                .unwrap()
                .stored_commits,
            2
        );
    }

    #[test]
    fn config_and_mailmap_round_trip_through_the_repo_root() {
        let repo = repo();
        let cwd = cwd(&repo);
        assert_eq!(read_config(&cwd).unwrap(), None);
        assert_eq!(read_mailmap(&cwd).unwrap(), None);
        write_config(&cwd, "{\"ignore\":[]}").unwrap();
        assert_eq!(
            read_config(&cwd).unwrap().as_deref(),
            Some("{\"ignore\":[]}")
        );
        std::fs::write(repo.path().join(".mailmap"), "A <a@x>\n").unwrap();
        assert_eq!(read_mailmap(&cwd).unwrap().as_deref(), Some("A <a@x>\n"));
        let too_big = "x".repeat(1024 * 1024 + 1);
        assert_eq!(
            write_config(&cwd, &too_big).unwrap_err(),
            "The Contributors config is larger than 1 MB."
        );
    }

    #[test]
    fn git_questions_are_answered_for_the_repo() {
        let repo = repo();
        let cwd = cwd(&repo);
        let listed = branches(&cwd).unwrap();
        assert_eq!(listed.current, "main");
        assert_eq!(listed.branches, ["main"]);
        let first = first_commit(&cwd, None).unwrap().unwrap();
        assert!(first.starts_with("2026-01-05T10:00:00"), "{first}");
        assert!(first_commit(&cwd, Some("main")).unwrap().is_some());
        assert!(git_user(&cwd).is_ok());
    }

    #[test]
    fn a_folder_that_is_not_a_repo_is_an_error_everywhere() {
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().to_string_lossy().into_owned();
        let (app, _) = app();
        assert!(read_config(&cwd).is_err());
        assert!(read_mailmap(&cwd).is_err());
        assert!(write_config(&cwd, "{}").is_err());
        assert!(branches(&cwd).is_err());
        assert!(first_commit(&cwd, None).is_err());
        assert!(git_user(&cwd).is_err());
        assert!(load(&app, &cwd, None, SINCE, UNTIL).is_err());
        assert!(sync_estimate(&app, &cwd, None, SINCE, UNTIL).is_err());
        assert!(sync_start(&app, &cwd, None, SINCE, UNTIL, "full", None).is_err());
        assert!(sync_cancel(&app, &cwd).is_err());
        assert!(clear(&app, &cwd).is_err());
        assert!(sync_status(&app).is_empty());
    }

    #[test]
    fn sync_start_validates_the_request_before_queueing() {
        let repo = repo();
        let cwd = cwd(&repo);
        let (app, sink) = app();
        let start =
            |branch, from, to, mode, head| sync_start(&app, &cwd, branch, from, to, mode, head);
        assert_eq!(
            start(None, SINCE, UNTIL, "weekly", None).unwrap_err(),
            "Unknown sync mode: weekly"
        );
        assert_eq!(
            start(None, SINCE, UNTIL, "topup", None).unwrap_err(),
            "A top-up needs the head the period was synced at."
        );
        assert_eq!(
            start(None, SINCE, UNTIL, "topup", Some("  ")).unwrap_err(),
            "A top-up needs the head the period was synced at."
        );
        assert!(start(None, "not a date", UNTIL, "full", None).is_err());
        assert!(start(None, UNTIL, SINCE, "full", None).is_err());
        assert!(start(Some("no-such-branch"), SINCE, UNTIL, "full", None).is_err());
        assert!(sync_status(&app).is_empty());
        assert!(sink.0.lock().unwrap().is_empty());
    }

    #[test]
    fn a_sync_loads_estimates_and_clears_through_the_facade() {
        let repo = repo();
        let cwd = cwd(&repo);
        let (app, sink) = app();

        let before = load(&app, &cwd, None, SINCE, UNTIL).unwrap();
        assert!(!before.covered);
        assert_eq!(before.missing_commits, 2);
        let estimate = sync_estimate(&app, &cwd, None, SINCE, UNTIL).unwrap();
        assert_eq!((estimate.commits, estimate.stored_commits), (2, 0));

        sync_start(&app, &cwd, None, SINCE, UNTIL, "full", None).unwrap();
        wait_for("the sync to finish", || sink.has(JobState::Done));
        wait_for("the worker to leave", || sync_status(&app).is_empty());
        let events = sink.0.lock().unwrap().clone();
        assert_eq!(events[0].state, JobState::Queued);
        assert_eq!(events[0].root, cwd);
        assert_eq!(events[0].branch, "main");

        let after = load(&app, &cwd, None, SINCE, UNTIL).unwrap();
        assert!(after.covered);
        assert_eq!(after.raw.commits.len(), 2);
        let estimate = sync_estimate(&app, &cwd, None, SINCE, UNTIL).unwrap();
        assert_eq!(estimate.stored_commits, 2);

        clear(&app, &cwd).unwrap();
        let cleared = load(&app, &cwd, None, SINCE, UNTIL).unwrap();
        assert!(!cleared.covered);
        assert_eq!(cleared.missing_commits, 2);
    }

    #[test]
    fn clear_is_refused_while_a_sync_runs_and_cancel_ends_it() {
        let repo = repo();
        let cwd = cwd(&repo);
        let sink = Arc::new(Recording::default());
        let db = Arc::new(ContributorsDb::open_in_memory().unwrap());
        let until_cancelled = |_: &jobs::JobSpec, reporter: &dyn Reporter| {
            while !reporter.cancelled() {
                std::thread::sleep(Duration::from_millis(2));
            }
            Ok(SyncOutcome {
                cancelled: true,
                gh_state: "complete".to_string(),
                gh_note: None,
            })
        };
        let app = Contributors::with_parts(db, until_cancelled, sink.clone());

        sync_start(&app, &cwd, None, SINCE, UNTIL, "full", None).unwrap();
        wait_for("the job to run", || sink.has(JobState::Running));
        assert_eq!(sync_status(&app).len(), 1);
        assert_eq!(
            clear(&app, &cwd).unwrap_err(),
            "A sync of this repository is running. Cancel it first."
        );

        sync_cancel(&app, &cwd).unwrap();
        wait_for("the job to be cancelled", || sink.has(JobState::Cancelled));
        wait_for("clear to be allowed", || clear(&app, &cwd).is_ok());
    }
}
