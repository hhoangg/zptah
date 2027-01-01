//! Keeping Ardia answering, so one hung or half-dead Ardia never blocks a Mono for hours:
//!
//! * a short health ping before browser calls ([`HEALTH_TIMEOUT`], when Ardia was not seen
//!   answering in the last [`PING_AFTER`]);
//! * a restart (graceful quit, a forced one when that does not end it, then the usual background
//!   launch) when Ardia is hung or its browse daemon stays unreachable;
//! * a status callers read ([`status`]) and a notice for the user when Ardia stays down
//!   ([`take_down_notices`], plus a web push);
//! * the cleanup of tabs whose session ended or went unused ([`Controller::sweep_stale_sessions`]);
//! * a restart while idle after Ardia updated itself on disk ([`Controller::update_tick`]).
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// How long the health ping waits for `hello`.
pub const HEALTH_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the second ping waits before a missed first one counts as a hang: a machine under
/// load or just waking from sleep gets the old 15 s to answer.
pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(15);
/// A call pings Ardia first when it was not seen answering for this long.
pub const PING_AFTER: Duration = Duration::from_secs(30);
/// The wall-clock limit of one browser tool call: the longest approval wait plus the work budget,
/// with a margin, so a call always ends before the harness gives up on it, whatever it waits for.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(
    crate::mono::browser::gate::APPROVAL_TIMEOUT.as_secs()
        + crate::mono::browser::gate::WORK_BUDGET.as_secs()
        + 30,
);
/// Read tools need no approval card for most of their work: their limit is shorter.
pub const READ_CALL_TIMEOUT: Duration =
    Duration::from_secs(crate::mono::browser::gate::APPROVAL_TIMEOUT.as_secs() + 3 * 60);
/// A session with no browser call for this long (and no turn running) has its tabs closed.
pub const STALE_SESSION_MINUTES: u64 = 60;
/// A second automatic restart within this time counts Ardia as down instead.
pub(super) const RESTART_COOLDOWN_MS: u64 = 60_000;
/// While Ardia is down, automatic restarts wait this long between tries (the user's Restart Ardia
/// does not wait), so a Mono that keeps calling does not kill and relaunch it every minute.
pub(super) const DOWN_RESTART_COOLDOWN_MS: u64 = 10 * 60_000;
/// How long the browser must be unused before an update restart.
pub(super) const UPDATE_IDLE_MS: u64 = 2 * 60_000;

/// Whether Ardia answers, for the callers that can choose another path (the Slack send path).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    /// Not checked yet in this run.
    Unknown,
    Up,
    /// zptah is restarting it right now.
    Restarting,
    /// It did not come back after a restart (or could not be started).
    Down {
        since_ms: u64,
        why: String,
    },
}
impl Health {
    pub fn is_down(&self) -> bool {
        matches!(self, Self::Down { .. })
    }
}

/// An outage to tell the user about on the desktop (once per outage).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DownNotice {
    pub why: String,
    /// The Mono that used the browser last.
    pub mono_id: Option<String>,
    /// The app session of its last browser call (the desktop notice follows that project's mute
    /// and category rules). `None`: not known.
    pub session_id: Option<i64>,
}

/// The title and body of the notice (desktop and web push).
pub const DOWN_TITLE: &str = "Ardia not responding";
pub fn down_body(why: &str) -> String {
    format!("{why} Browser tools stop until it answers again. Click Restart Ardia to restart it.")
}

/// Why an automatic restart was not done: the Ardia may be in use by the user.
pub(super) const NOT_YOURS_TO_QUIT: &str = "zptah did not restart it because you may be using it.";

impl Controller {
    pub fn health(&self) -> Health {
        self.lock().health.clone()
    }

    /// The launch lock, waited for at most what the call may still use (a quit holds it for a
    /// bounded time). `None`: it stayed taken.
    pub(super) fn launch_guard(&self) -> Option<MutexGuard<'_, ()>> {
        let limit = match crate::mono::browser::ardia::budget::available() {
            Some(left) => left.min(QUIT_WAIT + self.launch_wait),
            None => QUIT_WAIT + self.launch_wait,
        };
        let started = std::time::Instant::now();
        loop {
            match self.launch_lock.try_lock() {
                Ok(guard) => return Some(guard),
                Err(std::sync::TryLockError::Poisoned(e)) => return Some(e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => {}
            }
            if started.elapsed() >= limit {
                return None;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub(super) fn mark_up(&self) {
        let mut inner = self.lock();
        if inner.health.is_down() {
            eprintln!("[ardia] answering again");
        }
        inner.health = Health::Up;
        inner.outage_told = false;
        inner.last_ok_ms = self.now();
    }

    /// Ardia is down and zptah restarted it less than [`DOWN_RESTART_COOLDOWN_MS`] ago.
    pub(super) fn down_after_recent_restart(&self) -> bool {
        let now = self.now();
        let inner = self.lock();
        inner.health.is_down()
            && inner
                .last_restart_ms
                .is_some_and(|at| now.saturating_sub(at) < DOWN_RESTART_COOLDOWN_MS)
    }

    /// A launch did not bring Ardia up.
    pub(super) fn launch_failed(&self, why: &Readiness) {
        if matches!(why, Readiness::DidntStart | Readiness::NotInstalled) {
            self.mark_down(why.problem());
        }
    }

    /// Ardia stays down: the status says so and the user is told, once per outage (desktop
    /// notice through the shell, web push to the PWA for the Mono that used the browser last).
    pub(super) fn mark_down(&self, why: String) {
        let (new, mono) = {
            let mut inner = self.lock();
            let now = self.now();
            // The user is told once per outage, and at most once per [`DOWN_RESTART_COOLDOWN_MS`]:
            // an Ardia whose `hello` answers between failing calls would otherwise flap up and
            // down and notify on every call. An outage that began inside that limit stays untold
            // (`outage_told` false) and is told by the first call after the limit, even while
            // Ardia is still down.
            let recently_told = inner
                .last_notice_ms
                .is_some_and(|at| now.saturating_sub(at) < DOWN_RESTART_COOLDOWN_MS);
            let new = !inner.outage_told && !recently_told;
            if !inner.health.is_down() || new {
                inner.health = Health::Down {
                    since_ms: now,
                    why: why.clone(),
                };
            }
            if new {
                inner.outage_told = true;
                inner.last_notice_ms = Some(now);
                let mono_id = inner.last_mono.clone();
                let session_id = inner.last_app_session;
                inner.notices.push(DownNotice {
                    why: why.clone(),
                    mono_id,
                    session_id,
                });
            }
            (new, inner.last_mono.clone())
        };
        if !new {
            return;
        }
        eprintln!("[ardia] down: {why}");
        #[cfg(not(test))]
        if let Some(mono) = mono {
            let body = down_body(&why);
            crate::mobile::notify::notify_web(&crate::mobile::notify::WebNotice {
                category: "monoMessages",
                session_id: None,
                mono_id: Some(&mono),
                project: DOWN_TITLE,
                title: DOWN_TITLE,
                preview: Some(&body),
                control_only: false,
                whole_workspace_only: false,
            });
        }
        #[cfg(test)]
        let _ = mono;
    }

    /// The outages not shown yet.
    pub fn take_notices(&self) -> Vec<DownNotice> {
        std::mem::take(&mut self.lock().notices)
    }

    /// A command took too long: the next call checks Ardia again (the ping finds a hung one).
    pub fn note_slow(&self) {
        let mut inner = self.lock();
        inner.epoch += 1;
        inner.last_ok_ms = 0;
    }

    /// A browser command answered.
    pub fn note_ok(&self) {
        let now = self.now();
        let mut inner = self.lock();
        inner.last_ok_ms = now;
        inner.up = true;
    }

    /// Whether Ardia was not seen answering for [`PING_AFTER`].
    pub fn needs_ping(&self) -> bool {
        let inner = self.lock();
        self.now().saturating_sub(inner.last_ok_ms) >= PING_AFTER.as_millis() as u64
    }

    /// The health ping: `hello` within [`HEALTH_TIMEOUT`]. A failed ping makes the next live check
    /// run (and restart or launch Ardia).
    pub fn ping(&self) -> bool {
        let ok = matches!(
            self.hello_within(HEALTH_TIMEOUT),
            Ok(_) | Err(Failure::ControlOff)
        );
        if !ok {
            self.lock().epoch += 1;
        }
        ok
    }

    /// A browser call of `turn` in `session` starts (the stale-session sweep and the web push use it).
    pub fn touch_session(&self, session: &str, turn: &str, mono_id: &str) {
        let now = self.now();
        let mut inner = self.lock();
        inner
            .session_used
            .insert(session.to_owned(), (now, turn.to_owned()));
        inner.last_mono = Some(mono_id.to_owned());
        if let Some(id) = crate::mono::browser::gate::RunContext::current()
            .map(|c| c.session_id)
            .filter(|id| *id > 0)
        {
            inner.last_app_session = Some(id);
        }
    }

    /// `turn` uses the tabs of `session` now, so the stale-session sweep leaves them until the
    /// session is unused again. For a caller that is not a Mono (see [`Self::touch_session`]).
    /// Waits while the sweep closes tabs, so a call never starts in a tab that is being closed.
    pub fn touch_tabs(&self, session: &str, turn: &str) {
        let _sweep = self.sweep_lock.lock().unwrap_or_else(|e| e.into_inner());
        let now = self.now();
        let mut inner = self.lock();
        inner
            .session_used
            .insert(session.to_owned(), (now, turn.to_owned()));
        // In use again: an end that did not finish no longer applies.
        inner.pending_end.remove(session);
    }

    /// Whether zptah may quit Ardia without asking: only an Ardia zptah started itself, that the
    /// user has not taken over, that is still hidden and not in front. Any other Ardia may be the
    /// user's (a video call in a background window): it is never quit or killed automatically;
    /// the user is told and chooses Restart Ardia.
    pub(super) fn may_quit_unasked(&self) -> bool {
        let ours = {
            let inner = self.lock();
            // A lost event stream hides a takeover by the user: treated as not ours, as idle_tick does.
            inner.owner == Owner::Zptah && !inner.takeover && !inner.watch_lost
        };
        ours && self.platform.is_active() != Some(true) && self.platform.is_hidden() != Some(false)
    }

    /// Other browser calls than the caller's are running.
    pub(crate) fn others_in_flight(&self) -> bool {
        self.lock().in_flight > 1
    }

    /// Closes one browse session's daemon (its tabs stay), so its next command starts a fresh
    /// one: the cure for one dead daemon that leaves every other session alone.
    pub fn reset_browse_session(&self, session: &str) {
        self.reset_browse_sessions(&BTreeSet::from([session.to_owned()]));
    }

    /// Ardia answers `hello` and a browse command: nothing to restart.
    pub(super) fn answers_fully(&self) -> Option<LiveInfo> {
        let info = self.hello_within(CONFIRM_TIMEOUT).ok()?;
        let probe = self.probe_session();
        let reply = self
            .cli
            .browse_timeout(&probe, &["tab", "list"], &[], HEALTH_TIMEOUT);
        if matches!(reply, Err(Failure::Unreachable(_) | Failure::TimedOut)) {
            return None;
        }
        let _ = self
            .cli
            .browse_timeout(&probe, &["close"], &[], HEALTH_TIMEOUT);
        Some(info)
    }

    /// The browse session the health checks use (one per zptah instance, never another's).
    fn probe_session(&self) -> String {
        let instance = self.instance();
        if instance.is_empty() {
            "zptah-health".into()
        } else {
            format!("zptah-health-{instance}")
        }
    }

    /// Restarts Ardia for a call whose browse daemon stays unreachable although Ardia answers.
    /// Automatic: only an Ardia zptah may quit unasked ([`Self::may_quit_unasked`]); any other is
    /// reported to the user instead.
    pub fn restart(&self, profile: &str, why: &str) -> Result<LiveInfo, Readiness> {
        let _one = self.launch_guard().ok_or(Readiness::TimedOut)?;
        self.static_check(profile)?;
        self.restart_locked(why, false)
    }

    /// The user's Restart Ardia (the notice's action): no cooldown, and a closed Ardia is started.
    /// An Ardia that answers (a stale banner) is left alone.
    pub fn restart_now(&self) -> Result<LiveInfo, Readiness> {
        let _one = self.launch_guard().ok_or(Readiness::TimedOut)?;
        if let Some(info) = self.answers_fully() {
            eprintln!("[ardia] Restart Ardia: it answers, nothing to restart");
            self.mark_up();
            return Ok(info);
        }
        self.lock().last_restart_ms = None;
        self.restart_locked("Restart Ardia was chosen", true)
    }

    /// Quits Ardia (forced when the graceful quit does not end it), starts it again in the
    /// background, and waits for it to answer. Called with the launch lock held. `consent`: the
    /// user asked for it; without it only an Ardia zptah may quit unasked is restarted, any other
    /// is marked down and the user is told (never quit or killed behind their back). The Ardia
    /// that comes back keeps its owner: the user's Ardia stays the user's (never quit when idle).
    pub(super) fn restart_locked(&self, why: &str, consent: bool) -> Result<LiveInfo, Readiness> {
        if !self.platform.can_launch() {
            return Err(Readiness::NotRunning);
        }
        // Reasons are sentences of their own; the suffixes below add their own punctuation.
        let why = why.trim_end_matches('.');
        if !consent && !self.may_quit_unasked() {
            self.mark_down(format!("{why}. {NOT_YOURS_TO_QUIT}"));
            return Err(Readiness::TimedOut);
        }
        let now = self.now();
        let owner_before = {
            let mut inner = self.lock();
            let cooldown = if inner.health.is_down() {
                DOWN_RESTART_COOLDOWN_MS
            } else {
                RESTART_COOLDOWN_MS
            };
            if inner
                .last_restart_ms
                .is_some_and(|at| now.saturating_sub(at) < cooldown)
            {
                drop(inner);
                self.mark_down(format!("{why}, again right after a restart."));
                return Err(Readiness::TimedOut);
            }
            inner.last_restart_ms = Some(now);
            inner.health = Health::Restarting;
            inner.owner
        };
        eprintln!("[ardia] restarting: {why}");
        let _ = self.platform.quit();
        let mut gone = self.wait_gone();
        if !gone && self.hello_within(HEALTH_TIMEOUT).is_ok() {
            // Ardia answers but stays open: it is asking the user to confirm the quit (or refused
            // it). That choice is the user's: never force it.
            self.mark_down(format!(
                "{why}, and Ardia did not quit (it may be asking you to confirm)."
            ));
            return Err(Readiness::TimedOut);
        }
        if !gone {
            eprintln!("[ardia] the quit did not end Ardia; forcing it");
            if let Err(e) = self.platform.force_quit() {
                eprintln!("[ardia] could not force Ardia to quit: {e}");
            }
            gone = self.wait_gone();
        }
        if !gone {
            self.mark_down(format!("{why}, and Ardia did not quit."));
            return Err(Readiness::TimedOut);
        }
        // The browse sessions of the old Ardia: their daemons may outlive a forced quit and keep
        // failing, so each one is closed after the relaunch (the next call starts a fresh one).
        let old_sessions = self.known_sessions();
        self.forget_sessions();
        self.lose_ardia();
        // Right after a quit Ardia can take longer than the usual launch wait to answer.
        let launched = match self.launch_and_wait() {
            // (measured: a relaunch right after a quit can take more than 20 s): half as long again.
            Err(Readiness::DidntStart) => self.wait_answer(self.launch_wait + self.launch_wait / 2),
            other => other,
        };
        match launched {
            Ok(info) => {
                self.reset_browse_sessions(&old_sessions);
                if owner_before == Owner::User {
                    self.lock().owner = Owner::User;
                }
                self.lock().live = Some(info.clone());
                // `hello` answers before the browse daemon is up (measured after a forced
                // restart): wait for a light browse command too, so the retried call finds it.
                self.wait_browse_ready();
                self.mark_up();
                eprintln!("[ardia] restarted, version {}", info.version);
                Ok(info)
            }
            Err(e) => {
                self.mark_down(format!("{why}, and Ardia did not start again."));
                Err(e)
            }
        }
    }

    /// Closes these browse sessions: a daemon left from an Ardia that went away keeps failing
    /// until it is closed (the next call of the session starts a fresh one).
    pub(super) fn reset_browse_sessions(&self, sessions: &BTreeSet<String>) {
        for session in sessions {
            let _ = self
                .cli
                .browse_timeout(session, &["close"], &[], HEALTH_TIMEOUT);
        }
    }

    /// The sessions zptah knows (with tabs, or that made a call).
    pub(super) fn known_sessions(&self) -> BTreeSet<String> {
        let inner = self.lock();
        inner
            .sessions
            .keys()
            .chain(inner.popups.keys())
            .chain(inner.session_used.keys())
            .cloned()
            .collect()
    }

    /// Polls `hello` for up to `wait` more.
    fn wait_answer(&self, wait: Duration) -> Result<LiveInfo, Readiness> {
        let started = std::time::Instant::now();
        loop {
            if let Ok(info) = self.hello_within(HEALTH_TIMEOUT) {
                self.session_restored();
                return Ok(info);
            }
            if started.elapsed() >= wait {
                return Err(Readiness::DidntStart);
            }
            std::thread::sleep(self.poll_every.max(Duration::from_millis(250)));
        }
    }

    /// Waits up to `launch_wait` for a browse command (`tab list` in a session of its own, closed
    /// after) to reach the browse daemon.
    fn wait_browse_ready(&self) {
        let probe = self.probe_session();
        let started = std::time::Instant::now();
        loop {
            let reply = self
                .cli
                .browse_timeout(&probe, &["tab", "list"], &[], HEALTH_TIMEOUT);
            if !matches!(reply, Err(Failure::Unreachable(_) | Failure::TimedOut)) {
                let _ = self
                    .cli
                    .browse_timeout(&probe, &["close"], &[], HEALTH_TIMEOUT);
                return;
            }
            if started.elapsed() >= self.launch_wait {
                eprintln!("[ardia] the browse daemon is not answering yet after the restart");
                return;
            }
            std::thread::sleep(self.poll_every.max(Duration::from_millis(250)));
        }
    }

    /// Waits up to `launch_wait` for `hello` to find Ardia closed.
    fn wait_gone(&self) -> bool {
        let started = std::time::Instant::now();
        loop {
            if matches!(
                self.hello_within(HEALTH_TIMEOUT),
                Err(Failure::Unreachable(_) | Failure::NotInstalled)
            ) {
                return true;
            }
            if started.elapsed() >= self.launch_wait {
                return false;
            }
            std::thread::sleep(self.poll_every);
        }
    }

    /// Ends the sessions whose end did not finish earlier.
    pub(super) fn finish_pending_ends(&self) {
        let pending: Vec<String> = self.lock().pending_end.iter().cloned().collect();
        for session in pending {
            if !self.lock().has_tabs(&session) {
                self.lock().pending_end.remove(&session);
            } else {
                self.end_session(&session);
            }
        }
    }

    /// Closes the tabs of sessions that ended without their tabs closing, and of sessions with no
    /// browser call for [`STALE_SESSION_MINUTES`] and no turn running. Only tabs zptah opened;
    /// the user's tabs are never in a session. Returns the sessions it ended.
    pub fn sweep_stale_sessions(&self) -> Vec<String> {
        let now = self.now();
        let is_stale = |inner: &Inner, session: &str| {
            inner.pending_end.contains(session)
                || inner.session_used.get(session).is_some_and(|(used, turn)| {
                    inner.has_tabs(session)
                        && !inner.busy.contains(turn)
                        && now.saturating_sub(*used) >= STALE_SESSION_MINUTES * 60_000
                })
        };
        let stale: Vec<String> = {
            let inner = self.lock();
            if !inner.up || inner.quitting {
                return Vec::new();
            }
            inner
                .session_used
                .keys()
                .chain(inner.pending_end.iter())
                .filter(|session| is_stale(&inner, session))
                .cloned()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        };
        if stale.is_empty() {
            return stale;
        }
        // A tab the user made their own is let go of first, and one they look at is left for now.
        let _ = self.let_go_of_users_tabs();
        let viewed = self.viewed_tab();
        for session in &stale {
            let ending = self.lock().pending_end.contains(session);
            if !ending
                && viewed
                    .as_ref()
                    .is_some_and(|t| self.session_tabs(session).contains(t))
            {
                continue;
            }
            let _sweep = self.sweep_lock.lock().unwrap_or_else(|e| e.into_inner());
            // Used again while an earlier session was closed, or Ardia is gone.
            let skip = {
                let inner = self.lock();
                !inner.up || !is_stale(&inner, session)
            };
            if skip {
                continue;
            }
            eprintln!("[ardia] closing the tabs of an ended or unused browser session");
            self.end_session(session);
            if !self.lock().has_tabs(session) {
                self.lock().pending_end.remove(session);
            }
        }
        stale
    }

    /// After Ardia updated itself on disk, the old one keeps running until it is restarted (and
    /// its helpers may not match it). When the version on disk differs from the running one and
    /// the browser is idle, Ardia is restarted and checked again. Once per installed version, and
    /// only an Ardia zptah may quit unasked ([`Self::may_quit_unasked`]): the user's own Ardia is
    /// never quit for an update (Ardia offers its own relaunch). `true`: restarted.
    pub fn update_tick(&self) -> bool {
        let running = {
            let inner = self.lock();
            let idle = inner.in_flight == 0
                && inner.busy.is_empty()
                && self.now().saturating_sub(inner.last_activity_ms) >= UPDATE_IDLE_MS;
            if !inner.up || inner.quitting || !idle {
                return false;
            }
            match inner.live.as_ref() {
                Some(live) if !live.version.is_empty() => live.version.clone(),
                _ => return false,
            }
        };
        if !self.platform.can_launch() {
            return false;
        }
        let Some(installed) = self.platform.installed_version() else {
            return false;
        };
        if installed == running || self.lock().update_restarted_for.as_ref() == Some(&installed) {
            return false;
        }
        if !self.may_quit_unasked() {
            return false;
        }
        // Ardia asks before quitting: the user chose that, so it is theirs (as in `idle_tick`).
        // When the setting can not be read, nothing is quit.
        match self
            .cli
            .call("settings.get", &json!({"keys": ["warnBeforeQuitting"]}))
        {
            Ok(settings) if settings["warnBeforeQuitting"] == true => {
                self.lock().owner = Owner::User;
                return false;
            }
            Ok(_) => {}
            Err(_) => return false,
        }
        let Ok(_one) = self.launch_lock.try_lock() else {
            return false;
        };
        {
            let mut inner = self.lock();
            if inner.in_flight > 0 || !inner.busy.is_empty() {
                return false;
            }
            inner.update_restarted_for = Some(installed.clone());
            // New calls wait for the restart like they wait for a quit.
            inner.quitting = true;
            inner.last_restart_ms = None;
        }
        let result = self.restart_locked(
            &format!("Ardia {installed} is installed but {running} is still running"),
            false,
        );
        self.lock().quitting = false;
        self.quit_done.notify_all();
        match result {
            Ok(info) => {
                if info.version != installed {
                    eprintln!(
                        "[ardia] after the update restart Ardia reports {} (installed {installed})",
                        info.version
                    );
                }
                true
            }
            Err(_) => false,
        }
    }
}

/// What the app's Ardia is doing (`Unknown` when the browser was not used in this run).
pub fn status() -> Health {
    CONTROLLER
        .get()
        .map_or(Health::Unknown, |controller| controller.health())
}

/// The outages the desktop has not shown yet.
pub fn take_down_notices() -> Vec<DownNotice> {
    CONTROLLER
        .get()
        .map(|controller| controller.take_notices())
        .unwrap_or_default()
}

/// The notice's Restart Ardia: restarts it on a thread (never on the UI thread). A healthy
/// Ardia is left alone ([`Controller::restart_now`]).
pub fn restart_in_background() {
    // A second click (or the push action) while one restart runs would kill the Ardia that just
    // came back: one at a time.
    static RUNNING: AtomicBool = AtomicBool::new(false);
    restart_once(controller().clone(), &RUNNING);
}

/// Starts [`Controller::restart_now`] on a thread unless one runs already (`running`). The flag is
/// cleared by a guard, also when the restart panics. `None`: one was running.
pub(crate) fn restart_once(
    controller: Arc<Controller>,
    running: &'static AtomicBool,
) -> Option<std::thread::JoinHandle<()>> {
    struct Clear(&'static AtomicBool);
    impl Drop for Clear {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }
    if running.swap(true, Ordering::AcqRel) {
        return None;
    }
    Some(std::thread::spawn(move || {
        let _clear = Clear(running);
        if let Err(why) = controller.restart_now() {
            eprintln!("[ardia] Restart Ardia failed: {}", why.message());
        }
    }))
}
