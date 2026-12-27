//! Explicit reconnect of a Docker sandbox session.
//!
//! A stopped sandbox keeps its disk and memory, but background code must never wake it (any
//! ssh resumes and bills it), so `Connections::request` and `ensure_codespace_with` answer
//! `SANDBOX_NOT_CONNECTED` and stay that way. [`CloudSessions::reconnect_sandbox`] is the one
//! door for an explicit wake: a click on Reconnect, a send typed in the session's own view, or
//! a click on a file link in its transcript (the app reconnects, then reads the file), or a send /
//! `cloud.resume` through the app API (a Mono included, via `CloudApi::wake`). It
//! BLOCKS for minutes, so callers use a worker thread, never the UI thread. Background polling
//! and listings never reach it. The one other ssh is [`CloudSessions::refresh_sandbox_credential`],
//! called when a prompt (any turn, user or automated) is dispatched to the Host of a session
//! whose tunnel answers, so a turn is about to use the running sandbox anyway. It runs ssh only
//! after the read-only listing says Running and no user or in-flight stop is recorded, so it
//! (normally) never resumes a stopped sandbox; the one window left is a stop by TTL or by an
//! outside tool between the listing read and the ssh, which is not recorded anywhere. It is throttled (5 minutes), single-flight, and backs off
//! for a minute after a failure.
//!
//! It never creates a sandbox. It inspects the state first (read-only), then re-runs the
//! idempotent parts of the start flow that a stop or resume can lose, in this order:
//!
//! 1. `devcontainer up` (mode `start`): the container may be stopped or recreated. A plain
//!    sandbox (no devcontainer, [`SandboxMode::Plain`]) has no container: steps 1 and 3 to
//!    the relay are skipped, the Host runs in the outer sandbox and the tunnel goes straight
//!    to it.
//! 2. The Git credential back into the in-memory cache (it dies with a daemon restart),
//!    when the project config names one.
//! 3. The container's git config for the exact repo URL.
//! 4. The Host bootstrap WITH the Claude prelude (stdin only), then the relay (Container
//!    mode only).
//! 5. [`open_project`](super::super::open_project): drops the stale machine, pairs afresh
//!    (a new tunnel), opens the project again.
//!
//! # Crash race
//!
//! The Host bootstrap runs twice: here with the Claude prelude, then again without it when
//! [`open_project`](super::super::open_project) pairs through `Connections` (the same order
//! as a start). The Host tracks the Claude token by hash. If the app dies between the two,
//! the Host keeps the environment of the first run; the next reconnect repeats both, so the
//! state converges. Until then a Host restarted by the second bootstrap may lack the token
//! (Claude asks to sign in). Real-sandbox behaviour of that restart is unverified.
//!
//! A new container has a new Host identity, so the session's history is gone with the old
//! one: that is reported as an error instead of silently rebinding the session.
use super::*;
use crate::cloud_sessions::startup::STILL_STARTING;
use crate::cloud_sessions::CloudBackend;
use crate::cloud_sessions::{CloudState, OpenRequest};

/// How old the last Git credential delivery may be before an already-connected reconnect or a
/// send repeats it. The delivery is a stdin-only `git credential approve` that restarts a dead
/// cache daemon and refreshes the entry: the self-heal for a daemon that died or an entry git
/// erased (a 401 makes git send `erase`).
const CREDENTIAL_REDELIVER_MS: u64 = 5 * 60 * 1000;

/// Setting (per sandbox) that says the git config script ran with the cache timeout. Bump the
/// version when the script's result changes.
const GIT_CONFIG_DONE: &str = "sandbox-git-config-v2";

/// After a failed delivery, the same sandbox is left alone for this long (no ssh, no retry).
const CREDENTIAL_BACKOFF_MS: u64 = 60 * 1000;

/// What [`CloudSessions::redeliver_credential_if_stale`] did.
#[derive(Debug, PartialEq, Eq)]
enum Redelivery {
    /// Nothing ran: no credential, fresh, in flight elsewhere, or backing off.
    Skipped,
    Delivered,
    /// The credential was delivered, but the git config script failed (the text says why).
    GitConfigFailed(String),
}

fn git_config_failure(error: &str) -> String {
    format!("Could not update the sandbox's git config: {error}")
}

fn credential_key(name: &str) -> String {
    format!("sandbox-credential-at:{name}")
}

pub(super) const RECREATED: &str =
    "The sandbox container was recreated, so this session's history is gone. Start a new session.";

/// Why [`CloudSessions::reconnect_sandbox_typed`] failed. The archive flow tells the first two
/// apart from the rest: they do not stop it from saving the files (see
/// `CloudSessions::convert_session`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReconnectError {
    /// The devcontainer was recreated: its Host is new and the session's history stayed in
    /// the old container. The workspace (a bind mount) survived.
    Recreated,
    /// The sandbox state was fine but bringing the container and Host back failed.
    HostUnreachable(String),
    /// Anything else (missing session, deleted or stopping sandbox, cancel, ...).
    Failed(String),
}
impl std::fmt::Display for ReconnectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Recreated => f.write_str(RECREATED),
            Self::HostUnreachable(text) | Self::Failed(text) => f.write_str(text),
        }
    }
}
impl From<String> for ReconnectError {
    fn from(text: String) -> Self {
        Self::Failed(text)
    }
}
impl From<&str> for ReconnectError {
    fn from(text: &str) -> Self {
        Self::Failed(text.to_string())
    }
}

/// Removes the in-flight mark of a reconnect, however the call ends.
struct InFlight<'a> {
    set: &'a Mutex<std::collections::HashSet<String>>,
    name: String,
}
impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        if let Ok(mut set) = self.set.lock() {
            set.remove(&self.name);
        }
    }
}

impl CloudSessions {
    /// Brings the sandbox of cloud session `session_id` back after a stop, a resume or an app
    /// restart. BLOCKS for minutes: call it from a worker thread, never the UI thread. Explicit
    /// callers only (the user, or a Mono / the app API sending a message), see the module docs. `progress` hears human-readable lines (already scrubbed of secrets); setting
    /// `cancel` aborts at the next step.
    pub fn reconnect_sandbox(
        &self,
        session_id: i64,
        progress: &mut dyn FnMut(&str),
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.reconnect_sandbox_typed(session_id, progress, cancel)
            .map_err(|e| e.to_string())?;
        // zptah brought the sandbox back: it is no longer "stopped by the user". The archive
        // flow uses the typed call and leaves the flag alone.
        self.clear_user_stop_of_session(session_id);
        Ok(())
    }

    /// The automatic reconnect after a lost link: connects only a sandbox that is already
    /// running. A stopped one is never resumed (`Err` with
    /// [`super::super::auto_reconnect::NOT_RUNNING`]). BLOCKS.
    pub fn reconnect_sandbox_connect_only(
        &self,
        session_id: i64,
        progress: &mut dyn FnMut(&str),
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let cloud = self
            .store()
            .ok()
            .and_then(|store| store.remote_session(session_id).ok().flatten())
            .and_then(|session| session.project.cloud());
        self.reconnect_sandbox_inner(session_id, progress, cancel, false)
            .map_err(|e| e.to_string())?;
        if let Some(cloud) = cloud {
            self.flush_host_queue(&cloud);
        }
        Ok(())
    }

    /// [`Self::reconnect_sandbox`] with a typed error. Same rules: explicit callers only.
    /// Once the sandbox is connected, the Host updates queued while it was away (archives and
    /// deletes done locally) are sent before anything reads its sessions.
    pub(crate) fn reconnect_sandbox_typed(
        &self,
        session_id: i64,
        progress: &mut dyn FnMut(&str),
        cancel: &AtomicBool,
    ) -> Result<(), ReconnectError> {
        let cloud = self
            .store()
            .ok()
            .and_then(|store| store.remote_session(session_id).ok().flatten())
            .and_then(|session| session.project.cloud());
        self.reconnect_sandbox_inner(session_id, progress, cancel, true)?;
        if let Some(cloud) = cloud {
            self.flush_host_queue(&cloud);
        }
        Ok(())
    }

    /// Sends the queued Host updates of `cloud` (see `store::host_queue`). Best effort: an
    /// instance that is not connected keeps them for the next time, and nothing is woken.
    pub fn flush_host_queue(&self, cloud: &CloudRef) {
        let _ = crate::store::flush_host_queue(&self.store, cloud, &*self.host);
    }

    /// Delivers the Git credential again when `config` has one and the last delivery for
    /// sandbox `name` is older than [`CREDENTIAL_REDELIVER_MS`], then records the time. The
    /// first delivery per sandbox also runs the git config script once, so a sandbox set up
    /// before the cache timeout existed gets the helper rewritten ([`GIT_CONFIG_DONE`]).
    /// [`Redelivery::Skipped`] as well when another delivery for the same sandbox is running
    /// or the last one failed less than [`CREDENTIAL_BACKOFF_MS`] ago. A failed delivery is an
    /// `Err` and starts the back-off. Runs ssh (stdin-only), so callers must have confirmed the
    /// sandbox is running.
    fn redeliver_credential_if_stale(
        &self,
        name: &str,
        target: &SandboxTarget,
        config: &DockerProjectConfig,
        abort: &dyn Fn() -> bool,
        background: bool,
    ) -> Result<Redelivery, String> {
        if config.credential_id.is_none() {
            return Ok(Redelivery::Skipped);
        }
        let _flight = {
            let mut set = self
                .credential_refreshing
                .lock()
                .map_err(|_| "Credential state is unavailable".to_string())?;
            if !set.insert(name.to_string()) {
                return Ok(Redelivery::Skipped);
            }
            InFlight {
                set: &self.credential_refreshing,
                name: name.to_string(),
            }
        };
        let key = credential_key(name);
        let last = self
            .store()
            .ok()
            .and_then(|store| store.setting(&key).ok().flatten())
            .and_then(|text| text.parse::<u64>().ok())
            .unwrap_or(0);
        if self.now().saturating_sub(last) < CREDENTIAL_REDELIVER_MS {
            return Ok(Redelivery::Skipped);
        }
        // Only background callers (the turn-dispatch refresh and the connect-only automatic
        // reconnect) back off and honor a recorded stop. An explicit Reconnect or Mono wake
        // (`resume`) clears the user stop only after it returns, so it always delivers.
        if background {
            if self.credential_backing_off(name) {
                return Ok(Redelivery::Skipped);
            }
            // The sandbox may have been stopped while this call was getting here.
            if self.stop_in_progress(&CloudRef::sandbox(name)) {
                return Ok(Redelivery::Skipped);
            }
        }
        if let Err(error) = self.deliver_git_credential(&target.id, config, abort) {
            self.note_credential_failure(name);
            return Err(error);
        }
        if let Ok(mut map) = self.credential_failed_at.lock() {
            map.remove(name);
        }
        if let Ok(store) = self.store() {
            let _ = store.save_setting(&key, &self.now().to_string());
        }
        match self.ensure_git_config(name, target, config, abort) {
            Ok(()) => Ok(Redelivery::Delivered),
            Err(error) => Ok(Redelivery::GitConfigFailed(error)),
        }
    }

    /// Starts the back-off of `name`: a failed delivery, listing or describe.
    fn note_credential_failure(&self, name: &str) {
        if let Ok(mut map) = self.credential_failed_at.lock() {
            map.insert(name.to_string(), self.now());
        }
    }

    /// Whether the last delivery to `name` failed less than [`CREDENTIAL_BACKOFF_MS`] ago.
    fn credential_backing_off(&self, name: &str) -> bool {
        let failed_at = self
            .credential_failed_at
            .lock()
            .ok()
            .and_then(|map| map.get(name).copied());
        failed_at.is_some_and(|at| self.now().saturating_sub(at) < CREDENTIAL_BACKOFF_MS)
    }

    /// Whether the last delivery to `name` is newer than [`CREDENTIAL_REDELIVER_MS`].
    fn credential_fresh(&self, name: &str) -> bool {
        let last = self
            .store()
            .ok()
            .and_then(|store| store.setting(&credential_key(name)).ok().flatten())
            .and_then(|text| text.parse::<u64>().ok())
            .unwrap_or(0);
        self.now().saturating_sub(last) < CREDENTIAL_REDELIVER_MS
    }

    /// Whether the user (or the auto-stop) stopped sandbox `cloud`, or a stop of it is being
    /// followed in this process. The Stop path sets the user-stopped flag BEFORE it calls the
    /// backend, so this also covers a stop that is still in flight.
    fn stop_in_progress(&self, cloud: &CloudRef) -> bool {
        self.user_stopped(cloud) || self.stop_followed(cloud)
    }

    /// Runs the idempotent git config script in the sandbox once (see [`GIT_CONFIG_DONE`]);
    /// the mark is saved only when it succeeded.
    fn ensure_git_config(
        &self,
        name: &str,
        target: &SandboxTarget,
        config: &DockerProjectConfig,
        abort: &dyn Fn() -> bool,
    ) -> Result<(), String> {
        let key = format!("{GIT_CONFIG_DONE}:{name}");
        let done = self
            .store()
            .ok()
            .and_then(|store| store.setting(&key).ok().flatten())
            .is_some();
        if done {
            return Ok(());
        }
        let deps = self.sandbox_deps()?;
        let config = config.validated()?;
        let script = git_config_script(&config, target)?;
        let remote = target.exec_in_container(&["sh", "-l", "-s"]);
        let out = deps
            .shell
            .run_as(
                config.docker_account.as_deref(),
                &target.id,
                &remote,
                &script,
                &mut |_| {},
                abort,
                SHORT,
            )
            .map_err(|e| Scrub(vec![]).apply(&e))?;
        if !out.success {
            return Err(failure_text(
                &out,
                &Scrub(vec![]),
                "Configuring the environment",
            ));
        }
        if let Ok(store) = self.store() {
            let _ = store.save_setting(&key, "1");
        }
        Ok(())
    }

    /// Puts the Git credential of a Docker sandbox session back into its cache. It runs when a
    /// prompt (any turn, a user's or an automated one) is dispatched to the Host of a session
    /// whose tunnel answers, so a turn is about to use the running sandbox anyway. It never
    /// resumes a stopped sandbox: it returns `Ok(false)` without any ssh when the session is
    /// not a Docker sandbox, no credential is configured, the user stopped the sandbox or a stop
    /// of it is in flight, the read-only listing does not say Running, the machine does not
    /// answer `environment.describe` through its live tunnel, the last delivery is newer than
    /// [`CREDENTIAL_REDELIVER_MS`], another delivery is running, or the last one failed less
    /// than [`CREDENTIAL_BACKOFF_MS`] ago. `Ok(true)` means it delivered. An `Err` is a failed
    /// delivery, or (worded as such) a failed git config update after a delivery. BLOCKS on the
    /// ssh, so use a worker thread.
    pub fn refresh_sandbox_credential(&self, session_id: i64) -> Result<bool, String> {
        let deps = self.sandbox_deps()?;
        let (session, config) = {
            let store = self.store()?;
            let Some(session) = store.remote_session(session_id)? else {
                return Ok(false);
            };
            let config = match &session.project.local_project {
                Some(local) => super::super::docker_config::load(&store, local)?,
                None => None,
            };
            (session, config)
        };
        let Some(cloud) = session
            .project
            .cloud()
            .filter(|c| c.kind == CloudBackendKind::DockerSandbox)
        else {
            return Ok(false);
        };
        let Some(mut config) = config.filter(|c| c.credential_id.is_some()) else {
            return Ok(false);
        };
        let Some(machine) = self.host.machines()?.into_iter().find(|m| {
            m.environment_id == session.project.environment_id
                && m.sandbox.as_ref().is_some_and(|s| s.name == cloud.name)
        }) else {
            return Ok(false);
        };
        let Some(mut target) = machine.sandbox.clone() else {
            return Ok(false);
        };
        // Cheap checks first, so a fresh credential costs no `sbx` call at all (this runs on
        // every turn). The same checks run again inside the delivery, under the single flight.
        if self.credential_fresh(&cloud.name) || self.credential_backing_off(&cloud.name) {
            return Ok(false);
        }
        // The account first: it may run a resolver CLI, which must not sit between the
        // checks below and the ssh.
        target.docker_account = deps
            .backend
            .try_account_of(&cloud.name)?
            .or_else(|| target.docker_account.clone());
        crate::remote::validate_sandbox_target(&target)?;
        config.docker_account = target.docker_account.clone();
        if self.stop_in_progress(&cloud) {
            return Ok(false);
        }
        // Read-only listing: a sandbox that is not Running is left alone.
        // Every refusal from here on starts the back-off too (a failing listing, a sandbox
        // that is not Running, a tunnel that does not answer), so a stale credential does not
        // cost an `sbx` call on every send.
        let Ok(raw) = deps.backend.state(&cloud.name) else {
            self.note_credential_failure(&cloud.name);
            return Ok(false);
        };
        // A deleted state maps to Unavailable, so this covers it.
        if deps.backend.display_state(&raw) != CloudState::Available {
            self.note_credential_failure(&cloud.name);
            return Ok(false);
        }
        if self
            .host
            .request(&machine.id, "environment.describe", serde_json::json!({}))
            .is_err()
        {
            self.note_credential_failure(&cloud.name);
            return Ok(false);
        }
        match self.redeliver_credential_if_stale(&cloud.name, &target, &config, &|| false, true)? {
            Redelivery::Skipped => Ok(false),
            Redelivery::Delivered => Ok(true),
            Redelivery::GitConfigFailed(error) => Err(git_config_failure(&error)),
        }
    }

    fn reconnect_sandbox_inner(
        &self,
        session_id: i64,
        progress: &mut dyn FnMut(&str),
        cancel: &AtomicBool,
        resume: bool,
    ) -> Result<(), ReconnectError> {
        let deps = self.sandbox_deps()?;
        let (session, config) = {
            let store = self.store()?;
            let session = store
                .remote_session(session_id)?
                .ok_or("Session not found")?;
            let config = match &session.project.local_project {
                Some(local) => super::super::docker_config::load(&store, local)?,
                None => None,
            };
            (session, config)
        };
        let cloud = session
            .project
            .cloud()
            .filter(|c| c.kind == CloudBackendKind::DockerSandbox)
            .ok_or("This session does not run in a sandbox.")?;
        if crate::store::is_pending_cloud_environment(&session.project.environment_id) {
            return Err(STILL_STARTING.into());
        }
        require_claude(&session.summary.provider)?;
        let name = cloud.name.clone();
        let _flight = {
            let mut set = self
                .reconnecting
                .lock()
                .map_err(|_| "Reconnect state is unavailable".to_string())?;
            if !set.insert(name.clone()) {
                return Err("This sandbox is already reconnecting.".into());
            }
            InFlight {
                set: &self.reconnecting,
                name: name.clone(),
            }
        };

        // Read-only: decides whether an ssh is worth it.
        let raw = deps.backend.state(&name).map_err(|e| {
            if deps.backend.is_missing_error(&e) {
                SANDBOX_GONE.to_string()
            } else {
                Scrub(vec![]).apply(&e)
            }
        })?;
        if deps.backend.is_deleted_state(&raw) {
            return Err(SANDBOX_GONE.into());
        }
        match deps.backend.display_state(&raw) {
            CloudState::Stopping => {
                return Err("Sandbox is stopping. Try again in a minute.".into());
            }
            CloudState::Unavailable | CloudState::Unknown => {
                return Err(format!(
                    "The sandbox is in state {}. Delete this session and start a new one.",
                    raw.trim()
                )
                .into());
            }
            CloudState::Available => {}
            // Connect-only (the automatic reconnect): a sandbox that is not running is left alone.
            CloudState::Starting | CloudState::Stopped if !resume => {
                return Err(super::super::auto_reconnect::NOT_RUNNING.into());
            }
            CloudState::Starting | CloudState::Stopped => {}
        }
        // An explicit reconnect really goes ahead, so the user is bringing it back on purpose:
        // what was said about its last Stop is history. (A refused or duplicate reconnect
        // leaves it.) The connect-only automatic reconnect is no user action: it leaves the
        // followed stop alone (and the stop re-check of the credential delivery reads it). The
        // cached state is dropped either way, because the connection changes what is shown.
        if resume {
            self.forget_stop(&cloud);
        }
        self.invalidate_ref(&cloud);
        self.forget_workspace_views();

        let machine = self
            .host
            .machines()?
            .into_iter()
            .find(|m| {
                m.environment_id == session.project.environment_id
                    && m.sandbox.as_ref().is_some_and(|s| s.name == name)
            })
            .ok_or("The sandbox connection was removed. Start a new session.")?;
        let mut target = machine
            .sandbox
            .clone()
            .ok_or("The sandbox connection was removed. Start a new session.")?;
        // The account follows the pin (and its Docker ID) when the account was removed and
        // added again; the machine record keeps the id it was paired with. The re-paired
        // target below carries the resolved one, so the ssh and the tunnel use it.
        target.docker_account = deps
            .backend
            .try_account_of(&name)?
            .or_else(|| target.docker_account.clone());
        crate::remote::validate_sandbox_target(&target)?;
        // The project config only supplies the credential and the Claude account; without it
        // the container is still brought back, just without those two.
        let have_config = config.is_some();
        let mut config = config.unwrap_or_default();
        // The Claude account is the sandbox's own: a per-session override pinned at its start
        // survives this reconnect, otherwise the project's current choice applies (so a
        // change in Cloud settings reaches the next reconnect).
        let claude_pin = {
            let store = self.store()?;
            claude_pin::read(&store, &claude_pin::sandbox_key(&name))
        };
        config.claude_account = claude_pin::effective(
            claude_pin.as_ref(),
            have_config.then_some(&config.claude_account),
        );
        if let Some(path) = &target.config {
            config.devcontainer_path = path.clone();
        }
        // The sandbox lives in the Docker account that created it, whatever the project
        // names now: a change of the project's account applies to new sandboxes only. The
        // config is used from here on only to run things in THIS sandbox.
        config.docker_account = target.docker_account.clone();
        // A live tunnel needs the container and the Host left alone (this uses the tunnel
        // only, never ssh). The Git credential cache can lose its entry (daemon died, entry
        // erased), so a delivery older than [`CREDENTIAL_REDELIVER_MS`] is repeated: it is
        // cheap, stdin-only, and the sandbox is running anyway.
        if self
            .host
            .request(&machine.id, "environment.describe", serde_json::json!({}))
            .is_ok()
        {
            progress("The sandbox is already connected");
            let halted = || cancel.load(Ordering::Relaxed);
            match self.redeliver_credential_if_stale(&name, &target, &config, &halted, !resume) {
                Ok(Redelivery::GitConfigFailed(error)) => {
                    progress(&git_config_failure(&error));
                }
                Ok(_) => {}
                Err(error) => {
                    progress(&format!("Could not refresh the Git credential: {error}"));
                }
            }
            return Ok(());
        }
        let auth = self.required_claude_auth(
            &*deps.secrets,
            config.claude_account.as_deref(),
            claude_pin.as_ref().is_some_and(|pin| pin.pinned),
        )?;
        let mut scrub = Scrub(vec![]);
        if let Some(auth) = &auth {
            scrub.0.push(Zeroizing::new(auth.secret().to_string()));
        }
        let repo = git_credentials::normalize_origin(&config.repo_url)
            .map(|(_, _, path)| path)
            .unwrap_or_default();
        let repo_dir = target
            .workspace
            .rsplit('/')
            .next()
            .unwrap_or("repo")
            .to_string();
        let start = SandboxStart {
            request_id: String::new(),
            config: config.clone(),
            sandbox_id: Some(target.id.clone()),
            repo_dir,
            workspace: Some(target.workspace.clone()),
            container: None,
            mode: Some(target.mode),
            relay_port: target.relay_port,
            rebuild: false,
            defer_lifecycle: false,
            claude_pinned: claude_pin.as_ref().is_some_and(|pin| pin.pinned),
        };
        let mut record = fresh_sandbox_record(
            &name,
            session.project.local_project.as_deref().unwrap_or(""),
            &repo,
            "",
            &session.project.cwd,
            start,
            self.now(),
        );
        record.session_id = session_id;
        deps.backend.remember(&name, &target.id);

        let mut tell = |event: StartEvent| {
            if let StartEvent::Log(text) = event {
                progress(text.strip_prefix(PROGRESS_PREFIX).unwrap_or(&text));
            }
        };
        let mut run = Run {
            record: &mut record,
            events: &mut tell,
            cancel,
            deps: deps.clone(),
            scrub,
            detached: true,
        };
        let recreated = std::cell::Cell::new(false);
        let outcome = (|| -> Result<(), Stop> {
            // A plain sandbox has no container: nothing to start or compare.
            if target.mode == SandboxMode::Container {
                self.progress_line(&mut run, "Starting the container");
            }
            self.sandbox_build_step(&mut run)?;
            // A recreated container has a new Host that does not know this session. Say so
            // now, before the paired machine or the project row is touched.
            let (_, container) = self.container_target(&run)?;
            if let Some(container) = &container {
                let remembered = self
                    .store()
                    .ok()
                    .and_then(|store| store.setting(&container_key(&name)).ok().flatten());
                if remembered.is_some_and(|old| old != container.id) {
                    recreated.set(true);
                    return Err(Stop::Failed(RECREATED.into()));
                }
            }
            if have_config && config.credential_id.is_some() {
                self.progress_line(&mut run, "Delivering the Git credential");
                let halted = || cancel.load(Ordering::Relaxed);
                self.deliver_git_credential(&target.id, &config, &halted)?;
                if let Ok(store) = self.store() {
                    let _ = store.save_setting(&credential_key(&name), &self.now().to_string());
                }
            }
            if have_config {
                self.sandbox_configure_step(&mut run)?;
                if config.credential_id.is_some() {
                    if let Ok(store) = self.store() {
                        let _ = store.save_setting(&format!("{GIT_CONFIG_DONE}:{name}"), "1");
                    }
                }
            }
            self.sandbox_connect_step(&mut run, &name, auth.as_ref())?;
            let (_, container) = self.container_target(&run)?;
            let remote_cwd = Self::project_folder(&target, container.as_ref());
            self.progress_line(&mut run, "Reconnecting to the sandbox");
            let display = machine.name.clone();
            let prelude = auth.as_ref().map(ClaudeAuth::prelude);
            let request = OpenRequest {
                local_cwd: session.project.local_project.as_deref().unwrap_or(""),
                cloud: &cloud,
                sandbox: Some(&target),
                display: &display,
                repo: &repo,
                remote_cwd: &remote_cwd,
                auth: auth
                    .as_ref()
                    .zip(prelude.as_deref())
                    .map(|(auth, prelude)| SandboxAuth {
                        prelude: prelude.as_str(),
                        secret: auth.secret(),
                    }),
                // A reconnect never sends the kit or its credentials again (rule D7).
                setup: None,
            };
            deps.backend.remember_target(&target);
            let backend = self.backend(CloudBackendKind::DockerSandbox)?;
            let mut lines: Vec<String> = vec![];
            let result = super::super::open_project(
                &*backend,
                &*self.host,
                &self.store,
                &request,
                cancel,
                &mut |_, _| {},
                &mut |line| lines.push(line.to_string()),
            );
            for line in lines {
                self.progress_line(&mut run, &line);
            }
            let (binding, _) = result.map_err(|e| Stop::from(run.scrub.apply(&e)))?;
            if binding.environment_id != session.project.environment_id {
                // The container was recreated: its Host is a new one and this session's
                // history stayed in the old one.
                recreated.set(true);
                return Err(Stop::Failed(RECREATED.into()));
            }
            Ok(())
        })();
        if outcome.is_ok() {
            if let (Ok(store), Some(container)) = (
                self.store(),
                record
                    .sandbox_start
                    .as_ref()
                    .and_then(|s| s.container.as_ref()),
            ) {
                let _ = store.save_setting(&container_key(&name), &container.id);
            }
        }
        self.invalidate_ref(&cloud);
        self.forget_workspace_views();
        match outcome {
            Ok(()) => Ok(()),
            Err(Stop::Aborted) => Err(START_ABORTED.into()),
            Err(Stop::Failed(_)) if recreated.get() => Err(ReconnectError::Recreated),
            Err(Stop::Failed(error)) => Err(ReconnectError::HostUnreachable(error)),
        }
    }
}
