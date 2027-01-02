//! What is shared by every Mono's Ardia upstream: one Ardia runs per machine, so the readiness
//! checks, the on-demand launch, the idle quit, the "who started this Ardia" record and the list
//! of tabs zptah opened are process-wide state (design spec sections 2, 2a, 4).
use super::platform::{AppId, Platform, RealPlatform};
use super::runner::{session_params, Cli, CloseReply, Failure, LineStream, ProcessRunner, Runner};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

/// The first Ardia control protocol the backend speaks.
pub const MIN_PROTOCOL: u64 = 4;
/// Minutes without browser use before a zptah-started Ardia is quit (setting, 0 = never).
pub const DEFAULT_IDLE_MINUTES: u32 = 10;
/// The `native_settings` key of the idle quit setting.
pub const IDLE_SETTING_KEY: &str = "ardia-idle-quit-minutes";
/// How long a launched Ardia gets to answer `hello`.
pub const LAUNCH_WAIT: Duration = Duration::from_secs(20);
/// How long a call waits for a quit that runs (it ends within [`LAUNCH_WAIT`] plus the platform's
/// own quit), before it goes on and waits for the launch lock instead.
pub const QUIT_WAIT: Duration = Duration::from_secs(60);
/// How long tabs stay held without a renewal (renewed on every call).
pub const HOLD_SECONDS: u64 = 120;
/// After a launch, `window.opened` events are ignored this long (Ardia restores its windows).
const RESTORE_GRACE_MS: u64 = 5_000;
/// Events (`app.activated`, `window.opened`) are ignored this long after a call that may show a
/// window of Ardia: they are zptah's own doing, not the user's.
const QUIET_AFTER_MS: u64 = 1_000;
/// How many times the visibility of Ardia is looked at after such a call (a window may show a
/// moment after the command answered).
const SETTLE_LOOKS: u32 = 3;
/// How many times the event stream is started before it counts as lost.
const WATCH_RETRIES: u32 = 3;
/// How many times ending a session looks again for tabs opened while it was closing them.
const MAX_END_ROUNDS: usize = 5;

mod create_profile;
mod health;
mod own_tab;
mod popups;
mod tab_book;
#[cfg(test)]
pub(crate) use health::restart_once;
pub use health::{
    down_body, restart_in_background, status, take_down_notices, DownNotice, Health, CALL_TIMEOUT,
    CONFIRM_TIMEOUT, DOWN_TITLE, HEALTH_TIMEOUT, PING_AFTER, READ_CALL_TIMEOUT,
    STALE_SESSION_MINUTES,
};
pub use own_tab::{Bound, SingleTab};
pub use popups::{plain_target_id, PageTargets, Popup};
pub use tab_book::{
    site_of, TabEntry, TabRow, Wanted, FREE_MINUTES, GROUP_NAME, MAX_ALL_TABS, MAX_TABS,
    SLACK_OWNER,
};

// ---- readiness ----

/// The first readiness check that fails, with the step that fixes it (spec section 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Readiness {
    /// Static: no `ardia` command on the PATH.
    CliMissing,
    /// Static: the Ardia application is not installed.
    NotInstalled,
    /// Static: the Mono has no `ardiaProfile`.
    NoProfile,
    /// Live: Ardia is closed and zptah can not open it here (Linux, Windows).
    NotRunning,
    /// Live: zptah launched Ardia and it did not answer in time.
    DidntStart,
    /// Live: Ardia's Control setting is off.
    ControlOff,
    /// Live: Ardia speaks an older control protocol.
    ProtocolTooOld(u64),
    /// Live: the Mono's profile is not in `profiles.list`.
    ProfileMissing,
    /// Live: a command did not finish in time (Ardia is slow or stuck), or the call's time ran out.
    TimedOut,
    /// Live: something else went wrong (a reply that could not be read, a refusal).
    Unexpected(String),
}
impl Readiness {
    /// The name of the check.
    pub fn check(&self) -> &'static str {
        match self {
            Self::CliMissing => "ardia on PATH",
            Self::NotInstalled => "Ardia installed",
            Self::NoProfile | Self::ProfileMissing => "Ardia profile",
            Self::NotRunning | Self::DidntStart => "Ardia reachable",
            Self::TimedOut => "Ardia answering",
            Self::ControlOff => "Control on",
            Self::ProtocolTooOld(_) => "Protocol",
            Self::Unexpected(_) => "Ardia reply",
        }
    }
    /// The step that fixes it.
    pub fn fix(&self) -> &'static str {
        match self {
            Self::CliMissing => "Install Ardia, then turn on Settings > Plugins > Command line.",
            Self::NotInstalled => "Install Ardia.",
            Self::NoProfile | Self::ProfileMissing => "Pick an Ardia profile.",
            Self::NotRunning => "Open Ardia.",
            Self::DidntStart => "Open Ardia yourself, then try again.",
            Self::TimedOut => "Try again. If it keeps happening, quit and reopen Ardia.",
            Self::ControlOff => {
                "In Ardia open Settings > Advanced and turn on \"Let the ardia command control Ardia\"."
            }
            Self::ProtocolTooOld(_) => "Update Ardia.",
            Self::Unexpected(_) => "Update Ardia, then try again.",
        }
    }
    /// What went wrong, in a sentence.
    pub fn problem(&self) -> String {
        match self {
            Self::CliMissing => "The `ardia` command was not found.".into(),
            Self::NotInstalled => "Ardia is not installed.".into(),
            Self::NoProfile => "No Ardia profile is chosen for this Mono.".into(),
            Self::NotRunning => "Ardia is not running.".into(),
            Self::DidntStart => "Ardia didn't start.".into(),
            Self::TimedOut => "Ardia took too long to answer.".into(),
            Self::ControlOff => "Ardia's Control is off.".into(),
            Self::ProtocolTooOld(found) => format!(
                "This Ardia speaks control protocol {found}; zptah needs {MIN_PROTOCOL} or newer."
            ),
            Self::ProfileMissing => "This Mono's Ardia profile no longer exists.".into(),
            Self::Unexpected(why) => format!("Ardia answered something unexpected ({why})."),
        }
    }
    /// The tool error and the readiness row: the check, the problem and the fix.
    pub fn message(&self) -> String {
        format!("{} [{}] {}", self.problem(), self.check(), self.fix())
    }
    /// Whether the check can be run with Ardia closed (spec section 2: static checks).
    pub fn is_static(&self) -> bool {
        matches!(
            self,
            Self::CliMissing | Self::NotInstalled | Self::NoProfile
        )
    }
}

/// What the last good live check saw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveInfo {
    pub version: String,
    pub protocol: u64,
}

/// A profile of `profiles.list`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArdiaProfile {
    pub id: String,
    pub name: String,
}

/// Who started the running Ardia.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Closed, or not seen yet.
    Nobody,
    /// zptah launched it (and may quit it).
    Zptah,
    /// It was running before zptah needed it, or the user took it over. Never quit by zptah.
    User,
}

/// What the Browser tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// The first failing check, static first. `None`: nothing failed (Ardia may be closed).
    pub failure: Option<Readiness>,
    /// Ardia answered `hello` just now.
    pub running: bool,
    /// The last good live result, kept while Ardia is closed.
    pub cached: Option<LiveInfo>,
    pub owner: Owner,
}
impl Report {
    /// "Ardia running (started by zptah)" with its Quit button applies.
    pub fn quittable(&self) -> bool {
        self.running && self.owner == Owner::Zptah
    }
}

// ---- the controller ----

struct Inner {
    owner: Owner,
    /// Bumped by every launch and every detected loss of Ardia; a conversation re-runs the live
    /// checks when its own copy is older.
    epoch: u64,
    live: Option<LiveInfo>,
    last_activity_ms: u64,
    in_flight: usize,
    /// `<mono>:<session>` of the turns that used the browser and have not ended.
    busy: HashSet<String>,
    idle_minutes: u32,
    takeover: bool,
    cleanup_due: bool,
    /// Own tabs by `ardia browse` session name, each with the profile it was opened in: a tab of
    /// an old profile is never used again after the Mono picks another.
    sessions: HashMap<String, Vec<(String, String)>>,
    /// The windows and tabs the pages of a session opened themselves (see [`popups`]).
    popups: HashMap<String, Vec<Popup>>,
    /// The Mono each session belongs to, so a Mono's sessions can all be ended by its id.
    session_monos: HashMap<String, String>,
    /// Every tab id zptah opened and has not closed, kept in a file.
    persisted: BTreeSet<String>,
    /// What is known about each of them (see [`tab_book`]).
    book: BTreeMap<String, TabEntry>,
    /// Ids an earlier run left that Ardia did not list at the last look.
    missing: BTreeSet<String>,
    /// The next time the 15 s thread may ask whether Ardia is back.
    reconcile_from_ms: u64,
    /// The app's database, to tell whether a conversation still exists.
    database: Option<PathBuf>,
    /// The ids of the tab groups zptah made, one for each window and profile.
    groups: HashSet<String>,
    /// Sessions whose tabs are not kept awake (stopped or ended), until their next call.
    unheld: HashSet<String>,
    state_file: Option<PathBuf>,
    watch_generation: u64,
    /// Stops the `ardia events` child of the current watcher.
    watcher_stop: Option<Box<dyn Fn() + Send + Sync>>,
    /// A watcher loop is running for the current generation.
    watch_running: bool,
    /// The event stream ended while Ardia may still run: nothing says the user is not there, so
    /// there is no idle quit until Ardia is seen closed.
    watch_lost: bool,
    /// Events before this time are the launch's own (Ardia restoring its session).
    events_from_ms: u64,
    /// `window.opened` counts only from here (a session restore opens windows).
    windows_from_ms: u64,
    /// An idle quit or a Quit is running: new calls wait for it.
    quitting: bool,
    /// The last `hello` was answered (cheap to read; the Browser tab and the conversation row use it).
    up: bool,
    /// How many calls that may show an Ardia window are running ([`Controller::keep_focus`]).
    focus_guards: usize,
    /// Events before this time are the doing of such a call.
    quiet_until_ms: u64,
    /// The application to hand the focus back to when Ardia takes it (what was in front before
    /// zptah started or used Ardia).
    restore_to: Option<AppId>,
    /// Ardia was the frontmost application when the last launch or call started: it is never
    /// pulled away from then.
    was_active_at_start: bool,
    /// What callers (and the Slack fallback) read: up, restarting or down ([`Controller::health`]).
    health: Health,
    /// When Ardia last answered (a `hello` or a browser command). A call pings first when this is
    /// older than [`PING_AFTER`].
    last_ok_ms: u64,
    /// When zptah last restarted Ardia (a second restart waits [`health::RESTART_COOLDOWN_MS`]).
    last_restart_ms: Option<u64>,
    /// Desktop notices of an outage, taken by the shell ([`take_down_notices`]).
    notices: Vec<DownNotice>,
    /// The Mono that used the browser last (a web push needs a Mono to open).
    last_mono: Option<String>,
    /// The app session of the last browser call (the desktop notice follows its project's rules).
    last_app_session: Option<i64>,
    /// When the user was last told Ardia is down (at most once per down cooldown).
    last_notice_ms: Option<u64>,
    /// Whether the user was told about the current outage (cleared when Ardia answers again).
    outage_told: bool,
    /// This zptah instance's tag in Ardia session names (from its data folder), so two apps that
    /// share one Ardia (the installed app and a dev build) never end each other's sessions.
    /// Empty until the state file is set (tests).
    instance: String,
    /// Sessions whose end did not finish (Ardia was gone): their tabs are closed at the next
    /// good check or sweep.
    pending_end: BTreeSet<String>,
    /// When each session last made a call, and its turn key: an unused session is ended
    /// ([`Controller::sweep_stale_sessions`]).
    session_used: HashMap<String, (u64, String)>,
    /// The installed Ardia version zptah already restarted for (never twice for one version).
    update_restarted_for: Option<String>,
}

/// See the module docs. One per process in the app ([`controller`]); tests build their own.
pub struct Controller {
    cli: Cli,
    platform: Arc<dyn Platform>,
    clock: Arc<dyn Fn() -> u64 + Send + Sync>,
    inner: Mutex<Inner>,
    /// Signalled when a quit ends (`begin_call` waits on it).
    quit_done: Condvar,
    /// One live check or launch at a time, so two Monos never start Ardia twice.
    launch_lock: Mutex<()>,
    /// One profile creation at a time ([`Controller::create_profile`]).
    create_lock: Mutex<()>,
    /// Run before a second profile is made, with the only one there is.
    only_profile: Mutex<Option<create_profile::OnlyProfileKeeper>>,
    /// Held while the sweep closes a session's tabs ([`Controller::touch_tabs`] waits on it).
    sweep_lock: Mutex<()>,
    /// One `tabs.hold` at a time: each replaces the list of the one before.
    hold_lock: Mutex<()>,
    launch_wait: Duration,
    poll_every: Duration,
    me: Weak<Controller>,
}

/// Counts a tool call as in flight for as long as it lives.
pub struct CallGuard {
    controller: Arc<Controller>,
}
impl Drop for CallGuard {
    fn drop(&mut self) {
        let mut inner = self.controller.lock();
        inner.in_flight = inner.in_flight.saturating_sub(1);
        inner.last_activity_ms = (self.controller.clock)();
    }
}

impl Controller {
    pub fn new(
        runner: Arc<dyn Runner>,
        platform: Arc<dyn Platform>,
        clock: Arc<dyn Fn() -> u64 + Send + Sync>,
        launch_wait: Duration,
        poll_every: Duration,
    ) -> Arc<Self> {
        let now = clock();
        Arc::new_cyclic(|me| Self {
            cli: Cli::new(runner),
            platform,
            clock,
            inner: Mutex::new(Inner {
                owner: Owner::Nobody,
                epoch: 1,
                live: None,
                last_activity_ms: now,
                in_flight: 0,
                busy: HashSet::new(),
                idle_minutes: DEFAULT_IDLE_MINUTES,
                takeover: false,
                cleanup_due: true,
                sessions: HashMap::new(),
                popups: HashMap::new(),
                session_monos: HashMap::new(),
                persisted: BTreeSet::new(),
                book: BTreeMap::new(),
                missing: BTreeSet::new(),
                reconcile_from_ms: 0,
                database: None,
                groups: HashSet::new(),
                unheld: HashSet::new(),
                state_file: None,
                watch_generation: 0,
                watcher_stop: None,
                watch_running: false,
                watch_lost: false,
                events_from_ms: 0,
                windows_from_ms: 0,
                quitting: false,
                up: false,
                focus_guards: 0,
                quiet_until_ms: 0,
                restore_to: None,
                was_active_at_start: false,
                health: Health::Unknown,
                last_ok_ms: 0,
                last_restart_ms: None,
                notices: Vec::new(),
                last_mono: None,
                last_app_session: None,
                last_notice_ms: None,
                outage_told: false,
                instance: String::new(),
                pending_end: BTreeSet::new(),
                session_used: HashMap::new(),
                update_restarted_for: None,
            }),
            quit_done: Condvar::new(),
            launch_lock: Mutex::new(()),
            create_lock: Mutex::new(()),
            only_profile: Mutex::new(None),
            sweep_lock: Mutex::new(()),
            hold_lock: Mutex::new(()),
            launch_wait,
            poll_every,
            me: me.clone(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn cli(&self) -> &Cli {
        &self.cli
    }
    pub fn platform(&self) -> &Arc<dyn Platform> {
        &self.platform
    }
    fn now(&self) -> u64 {
        (self.clock)()
    }

    // ---- settings ----

    /// The idle quit timeout in minutes (0: never quit on idle).
    pub fn set_idle_minutes(&self, minutes: u32) {
        self.lock().idle_minutes = minutes;
    }
    pub fn idle_minutes(&self) -> u32 {
        self.lock().idle_minutes
    }
    /// Where the tab book is kept. Reads what an earlier run left: those tabs are taken back or
    /// closed as soon as Ardia answers ([`Controller::book_tick`], or the next live check).
    pub fn set_state_file(&self, path: PathBuf) {
        let mut inner = self.lock();
        if inner.state_file.as_ref() == Some(&path) {
            return;
        }
        let (ids, book) = tab_book::load(&path);
        inner.persisted.extend(ids);
        for (id, entry) in book {
            inner.book.entry(id).or_insert(entry);
        }
        inner.instance = instance_tag(&path);
        inner.state_file = Some(path);
        inner.cleanup_due = true;
        save_tabs(&inner);
    }

    // ---- static readiness ----

    /// The checks that work with Ardia closed (spec section 2): the command, the application and
    /// a saved profile.
    pub fn static_check(&self, profile: &str) -> Result<(), Readiness> {
        if self.cli.runner().executable().is_none() {
            return Err(Readiness::CliMissing);
        }
        if !self.platform.installed() {
            return Err(Readiness::NotInstalled);
        }
        if profile.trim().is_empty() {
            return Err(Readiness::NoProfile);
        }
        Ok(())
    }

    // ---- live readiness and launch ----

    pub fn epoch(&self) -> u64 {
        self.lock().epoch
    }
    /// A call could not reach Ardia: the next one checks again (and launches it if it is
    /// closed). It does not change who started Ardia: a browse daemon that went away says nothing
    /// about the application, and only `hello` seeing it closed does (`lose_ardia`).
    pub fn note_unreachable(&self) {
        self.lock().epoch += 1;
    }

    /// This instance's tag in Ardia session names (see `Inner::instance`).
    pub fn instance(&self) -> String {
        self.lock().instance.clone()
    }

    fn hello(&self) -> Result<LiveInfo, Failure> {
        self.hello_within(super::runner::QUICK_TIMEOUT)
    }

    /// `hello` with its own timeout: the health ping uses [`HEALTH_TIMEOUT`], so a hung Ardia is
    /// found in seconds.
    fn hello_within(&self, timeout: Duration) -> Result<LiveInfo, Failure> {
        let params = json!({"protocol": MIN_PROTOCOL, "caller": {"name": "zptah", "app": "zptah"}});
        let reply = self.cli.call_timeout("hello", &params, timeout);
        // No process ran when the call's time was spent: nothing was learned about Ardia.
        if !matches!(reply, Err(Failure::BudgetSpent)) {
            let mut inner = self.lock();
            inner.up = !matches!(reply, Err(Failure::Unreachable(_) | Failure::NotInstalled));
            if reply.is_ok() {
                inner.last_ok_ms = (self.clock)();
            }
        }
        let reply = reply?;
        Ok(LiveInfo {
            version: reply["version"].as_str().unwrap_or("").to_owned(),
            protocol: reply["protocol"].as_u64().unwrap_or(0),
        })
    }

    fn readiness_of(failure: Failure) -> Readiness {
        match failure {
            Failure::NotInstalled => Readiness::CliMissing,
            Failure::Unreachable(_) => Readiness::NotRunning,
            Failure::ControlOff => Readiness::ControlOff,
            Failure::TimedOut | Failure::BudgetSpent => Readiness::TimedOut,
            other => Readiness::Unexpected(other.text()),
        }
    }

    /// The live checks, launching Ardia first when it is closed and the platform allows it
    /// (spec section 2a). Call it from a tool call, never at Mono launch.
    pub fn ensure_live(&self, profile: &str) -> Result<LiveInfo, Readiness> {
        self.check_live(profile, true)
    }

    /// The live checks only when Ardia is already up (the Browser tab's Try again).
    pub fn check_live(&self, profile: &str, launch: bool) -> Result<LiveInfo, Readiness> {
        let _one = self.launch_guard().ok_or(Readiness::TimedOut)?;
        self.static_check(profile)?;
        let info = match self.hello_within(HEALTH_TIMEOUT) {
            Ok(info) => info,
            Err(Failure::Unreachable(_)) => {
                self.lose_ardia();
                if !launch || !self.platform.can_launch() {
                    return Err(Readiness::NotRunning);
                }
                // Down right after a restart that did not bring it back: no new launch per call
                // (the user was told and can choose Restart Ardia).
                if self.down_after_recent_restart() {
                    return Err(Readiness::DidntStart);
                }
                let info = self
                    .launch_and_wait()
                    .inspect_err(|why| self.launch_failed(why))?;
                // Browse daemons of the Ardia that went away fail until closed.
                self.reset_browse_sessions(&self.known_sessions());
                info
            }
            // Ardia is running but does not answer a 5 s ping: it may be hung (or stopped).
            Err(Failure::TimedOut) if launch && self.platform.can_launch() => {
                // One slow answer is not a hang (a heavy page, a machine under load, a wake from
                // sleep): ask again after a short pause, waiting the full 15 s.
                std::thread::sleep(self.poll_every.min(Duration::from_secs(2)));
                match self.hello_within(CONFIRM_TIMEOUT) {
                    Ok(info) => info,
                    // Confirmed hung. Only an Ardia zptah may quit unasked is restarted; the
                    // user's own is reported and left to them (`restart_locked`).
                    Err(_) => self.restart_locked(
                        "Ardia did not answer two health checks (5 s, then 15 s).",
                        false,
                    )?,
                }
            }
            Err(Failure::BudgetSpent) => return Err(Readiness::TimedOut),
            Err(other) => {
                // Control off or a refusal: Ardia is up (and stays whoever's it was).
                self.mark_running();
                self.watch_if_ours();
                return Err(Self::readiness_of(other));
            }
        };
        self.mark_running();
        self.watch_if_ours();
        if info.protocol < MIN_PROTOCOL {
            return Err(Readiness::ProtocolTooOld(info.protocol));
        }
        let profiles = self.profiles_unlocked()?;
        if !profiles.iter().any(|p| p.id == profile) {
            return Err(Readiness::ProfileMissing);
        }
        self.lock().live = Some(info.clone());
        self.mark_up();
        // An Ardia that just started may still be restoring its windows.
        self.look_at_old_tabs(false);
        self.finish_pending_ends();
        Ok(info)
    }

    /// `hello` found Ardia closed: whoever started it, it is gone, and the next one is new.
    fn lose_ardia(&self) {
        let stop = {
            let mut inner = self.lock();
            if inner.owner != Owner::Nobody {
                inner.epoch += 1;
            }
            inner.owner = Owner::Nobody;
            inner.watch_lost = false;
            inner.watch_running = false;
            inner.watch_generation += 1;
            inner.watcher_stop.take()
        };
        if let Some(stop) = stop {
            stop();
        }
    }

    /// Ardia answered. When zptah has not started it, it is the user's.
    fn mark_running(&self) {
        let mut inner = self.lock();
        if inner.owner == Owner::Nobody {
            inner.owner = Owner::User;
            inner.epoch += 1;
        }
    }

    /// zptah asked the platform to start Ardia: from here it is zptah's, also when it answers
    /// late (after "didn't start") or refuses control.
    fn set_launched(&self) {
        let mut inner = self.lock();
        inner.owner = Owner::Zptah;
        inner.takeover = false;
        inner.watch_lost = false;
        inner.cleanup_due = true;
        inner.events_from_ms = u64::MAX;
        inner.windows_from_ms = u64::MAX;
        inner.epoch += 1;
    }

    fn launch_and_wait(&self) -> Result<LiveInfo, Readiness> {
        if !self.platform.installed() {
            return Err(Readiness::NotInstalled);
        }
        // `open -g -j` starts Ardia hidden and behind, but it restores its windows (or opens a
        // first one) while it comes up, which can show it. It stays hidden and behind: once it
        // answers, the restore grace turns every event of that window into a hide and a hand-back
        // of the focus (see [`Controller::note_event`]). No guard is held while waiting: a user
        // who switches to Ardia during the wait is the user.
        let front = self.platform.frontmost_app();
        let was_active = self.platform.is_active();
        self.remember_front(&front, was_active);
        self.platform.launch().map_err(|_| Readiness::DidntStart)?;
        self.set_launched();
        let started = std::time::Instant::now();
        loop {
            match self.hello() {
                Ok(info) => {
                    self.session_restored();
                    self.ensure_watcher();
                    self.settle(true, &front, was_active);
                    return Ok(info);
                }
                // Up, but refusing: the caller reports it.
                Err(Failure::ControlOff) => {
                    self.session_restored();
                    self.ensure_watcher();
                    self.settle(true, &front, was_active);
                    return Err(Readiness::ControlOff);
                }
                Err(_) => {}
            }
            // The call's time is spent: that is a timeout, not an Ardia that did not start.
            if super::budget::available().is_some_and(|left| left.is_zero()) {
                return Err(Readiness::TimedOut);
            }
            if started.elapsed() >= self.launch_wait {
                return Err(Readiness::DidntStart);
            }
            std::thread::sleep(self.poll_every);
        }
    }

    fn remember_front(&self, front: &Option<AppId>, was_active: Option<bool>) {
        let mut inner = self.lock();
        inner.was_active_at_start = was_active == Some(true);
        // Never keep an older target: with Ardia in front there is nobody to hand the focus to.
        inner.restore_to = if was_active == Some(true) {
            None
        } else {
            *front
        };
    }

    /// Runs `work`, a call that may create or show a window of Ardia (`tabs open` in a profile no
    /// window shows opens one), and makes sure zptah never brings Ardia to the front by it:
    ///
    /// * an Ardia zptah started hidden is hidden again when the call left it visible;
    /// * when Ardia took the focus from the application the user was in, that application gets it
    ///   back (also for an Ardia the user runs, which is never hidden here);
    /// * the `app.activated` and `window.opened` events of the call do not make Ardia the user's
    ///   (and, as they arrive, do the same hide and hand-back: a window can show after the call).
    ///
    /// An Ardia the user had in front before the call is left alone.
    pub fn keep_focus<T>(&self, work: impl FnOnce() -> T) -> T {
        let ours = {
            let inner = self.lock();
            inner.owner == Owner::Zptah && !inner.takeover
        };
        let hidden_and_ours = ours && self.platform.is_hidden() == Some(true);
        let front = self.platform.frontmost_app();
        let was_active = self.platform.is_active();
        self.remember_front(&front, was_active);
        let guard = FocusGuard::new(self);
        let out = work();
        self.settle(hidden_and_ours, &front, was_active);
        drop(guard);
        out
    }

    /// Looks at Ardia after a call and puts things right. No sleep when nothing needed doing (or
    /// when the platform can not tell), a few short looks while it did.
    fn settle(&self, hidden_and_ours: bool, front: &Option<AppId>, was_active: Option<bool>) {
        for look in 0..SETTLE_LOOKS {
            if !self.reconcile(hidden_and_ours, front, was_active) {
                break;
            }
            if look + 1 < SETTLE_LOOKS {
                std::thread::sleep(self.poll_every.min(Duration::from_millis(150)));
            }
        }
    }

    /// Hides Ardia when `may_hide` and it is zptah's and visible; gives the focus back to `front`
    /// when Ardia took it (and was not in front before). `true` when it had to act.
    fn reconcile(&self, may_hide: bool, front: &Option<AppId>, was_active: Option<bool>) -> bool {
        let (still_ours, taken) = {
            let inner = self.lock();
            (
                inner.owner == Owner::Zptah && !inner.takeover,
                inner.takeover,
            )
        };
        let mut acted = false;
        if may_hide && still_ours && self.platform.is_hidden() == Some(false) {
            if let Err(e) = self.platform.hide() {
                eprintln!("zptah: could not hide Ardia: {e}");
            }
            acted = true;
        }
        if !taken && was_active != Some(true) && self.platform.is_active() == Some(true) {
            if let Some(app) = front {
                if let Err(e) = self.platform.activate(app) {
                    eprintln!("zptah: could not give the focus back: {e}");
                }
                acted = true;
            }
        }
        acted
    }

    /// Ardia answered after the launch: activations count from now, windows after a short grace.
    fn session_restored(&self) {
        let now = self.now();
        let mut inner = self.lock();
        inner.events_from_ms = now;
        inner.windows_from_ms = now + RESTORE_GRACE_MS;
    }

    /// Starts Ardia in the background when it is closed (the Browser tab's button). `Ok(true)`:
    /// zptah started it now.
    pub fn start_now(&self) -> Result<bool, Readiness> {
        let _one = self.launch_guard().ok_or(Readiness::TimedOut)?;
        match self.hello() {
            Ok(_) | Err(Failure::ControlOff) => {
                self.mark_running();
                Ok(false)
            }
            Err(Failure::Unreachable(_)) => {
                if !self.platform.can_launch() {
                    return Err(Readiness::NotRunning);
                }
                self.launch_and_wait().map(|_| true)
            }
            Err(other) => Err(Self::readiness_of(other)),
        }
    }

    /// `profiles.list`, for the picker.
    pub fn profiles(&self) -> Result<Vec<ArdiaProfile>, Readiness> {
        self.profiles_unlocked()
    }
    fn profiles_unlocked(&self) -> Result<Vec<ArdiaProfile>, Readiness> {
        let reply = self
            .cli
            .call("profiles.list", &json!({}))
            .map_err(Self::readiness_of)?;
        Ok(reply
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                Some(ArdiaProfile {
                    id: p["id"].as_str()?.to_owned(),
                    name: p["name"].as_str().unwrap_or("").to_owned(),
                })
            })
            .collect())
    }

    /// What the Browser tab shows for a Mono's profile. Never launches Ardia.
    pub fn report(&self, profile: &str) -> Report {
        let (running, failure) = match self.static_check(profile) {
            Err(why) => (false, Some(why)),
            Ok(()) => match self.check_live(profile, false) {
                Ok(_) => (true, None),
                Err(Readiness::NotRunning) => (false, None),
                Err(why) => (true, Some(why)),
            },
        };
        let inner = self.lock();
        Report {
            failure,
            running,
            cached: inner.live.clone(),
            owner: inner.owner,
        }
    }

    /// Ardia answered the last `hello` and zptah started it: what the conversation row shows.
    /// A lookup only, it never runs `ardia`.
    pub fn owned_and_up(&self) -> bool {
        let inner = self.lock();
        inner.owner == Owner::Zptah && inner.up && !inner.quitting
    }

    /// Whether the event stream is still being read (it ending stops the idle quit).
    pub fn watching(&self) -> bool {
        !self.lock().watch_lost
    }

    pub fn owner(&self) -> Owner {
        self.lock().owner
    }
    pub fn last_live(&self) -> Option<LiveInfo> {
        self.lock().live.clone()
    }

    // ---- the user takes the browser over ----

    /// Ardia answered and zptah started it: the launch filter opens (after a launch that did not
    /// answer in time it is still closed) and the event watcher runs.
    fn watch_if_ours(&self) {
        let blind = {
            let inner = self.lock();
            if inner.owner != Owner::Zptah {
                return;
            }
            inner.events_from_ms == u64::MAX
        };
        if blind {
            self.session_restored();
        }
        self.ensure_watcher();
    }

    /// Starts reading `ardia events`, only once Ardia has answered (before that the command
    /// exits at once) and zptah owns it. One watcher per launch; a stream that ends while Ardia
    /// is still up is started again a few times before the idle quit is given up.
    fn ensure_watcher(&self) {
        let generation = {
            let mut inner = self.lock();
            if inner.watch_running {
                return;
            }
            // `watch_lost` stays: a restarted stream does not prove the user is watched again,
            // only a confirmed closed Ardia (`lose_ardia`) or a new launch resets it.
            inner.watch_running = true;
            inner.watch_generation += 1;
            inner.watch_generation
        };
        let me = self.me.clone();
        std::thread::spawn(move || Self::watch_loop(me, generation));
    }

    fn watch_loop(me: Weak<Controller>, generation: u64) {
        let args: Vec<String> = ["events", "app.activated", "window.opened", "--json"]
            .into_iter()
            .map(String::from)
            .collect();
        let mut failures = 0u32;
        loop {
            let Some(this) = me.upgrade() else {
                return;
            };
            if this.lock().watch_generation != generation {
                return;
            }
            let started = std::time::Instant::now();
            match this.cli.runner().watch(&args) {
                Ok(mut stream) => {
                    {
                        let mut inner = this.lock();
                        if inner.watch_generation != generation {
                            // Stopped while the command started: the stream drops (and ends it).
                            return;
                        }
                        inner.watcher_stop = Some(stream.stopper());
                    }
                    // Not held while the read blocks: the app dropping the controller ends it.
                    drop(this);
                    while let Some(line) = LineStream::next_line(&mut *stream) {
                        let Some(this) = me.upgrade() else {
                            return;
                        };
                        if this.lock().watch_generation != generation {
                            return;
                        }
                        this.note_event(&line);
                    }
                }
                Err(_) => drop(this),
            }
            let Some(this) = me.upgrade() else {
                return;
            };
            if this.lock().watch_generation != generation {
                return;
            }
            // The stream ended. Ardia gone: ownership resets when the next check sees it closed.
            if matches!(this.hello(), Err(Failure::Unreachable(_))) {
                let mut inner = this.lock();
                if inner.watch_generation == generation {
                    inner.watch_running = false;
                }
                return;
            }
            if started.elapsed() > Duration::from_secs(30) {
                failures = 0;
            }
            failures += 1;
            if failures >= WATCH_RETRIES {
                // Ardia is up with nobody watching for the user: no idle quit until it is closed.
                let mut inner = this.lock();
                if inner.watch_generation == generation {
                    inner.watch_lost = true;
                    inner.watch_running = false;
                }
                return;
            }
            let pause = this.poll_every * failures;
            drop(this);
            std::thread::sleep(pause);
        }
    }

    /// One line of the event stream. An event of zptah's own doing (a call in flight, the quiet
    /// moment after one, the restore grace after a launch) is not the user: when Ardia is zptah's
    /// the window is hidden again and the focus goes back, because it can show after the call
    /// that caused it returned.
    pub(super) fn note_event(&self, line: &str) {
        let Some(kind) = takeover_kind(line) else {
            return;
        };
        let now = self.now();
        let (ours_doing, restore_to, was_active, taken) = {
            let inner = self.lock();
            let grace = match kind {
                "app.activated" => now < inner.events_from_ms,
                _ => now < inner.windows_from_ms,
            };
            (
                grace || inner.focus_guards > 0 || now < inner.quiet_until_ms,
                inner.restore_to,
                inner.was_active_at_start,
                inner.takeover,
            )
        };
        if ours_doing && taken {
            // The user already took Ardia: nothing of ours to put right.
        } else if ours_doing {
            // The window and the activation of one doing come as two events: once it was put
            // right, the second one is covered too.
            if self.reconcile(true, &restore_to, Some(was_active)) {
                let mut inner = self.lock();
                inner.quiet_until_ms = inner.quiet_until_ms.max(now + QUIET_AFTER_MS);
            }
        } else {
            self.note_user_event();
        }
    }

    /// The user brought Ardia forward or opened a window in it: it is theirs now.
    pub fn note_user_event(&self) {
        let mut inner = self.lock();
        inner.takeover = true;
        if inner.owner == Owner::Zptah {
            inner.owner = Owner::User;
        }
    }

    // ---- activity and idle quit ----

    /// A tool call starts: Ardia is in use until the guard drops. Waits while an idle quit or a
    /// Quit is running (the call then finds Ardia closed and starts it again). The wait is [`QUIT_WAIT`]:
    /// longer than a quit takes (the platform's quit, then at most `launch_wait` for Ardia to go),
    /// and inside the work budget of a call. A call that stops waiting still can not launch
    /// during the quit: the launch takes the lock the quit holds.
    pub fn begin_call(self: &Arc<Self>, turn: &str) -> CallGuard {
        let mut inner = self.lock();
        let mut waited = 0;
        let polls = (QUIT_WAIT.as_millis() / 500) as u32;
        while inner.quitting && waited < polls {
            // A call has a work budget: it does not wait for a quit longer than that. It then
            // goes on without the wait; a launch still waits for the quit (the launch lock).
            let slice = match super::budget::available() {
                Some(left) if left.is_zero() => break,
                Some(left) => left.min(Duration::from_millis(500)),
                None => Duration::from_millis(500),
            };
            inner = self
                .quit_done
                .wait_timeout(inner, slice)
                .unwrap_or_else(|e| e.into_inner())
                .0;
            waited += 1;
        }
        inner.in_flight += 1;
        inner.busy.insert(turn.to_owned());
        inner.last_activity_ms = self.now();
        CallGuard {
            controller: self.clone(),
        }
    }
    /// A Mono turn starts or ends: it no longer counts as using the browser.
    pub fn turn_ended(&self, turn: &str) {
        let mut inner = self.lock();
        // Only a turn that used the browser counts as activity: a habit that never browsed must
        // not keep Ardia open.
        if inner.busy.remove(turn) {
            inner.last_activity_ms = self.now();
        }
    }

    /// One look at the idle rule. Returns what it did.
    pub fn idle_tick(&self) -> IdleOutcome {
        let minutes = {
            let inner = self.lock();
            if inner.owner != Owner::Zptah || inner.takeover || inner.watch_lost {
                return IdleOutcome::NotOurs;
            }
            if inner.idle_minutes == 0 {
                return IdleOutcome::Disabled;
            }
            inner.idle_minutes
        };
        {
            let inner = self.lock();
            if inner.in_flight > 0 || !inner.busy.is_empty() {
                return IdleOutcome::Busy;
            }
        }
        if !self.is_idle(minutes) {
            return IdleOutcome::Waiting;
        }
        // Ardia shown by the user, or one that can not be read, is the user's.
        if self.platform.is_hidden() != Some(true) {
            self.lock().owner = Owner::User;
            return IdleOutcome::NotOurs;
        }
        // Ardia asks before quitting: the user chose that, so it is theirs. When the setting can
        // not be read, nothing is quit.
        match self
            .cli
            .call("settings.get", &json!({"keys": ["warnBeforeQuitting"]}))
        {
            Ok(settings) if settings["warnBeforeQuitting"] == true => {
                self.lock().owner = Owner::User;
                return IdleOutcome::NotOurs;
            }
            Ok(_) => {}
            Err(_) => return IdleOutcome::Waiting,
        }
        match self.quit(Some(minutes)) {
            Ok(()) => IdleOutcome::Quit,
            Err(QuitRefused::Busy) => IdleOutcome::Busy,
            Err(_) => IdleOutcome::Waiting,
        }
    }

    /// No call in flight, no turn that used the browser, and quiet for `minutes`.
    fn is_idle(&self, minutes: u32) -> bool {
        let inner = self.lock();
        Self::idle_in(&inner, self.now(), minutes)
    }
    fn idle_in(inner: &Inner, now: u64, minutes: u32) -> bool {
        inner.in_flight == 0
            && inner.busy.is_empty()
            && now.saturating_sub(inner.last_activity_ms) >= u64::from(minutes) * 60_000
    }

    /// Closes the session tabs and quits Ardia, at once. Only an Ardia zptah started.
    pub fn quit_now(&self) -> Result<(), String> {
        self.quit(None).map_err(|why| match why {
            QuitRefused::NotOurs => {
                "Ardia was not started by zptah, so zptah does not quit it.".to_owned()
            }
            QuitRefused::Busy => "Ardia is in use right now.".to_owned(),
            QuitRefused::Failed(why) => why,
        })
    }

    /// The one quit. With `idle: Some(minutes)` the idle rule is checked again under the lock,
    /// right before `quitting` is set, so a call that started meanwhile is never cut off; a call
    /// that starts later waits for the quit to end.
    fn quit(&self, idle: Option<u32>) -> Result<(), QuitRefused> {
        let _one = self.launch_lock.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut inner = self.lock();
            if inner.owner != Owner::Zptah {
                return Err(QuitRefused::NotOurs);
            }
            if let Some(minutes) = idle {
                if inner.takeover || !Self::idle_in(&inner, self.now(), minutes) {
                    return Err(QuitRefused::Busy);
                }
            }
            inner.quitting = true;
        }
        let result = self.quit_locked();
        self.lock().quitting = false;
        self.quit_done.notify_all();
        result.map_err(QuitRefused::Failed)
    }
    /// Asks the platform to quit first (like [`Controller::shutdown`]), so the whole quit stays
    /// below `begin_call`'s wait: nothing here runs `ardia` per tab. The tabs zptah opened stay in
    /// the tab file (Ardia restores them) and the next live check closes them.
    fn quit_locked(&self) -> Result<(), String> {
        self.platform.quit()?;
        // Ardia needs a few seconds to go (about 7 s measured): wait, so a late `hello` is not
        // mistaken for a user's Ardia. Bounded by `launch_wait`.
        let started = std::time::Instant::now();
        while started.elapsed() < self.launch_wait {
            if matches!(self.hello(), Err(Failure::Unreachable(_))) {
                break;
            }
            std::thread::sleep(self.poll_every);
        }
        self.forget_sessions();
        self.lose_ardia();
        Ok(())
    }

    /// Ardia was quit: its tabs can not be used until they were looked at in the next one
    /// (`cleanup_due`). They stay in the tab file.
    fn forget_sessions(&self) {
        let mut inner = self.lock();
        let ending = std::mem::take(&mut inner.pending_end);
        // Every tab is looked at again (`look_at_old_tabs`): taken back or closed.
        for entry in inner.book.values_mut() {
            entry.confirmed = false;
            entry.ended |= entry.closing.take().is_some() || ending.contains(&entry.session);
        }
        inner.sessions.clear();
        inner.popups.clear();
        inner.session_monos.clear();
        inner.cleanup_due = true;
        inner.session_used.clear();
        inner.groups.clear();
        save_tabs(&inner);
    }

    /// The app quits. An Ardia zptah started is asked to quit first (instant): its tabs stay in
    /// the tab file and are closed at the next live check, because Ardia restores them. An Ardia
    /// that is the user's keeps running, so zptah closes its own tabs there, one by one, until
    /// `deadline`. The caller bounds the whole call.
    pub fn shutdown(&self, deadline: std::time::Instant) {
        let (stop, ours) = {
            let mut inner = self.lock();
            inner.watch_generation += 1;
            inner.watch_running = false;
            (
                inner.watcher_stop.take(),
                inner.owner == Owner::Zptah && !inner.takeover,
            )
        };
        if let Some(stop) = stop {
            stop();
        }
        if ours && self.platform.is_hidden() == Some(true) {
            let _ = self.platform.quit();
            return;
        }
        // Never one the user took over; when that is not known, the next run looks first.
        if self.book().iter().any(|e| e.confirmed) && self.let_go_of_users_tabs().is_err() {
            return;
        }
        for session in self.sessions() {
            for popup in self.session_popups(&session, None) {
                if std::time::Instant::now() >= deadline {
                    return;
                }
                if let Err(Failure::Unreachable(_)) = self.close_popup(&session, &popup.target) {
                    return;
                }
            }
            for id in self.session_tabs(&session) {
                if std::time::Instant::now() >= deadline {
                    return;
                }
                // One that Ardia refuses to close stays in the file; the others are still closed.
                match self.close_tab(&session, &id) {
                    Ok(()) | Err(Failure::Refused { .. }) => {}
                    Err(_) => return,
                }
            }
        }
        let free = self.book().into_iter().filter(|e| e.free && e.confirmed);
        for entry in free {
            if std::time::Instant::now() >= deadline || self.close_booked(&entry.id).is_err() {
                return;
            }
        }
    }

    // ---- tabs zptah opened ----

    pub fn add_tab(&self, session: &str, mono_id: &str, profile: &str, id: &str) {
        let now = self.now();
        let mut inner = self.lock();
        inner
            .session_monos
            .insert(session.to_owned(), mono_id.to_owned());
        let tabs = inner.sessions.entry(session.to_owned()).or_default();
        if !tabs.iter().any(|(t, _)| t == id) {
            tabs.push((id.to_owned(), profile.to_owned()));
        }
        inner.persisted.insert(id.to_owned());
        inner.book.insert(
            id.to_owned(),
            TabEntry {
                id: id.to_owned(),
                profile: profile.to_owned(),
                owner: mono_id.to_owned(),
                session: session.to_owned(),
                opened_ms: now,
                used_ms: now,
                confirmed: true,
                ..TabEntry::default()
            },
        );
        save_tabs(&inner);
    }
    /// Forgets a tab of `session` that Ardia no longer has.
    pub fn remove_tab(&self, session: &str, id: &str) {
        let mut inner = self.lock();
        let others = inner
            .sessions
            .iter()
            .any(|(name, tabs)| name != session && tabs.iter().any(|(t, _)| t == id));
        if others {
            return;
        }
        inner.forget_tab(id);
        save_tabs(&inner);
    }
    /// Every tab zptah opened for `session`, in any profile, oldest first (what ending the
    /// session closes).
    pub fn session_tabs(&self, session: &str) -> Vec<String> {
        self.lock()
            .sessions
            .get(session)
            .map(|tabs| tabs.iter().map(|(t, _)| t.clone()).collect())
            .unwrap_or_default()
    }
    /// The profile zptah opened `id` in, when it is a tab of `session`.
    pub fn tab_profile(&self, session: &str, id: &str) -> Option<String> {
        self.lock()
            .sessions
            .get(session)
            .and_then(|tabs| tabs.iter().find(|(t, _)| t == id))
            .map(|(_, p)| p.clone())
    }
    /// The tabs zptah opened for `session` in `profile`: the only ones it may use.
    pub fn session_tabs_in(&self, session: &str, profile: &str) -> Vec<String> {
        self.lock()
            .sessions
            .get(session)
            .map(|tabs| {
                tabs.iter()
                    .filter(|(_, p)| p == profile)
                    .map(|(t, _)| t.clone())
                    .collect()
            })
            .unwrap_or_default()
    }
    pub fn owns_tab(&self, session: &str, profile: &str, id: &str) -> bool {
        self.lock()
            .sessions
            .get(session)
            .is_some_and(|tabs| tabs.iter().any(|(t, p)| t == id && p == profile))
    }
    /// The sessions that have tabs or popups.
    pub fn sessions(&self) -> Vec<String> {
        let inner = self.lock();
        let all: BTreeSet<&String> = inner.sessions.keys().chain(inner.popups.keys()).collect();
        all.into_iter().cloned().collect()
    }
    /// Ends every session of one Mono (its browser was turned off, its profile changed or it was
    /// removed): closes the tabs zptah opened and releases the holds. `profile: Some(old)` closes
    /// only the tabs of that profile (a profile change: tabs of the new one stay), `None` closes
    /// them all. It needs no upstream, so it works after the gate and the upstream are gone.
    pub fn end_mono(&self, mono_id: &str, profile: Option<&str>) {
        let sessions: Vec<String> = {
            let inner = self.lock();
            inner
                .session_monos
                .iter()
                .filter(|(session, mono)| mono.as_str() == mono_id && inner.has_tabs(session))
                .map(|(session, _)| session.clone())
                .collect()
        };
        for session in sessions {
            self.end_session_in(&session, profile, false);
        }
        // Free tabs, and those of an earlier run nobody looked at yet, are in no session.
        let loose: Vec<TabEntry> = self
            .book()
            .into_iter()
            .filter(|e| e.owner == mono_id && profile.is_none_or(|p| e.profile == p))
            .filter(|e| e.closing.is_none() && (e.free || !e.confirmed))
            .collect();
        let (seen, unseen): (Vec<_>, Vec<_>) = loose.into_iter().partition(|e| e.confirmed);
        let ids = |list: Vec<TabEntry>| list.into_iter().map(|e| e.id).collect::<Vec<_>>();
        let (seen, unseen) = (ids(seen), ids(unseen));
        if !unseen.is_empty() {
            self.mark_ended(&unseen);
        }
        if !seen.is_empty() {
            self.close_if_still_ours(&seen);
        }
    }
    /// [`Controller::end_mono`] on a thread, so a caller on the UI thread never waits for `ardia`.
    pub fn end_mono_in_background(&self, mono_id: &str, profile: Option<&str>) {
        if let Some(me) = self.me.upgrade() {
            let mono_id = mono_id.to_owned();
            let profile = profile.map(str::to_owned);
            std::thread::spawn(move || me.end_mono(&mono_id, profile.as_deref()));
        }
    }
    /// Closes one tab zptah opened. A tab Ardia no longer has counts as closed. One that stays
    /// open is an `Err(Refused)`: no call uses it any more, and its close is tried again later
    /// ([`Controller::book_tick`]).
    pub fn close_tab(&self, session: &str, id: &str) -> Result<(), Failure> {
        if !self.session_tabs(session).iter().any(|t| t == id) {
            return Ok(());
        }
        self.close_booked(id)
    }

    /// Ends one browse session: releases its holds and closes the tabs zptah opened for it.
    pub fn end_session(&self, session: &str) {
        self.end_session_in(session, None, false);
    }

    /// [`Controller::end_session`] that also unbinds the browse session and releases its holds
    /// when `release` is set, even if zptah opened no tab for it (it only worked in the user's
    /// own tab, which is never closed).
    pub fn end_session_releasing(&self, session: &str, release: bool) {
        self.end_session_in(session, None, release);
    }

    /// The tabs of `session` in `profile` (`None`: any profile).
    fn tabs_to_end(&self, session: &str, profile: Option<&str>) -> Vec<String> {
        match profile {
            Some(profile) => self.session_tabs_in(session, profile),
            None => self.session_tabs(session),
        }
    }

    /// [`Controller::end_session`], limited to one profile's tabs when `profile` is given. A tab
    /// opened while this runs is closed too: the tabs are read again after each round, a few
    /// rounds at most.
    fn end_session_in(&self, session: &str, profile: Option<&str>, release: bool) {
        // What an earlier run left of it is closed once Ardia was looked at.
        let unseen: Vec<String> = self
            .book()
            .into_iter()
            .filter(|e| e.session == session && !e.confirmed && e.closing.is_none())
            .filter(|e| profile.is_none_or(|p| e.profile == p))
            .map(|e| e.id)
            .collect();
        if !unseen.is_empty() {
            self.mark_ended(&unseen);
        }
        let mut tabs = self.tabs_to_end(session, profile);
        let has_popups = !self.session_popups(session, profile).is_empty();
        if tabs.is_empty() && !has_popups && !(release && profile.is_none()) {
            return;
        }
        // The popups first: the browse session that closes them is still there.
        let popups_closed = self.close_popups(session, profile);
        // The browse session and its holds go only when the whole session ends: a profile change
        // leaves the new profile's tabs working.
        if profile.is_none() {
            let _ = self.cli.browse(session, &["close"], &[]);
            self.release_hold(session);
        }
        // One the user pinned or moved out of the group is theirs now. When that can not be told,
        // nothing is closed yet: the session is ended again at the next good check or sweep.
        if !tabs.is_empty() {
            if self.let_go_of_users_tabs().is_err() {
                if profile.is_none() {
                    self.lock().pending_end.insert(session.to_owned());
                } else {
                    self.mark_ended(&tabs);
                }
                return;
            }
            tabs = self.tabs_to_end(session, profile);
        }
        for _ in 0..MAX_END_ROUNDS {
            for id in &tabs {
                let closed = self.close_tab(session, id);
                // One that stays open is tried again on its own: the others still close.
                if !matches!(closed, Ok(()) | Err(Failure::Refused { .. })) {
                    // Ardia is gone: the ids stay in the file, and the session is ended again at
                    // the next good check or sweep (never left open for good).
                    if profile.is_none() {
                        self.lock().pending_end.insert(session.to_owned());
                    }
                    return;
                }
            }
            tabs = self.tabs_to_end(session, profile);
            if tabs.is_empty() {
                break;
            }
        }
        let mut inner = self.lock();
        if inner.sessions.get(session).is_some_and(|t| t.is_empty()) {
            inner.sessions.remove(session);
        }
        let tabs_left = inner.sessions.get(session).is_some_and(|t| !t.is_empty());
        if profile.is_none() && (!popups_closed || tabs_left) {
            // One is still open: the session is ended again at the next good check or sweep.
            inner.pending_end.insert(session.to_owned());
        } else if profile.is_none() {
            inner.pending_end.remove(session);
            inner.session_used.remove(session);
        }
    }

    /// Closes every tab zptah opened, in every session.
    pub fn close_all_tabs(&self) {
        for session in self.sessions() {
            self.end_session(&session);
        }
    }
}

/// What one [`Controller::idle_tick`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleOutcome {
    /// Ardia is closed, or it is the user's.
    NotOurs,
    Disabled,
    /// A tool call or a Mono turn that used the browser is running.
    Busy,
    /// Not idle long enough yet.
    Waiting,
    Quit,
}

/// The name of an `ardia events` line that means the user is at the browser.
fn takeover_kind(line: &str) -> Option<&'static str> {
    let event = serde_json::from_str::<Value>(line).ok()?;
    match event["event"].as_str()? {
        "app.activated" => Some("app.activated"),
        "window.opened" => Some("window.opened"),
        _ => None,
    }
}
/// An `ardia events` line that means the user is at the browser.
pub fn is_takeover_event(line: &str) -> bool {
    takeover_kind(line).is_some()
}

/// Why a quit did not run.
enum QuitRefused {
    NotOurs,
    Busy,
    Failed(String),
}

/// A short tag of the instance's state file path (its data folder).
fn instance_tag(path: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(path.to_string_lossy().as_bytes());
    digest.iter().take(3).map(|b| format!("{b:02x}")).collect()
}

/// Writes the tab book through a temporary file, so a crash never leaves half a file.
fn save_tabs(inner: &Inner) {
    let Some(path) = &inner.state_file else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tabs: Vec<&String> = inner.persisted.iter().collect();
    // `tabs` stays complete, so an older app still closes them.
    let book: Vec<&TabEntry> = inner.book.values().collect();
    let text = json!({"tabs": tabs, "book": book}).to_string();
    let temp = path.with_extension("json.tmp");
    if std::fs::write(&temp, text).is_ok() {
        let _ = std::fs::rename(&temp, path);
    }
}

/// The idle quit minutes saved in the store (`native_settings`), or the default.
pub fn idle_minutes_in(database: &std::path::Path) -> u32 {
    rusqlite::Connection::open_with_flags(database, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .ok()
        .and_then(|conn| {
            conn.query_row(
                "SELECT value FROM native_settings WHERE key=?1",
                [IDLE_SETTING_KEY],
                |r| r.get::<_, String>(0),
            )
            .ok()
        })
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(DEFAULT_IDLE_MINUTES)
}

// ---- the app's controller ----

static PLATFORM: OnceLock<Arc<dyn Platform>> = OnceLock::new();
static CONTROLLER: OnceLock<Arc<Controller>> = OnceLock::new();

/// The app gives the platform that can quit and hide Ardia (macOS: through AppKit, which needs
/// no Apple Events permission). Call it before the first use of [`controller`].
pub fn set_platform(platform: Arc<dyn Platform>) {
    let _ = PLATFORM.set(platform);
}

/// The one of [`controller`], when something made it.
pub fn running_controller() -> Option<Arc<Controller>> {
    CONTROLLER.get().cloned()
}

/// The process-wide controller: the real `ardia` command, the platform, and a thread that applies
/// the idle quit.
pub fn controller() -> &'static Arc<Controller> {
    CONTROLLER.get_or_init(|| {
        let platform = PLATFORM
            .get()
            .cloned()
            .unwrap_or_else(|| Arc::new(RealPlatform));
        let controller = Controller::new(
            Arc::new(ProcessRunner::real()),
            platform,
            Arc::new(crate::time::now_ms),
            LAUNCH_WAIT,
            Duration::from_millis(400),
        );
        let weak = Arc::downgrade(&controller);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(15));
            let Some(controller) = weak.upgrade() else {
                return;
            };
            controller.idle_tick();
            controller.sweep_stale_sessions();
            controller.book_tick();
            controller.update_tick();
        });
        controller
    })
}

/// The app starts: when an earlier run left tabs, they are looked at as soon as Ardia answers,
/// without waiting for a browser call. Nothing happens when the file lists none. Ardia is never
/// started for it.
pub fn resume(file: PathBuf, database: PathBuf) {
    if tab_book::load(&file).0.is_empty() {
        return;
    }
    let controller = controller();
    controller.set_database(database);
    controller.set_state_file(file);
}

/// The app is quitting: closes the tabs zptah opened and quits an Ardia zptah started, waiting at
/// most `limit`. Does nothing when Ardia was never used in this run.
pub fn shutdown(limit: Duration) {
    let Some(controller) = CONTROLLER.get().cloned() else {
        return;
    };
    let (done, wait) = std::sync::mpsc::channel();
    let deadline = std::time::Instant::now() + limit;
    std::thread::spawn(move || {
        controller.shutdown(deadline);
        let _ = done.send(());
    });
    let _ = wait.recv_timeout(limit);
}

/// Marks a call that may show a window of Ardia as running; panic-safe. The quiet moment after it
/// starts when it drops.
struct FocusGuard<'a> {
    controller: &'a Controller,
}

impl<'a> FocusGuard<'a> {
    fn new(controller: &'a Controller) -> Self {
        controller.lock().focus_guards += 1;
        Self { controller }
    }
}

impl Drop for FocusGuard<'_> {
    fn drop(&mut self) {
        let mut inner = self.controller.lock();
        inner.focus_guards = inner.focus_guards.saturating_sub(1);
        inner.quiet_until_ms = inner
            .quiet_until_ms
            .max(self.controller.now() + QUIET_AFTER_MS);
    }
}

impl Controller {
    /// How many calls that may show a window are running (tests).
    #[cfg(test)]
    pub(super) fn focus_guards(&self) -> usize {
        self.lock().focus_guards
    }
}
