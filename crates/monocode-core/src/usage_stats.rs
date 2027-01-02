//! Anonymous usage counts: which features people and their Monos use.
//!
//! The rules (docs/usage-statistics.md):
//! - Off until the user agrees. Off means no request, and the local counts are deleted.
//! - The list of events and properties is closed. Every property is an enum or a name from a
//!   fixed table, so there is no way to put text of the user's into an event: no message, prompt,
//!   file name, path, project, repository, branch, Mono or account name, email, URL, host, error
//!   text or session id.
//! - Counted here, sent as one number per feature per day, in ranges.
//! - Nothing is recorded from the browser code path.
//! - Without a project key and host in the build, in a development build, or with
//!   `DO_NOT_TRACK=1`, all of this is inactive.

use serde::{de::Error as _, Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{json, Map, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[cfg(test)]
mod tests;

/// The file of the consent, the install id and the counts not yet sent, in the data folder.
pub const FILE: &str = "usage-stats.json";
/// Days of counts kept while they wait to be sent; older ones are dropped.
const MAX_DAYS: u32 = 14;
/// Different things counted in one day; more are dropped.
const MAX_PER_DAY: usize = 100;
/// The request, connect included.
const TIMEOUT: Duration = Duration::from_secs(5);
/// The first send waits this long, so it never competes with the start of the app.
const FIRST_SEND: Duration = Duration::from_secs(90);
const SEND_EVERY: Duration = Duration::from_secs(60 * 60);

/// A name from a fixed table of the app. It cannot hold anything else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name(&'static str);

impl Name {
    pub fn as_str(self) -> &'static str {
        self.0
    }
    fn find(table: &[&'static str], value: &str) -> Option<Self> {
        table
            .iter()
            .find(|name| **name == value)
            .map(|name| Self(name))
    }
    /// An app action a Mono called. Browser and vault actions are not in the table.
    pub fn action(value: &str) -> Option<Self> {
        Self::find(ACTIONS, value)
    }
    /// One of the app's own slash commands. A skill or a user's command is not counted.
    pub fn command(value: &str) -> Option<Self> {
        crate::slash_commands::BUILTINS
            .iter()
            .find(|builtin| builtin.id == value)
            .map(|builtin| Self(builtin.id))
    }
    /// A Settings page id.
    pub fn page(value: &str) -> Option<Self> {
        Self::find(PAGES, value)
    }
}

impl Serialize for Name {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

impl<'de> Deserialize<'de> for Name {
    /// Reads only names that are in one of the tables, so an edited file cannot add any.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::action(&text)
            .or_else(|| Self::command(&text))
            .or_else(|| Self::page(&text))
            .ok_or_else(|| D::Error::custom("unknown name"))
    }
}

/// The app actions that are counted, by name.
pub const ACTIONS: &[&str] = &[
    "models.list",
    "accounts.list",
    "usage.recent",
    "projects.list",
    "projects.add",
    "sessions.list",
    "sessions.read",
    "sessions.start",
    "sessions.send",
    "sessions.draft",
    "sessions.stop",
    "sessions.answer",
    "sessions.archive",
    "sessions.delete",
    "sessions.pullEvidence",
    "sessions.moveToCloud",
    "sessions.moveToLocal",
    "sessions.moveStatus",
    "sessions.cancelMove",
    "folders.list",
    "folders.move",
    "worktrees.list",
    "worktrees.create",
    "cloud.list",
    "cloud.status",
    "cloud.create",
    "cloud.stop",
    "cloud.resume",
    "cloud.delete",
    "terminals.list",
    "terminals.open",
    "terminals.send",
    "terminals.read",
    "terminals.stop",
    "terminals.close",
    "terminals.layout",
    "notes.list",
    "notes.read",
    "notes.write",
    "artifacts.list",
    "artifacts.read",
    "artifacts.write",
    "soul.read",
    "soul.update",
    "checkpoint.read",
    "checkpoint.write",
    "playbook.read",
    "memory.read",
    "memory.search",
    "memory.add",
    "memory.replace",
    "memory.remove",
    "memory.review",
    "recall.search",
    "habits.list",
    "habits.add",
    "habits.update",
    "habits.run",
    "habits.remove",
    "habits.export",
    "habits.import",
    "monos.list",
    "monos.send",
    "slack.send",
    "slack.config",
    "slack.read_thread",
    "slack.list_channels",
    "slack.wait_reply",
    "chat.card",
    "app.update",
    "chief.overview",
    "chief.desktops",
    "chief.readSession",
    "chief.commands",
    "chief.propose",
    "chief.proposeStart",
    "chief.digest",
    "chief.cancel",
    "board.list",
    "board.add",
    "board.update",
    "board.done",
    "workflows.list",
    "workflows.guide",
    "workflows.get",
    "workflows.add",
    "workflows.validate",
    "workflows.update",
    "workflows.setInputs",
    "workflows.run",
    "workflows.runs",
    "workflows.stop",
    "workflows.pause",
    "workflows.resume",
    "workflows.resumeRun",
    "workflows.remove",
    "workflows.export",
    "workflows.import",
    "today.list",
    "today.sync",
    "today.add",
    "today.update",
    "today.note",
    "today.editNote",
    "today.deleteNote",
    "today.complete",
    "today.dismiss",
    "today.snooze",
    "today.sources",
    "today.statuses",
    "today.tags",
];

/// The Settings page ids that are counted (`zptah_base::prefs::Section::id`). The browser pages
/// and the Vault are left out on purpose.
pub const PAGES: &[&str] = &[
    "general",
    "privacy",
    "remote",
    "devices",
    "appearance",
    "keybindings",
    "chat",
    "editor",
    "providers",
    "mcp",
    "skills",
    "monos",
    "chief",
    "integrations",
    "projects",
    "advanced",
];

/// Who did it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    Person,
    Mono,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Harness {
    Codex,
    Claude,
    Cursor,
    Grok,
    OpenCode,
    Antigravity,
    Pi,
    Omp,
    Fx,
    Hermes,
    Devin,
}

impl From<crate::provider::Kind> for Harness {
    fn from(kind: crate::provider::Kind) -> Self {
        use crate::provider::Kind;
        match kind {
            Kind::Codex => Self::Codex,
            Kind::Claude => Self::Claude,
            Kind::Cursor => Self::Cursor,
            Kind::Grok => Self::Grok,
            Kind::OpenCode => Self::OpenCode,
            Kind::Antigravity => Self::Antigravity,
            Kind::Pi => Self::Pi,
            Kind::Omp => Self::Omp,
            Kind::Fx => Self::Fx,
            Kind::Hermes => Self::Hermes,
            Kind::Devin => Self::Devin,
        }
    }
}

/// Where a session runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Local,
    Worktree,
    Codespace,
    Sandbox,
    /// The user's own machine over SSH.
    Machine,
}

/// What started a workflow run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Manual,
    Schedule,
    Event,
    Mono,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitKind {
    Commit,
    Push,
    PullRequest,
}

/// Something optional that is set up, counted once on each day it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    Slack,
    Dot,
    Phone,
}

/// Every event that can be sent. Adding one is a change to docs/usage-statistics.md too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    AppOpened,
    SessionStarted { harness: Harness, place: Place },
    MonoCreated,
    MonoMessage,
    HabitRun,
    WorkflowRun { trigger: Trigger },
    AppAction { action: Name },
    SlashCommand { command: Name },
    SettingsOpened { page: Name },
    TerminalOpened,
    GitAction { kind: GitKind },
    FeatureOn { feature: Feature },
    UpdateInstalled,
}

/// The range a daily count falls in.
pub fn bucket(count: u32) -> &'static str {
    match count {
        0 | 1 => "1",
        2..=5 => "2-5",
        6..=20 => "6-20",
        21..=100 => "21-100",
        _ => "101+",
    }
}

/// Days since 1970-01-01, UTC.
pub fn today() -> u32 {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    (seconds / 86_400) as u32
}

/// Noon of that day: an event carries its day and no time of day.
fn timestamp(day: u32) -> String {
    chrono::DateTime::from_timestamp(i64::from(day) * 86_400 + 43_200, 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    #[default]
    Unasked,
    Agreed,
    Declined,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Count {
    day: u32,
    /// The version of the app that counted it.
    version: String,
    actor: Actor,
    #[serde(flatten)]
    event: Event,
    count: u32,
}

#[derive(Default, Serialize)]
struct State {
    consent: Consent,
    #[serde(skip_serializing_if = "Option::is_none")]
    install_id: Option<String>,
    pending: Vec<Count>,
    /// The version that last ran with statistics on, to count an update.
    #[serde(skip_serializing_if = "Option::is_none")]
    last_version: Option<String>,
}

impl State {
    /// An entry that does not parse is dropped alone; a file that does not parse is "never asked".
    fn parse(text: &str) -> Self {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return Self::default();
        };
        Self {
            consent: serde_json::from_value(value["consent"].clone()).unwrap_or_default(),
            install_id: value["install_id"]
                .as_str()
                .filter(|id| uuid::Uuid::parse_str(id).is_ok())
                .map(str::to_owned),
            pending: value["pending"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| serde_json::from_value::<Count>(entry.clone()).ok())
                .filter(|entry| semver::Version::parse(&entry.version).is_ok())
                .collect(),
            last_version: value["last_version"].as_str().map(str::to_owned),
        }
    }
}

/// Why nothing can be counted or sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Inactive {
    /// The build has no PostHog project key and host.
    NoKey,
    /// A development or test build, or a run on development data.
    Development,
    DoNotTrack,
}

/// Where the counts go. Only a release build with a key has one.
#[derive(Clone, Debug)]
pub struct Config {
    key: String,
    host: String,
    version: String,
}

impl Config {
    /// The key and host the build was given (`ZPTAH_POSTHOG_KEY`, `ZPTAH_POSTHOG_HOST`).
    pub fn from_build(release_data: bool, version: &str) -> Result<Self, Inactive> {
        Self::resolve(
            option_env!("ZPTAH_POSTHOG_KEY"),
            option_env!("ZPTAH_POSTHOG_HOST"),
            cfg!(any(debug_assertions, test, feature = "test-support")) || !release_data,
            do_not_track(std::env::var("DO_NOT_TRACK").ok().as_deref()),
            version,
        )
    }

    fn resolve(
        key: Option<&str>,
        host: Option<&str>,
        development: bool,
        do_not_track: bool,
        version: &str,
    ) -> Result<Self, Inactive> {
        if do_not_track {
            return Err(Inactive::DoNotTrack);
        }
        let key = key.map(str::trim).filter(|key| !key.is_empty());
        let host = host
            .map(|host| host.trim().trim_end_matches('/'))
            .filter(|host| host.starts_with("https://"));
        let (Some(key), Some(host)) = (key, host) else {
            return Err(Inactive::NoKey);
        };
        if development {
            return Err(Inactive::Development);
        }
        Ok(Self {
            key: key.to_owned(),
            host: host.to_owned(),
            version: version.to_owned(),
        })
    }

    /// A config for a test, pointed at a local fake server.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(host: &str) -> Self {
        Self {
            key: "test-key".into(),
            host: host.into(),
            version: "0.0.0".into(),
        }
    }
}

/// `DO_NOT_TRACK` set to anything but empty, `0` or `false`.
pub fn do_not_track(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        let value = value.trim();
        !value.is_empty() && value != "0" && !value.eq_ignore_ascii_case("false")
    })
}

/// A batch taken out of the queue, ready to post.
pub struct Batch {
    url: String,
    body: String,
}

impl Batch {
    /// One attempt. A failed batch is gone: it is neither kept nor retried.
    pub fn send(self) -> bool {
        ureq::AgentBuilder::new()
            .timeout(TIMEOUT)
            .redirects(0)
            .build()
            .post(&self.url)
            .set("content-type", "application/json")
            .send_string(&self.body)
            .is_ok()
    }
}

/// The consent and the queue of one data folder.
pub struct Recorder {
    path: PathBuf,
    config: Result<Config, Inactive>,
    state: State,
}

impl Recorder {
    pub fn open(path: PathBuf, config: Result<Config, Inactive>) -> Self {
        let mut this = Self {
            path,
            config,
            state: State::default(),
        };
        this.reload();
        // Off for any reason (declined, no key, development, DO_NOT_TRACK): nothing stays behind.
        if !this.on() && (!this.state.pending.is_empty() || this.state.install_id.is_some()) {
            this.forget();
            this.save();
        }
        // A run that forgot under DO_NOT_TRACK kept the answer but not the id.
        if this.on() && this.state.install_id.is_none() {
            this.state.install_id = Some(uuid::Uuid::new_v4().to_string());
            this.save();
        }
        this.note_version(today());
        this
    }

    /// Reads the file again, so a second running app that turned statistics off is obeyed and
    /// its counts are not written over. A file that is gone is "never asked".
    fn reload(&mut self) {
        self.state = std::fs::read_to_string(&self.path)
            .map(|text| State::parse(&text))
            .unwrap_or_default();
    }

    /// Counts an update when the app that runs is not the one that ran before.
    fn note_version(&mut self, day: u32) {
        let Ok(version) = self.config.as_ref().map(|config| config.version.clone()) else {
            return;
        };
        if !self.on() || self.state.last_version.as_ref() == Some(&version) {
            return;
        }
        if self.state.last_version.replace(version).is_some() {
            self.add(Actor::Person, Event::UpdateInstalled, day);
        }
        self.save();
    }

    pub fn inactive(&self) -> Option<Inactive> {
        self.config.as_ref().err().copied()
    }
    pub fn consent(&self) -> Consent {
        self.state.consent
    }
    /// Counting and sending: the build can, and the user agreed.
    pub fn on(&self) -> bool {
        self.config.is_ok() && self.state.consent == Consent::Agreed
    }
    /// The question is shown once, and only by a build that could send.
    pub fn should_ask(&self) -> bool {
        self.config.is_ok() && self.state.consent == Consent::Unasked
    }

    /// The user's answer, or the Settings switch. Off deletes the counts and the install id, so
    /// turning it on again is a new install. Off works in every build; false means the choice
    /// could not be stored.
    pub fn set_agreed(&mut self, agreed: bool) -> bool {
        if agreed && self.config.is_err() {
            return true;
        }
        self.reload();
        if agreed {
            self.state.consent = Consent::Agreed;
            self.state
                .install_id
                .get_or_insert_with(|| uuid::Uuid::new_v4().to_string());
            self.note_version(today());
            return self.save();
        }
        self.state.consent = Consent::Declined;
        self.forget();
        if self.save() {
            return true;
        }
        // The old file may still say yes. Without it the next start asks again.
        let _ = std::fs::remove_file(self.path.with_extension("json.tmp"));
        match std::fs::remove_file(&self.path) {
            Ok(()) => true,
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        }
    }

    fn forget(&mut self) {
        self.state.pending.clear();
        self.state.install_id = None;
        self.state.last_version = None;
    }

    /// Adds one to today's count. Does nothing unless the user agreed.
    pub fn record(&mut self, actor: Actor, event: Event, day: u32) {
        self.reload();
        if self.add(actor, event, day) {
            self.save();
        }
    }

    fn add(&mut self, actor: Actor, event: Event, day: u32) -> bool {
        if !self.on() || self.state.install_id.is_none() {
            return false;
        }
        let Some(version) = self
            .config
            .as_ref()
            .ok()
            .map(|config| config.version.clone())
        else {
            return false;
        };
        self.state
            .pending
            .retain(|entry| entry.day.saturating_add(MAX_DAYS) > day);
        if let Some(entry) = self.state.pending.iter_mut().find(|entry| {
            entry.day == day
                && entry.actor == actor
                && entry.event == event
                && entry.version == version
        }) {
            // Opened and set up are daily yes or no, not something that happens many times.
            if matches!(event, Event::AppOpened | Event::FeatureOn { .. }) {
                return false;
            }
            entry.count = entry.count.saturating_add(1);
            return true;
        }
        if self.state.pending.iter().filter(|e| e.day == day).count() >= MAX_PER_DAY {
            return false;
        }
        self.state.pending.push(Count {
            day,
            version,
            actor,
            event,
            count: 1,
        });
        true
    }

    fn body<'a>(&self, config: &Config, entries: impl Iterator<Item = &'a Count>) -> Value {
        let id = self.state.install_id.clone().unwrap_or_default();
        let batch: Vec<Value> = entries
            .map(|entry| {
                let mut properties = match serde_json::to_value(entry.event) {
                    Ok(Value::Object(map)) => map,
                    _ => Map::new(),
                };
                let name = properties.remove("event").unwrap_or_default();
                for (key, value) in [
                    ("actor", json!(entry.actor)),
                    ("count", json!(bucket(entry.count))),
                    ("app_version", json!(entry.version)),
                    ("os", json!(std::env::consts::OS)),
                    ("arch", json!(std::env::consts::ARCH)),
                    ("surface", json!("desktop")),
                    ("$process_person_profile", json!(false)),
                    ("$ip", Value::Null),
                    ("$geoip_disable", json!(true)),
                ] {
                    properties.insert(key.into(), value);
                }
                json!({
                    "event": name,
                    "distinct_id": id,
                    "timestamp": timestamp(entry.day),
                    "properties": properties,
                })
            })
            .collect();
        json!({ "api_key": config.key, "batch": batch })
    }

    /// What is waiting to be sent, exactly as it would be posted. Today's counts are sent once the
    /// day is over.
    pub fn preview(&mut self) -> Option<String> {
        self.reload();
        let config = self.config.as_ref().ok()?;
        let now = today();
        let waiting: Vec<_> = self
            .state
            .pending
            .iter()
            .filter(|entry| entry.day.saturating_add(MAX_DAYS) > now)
            .collect();
        if !self.on() || waiting.is_empty() {
            return None;
        }
        serde_json::to_string_pretty(&self.body(config, waiting.into_iter())).ok()
    }

    /// Takes the finished days out of the queue. They leave the file before the request, so a
    /// failure drops them and nothing is ever sent twice.
    pub fn take_due(&mut self, today: u32) -> Option<Batch> {
        self.reload();
        if !self.on() || self.state.install_id.is_none() {
            return None;
        }
        let config = self.config.clone().ok()?;
        let (due, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.state.pending)
            .into_iter()
            .partition(|entry| entry.day < today);
        self.state.pending = keep;
        let recent: Vec<_> = due
            .iter()
            .filter(|entry| entry.day.saturating_add(MAX_DAYS) > today)
            .collect();
        if due.is_empty() {
            return None;
        }
        if !self.save() || recent.is_empty() {
            return None;
        }
        Some(Batch {
            url: format!("{}/batch/", config.host),
            body: self.body(&config, recent.into_iter()).to_string(),
        })
    }

    /// Written beside the old file and renamed over it. A failed write loses counts, which is fine.
    fn save(&self) -> bool {
        let Ok(text) = serde_json::to_string(&self.state) else {
            return false;
        };
        let new = self.path.with_extension("json.tmp");
        let stored =
            std::fs::write(&new, text).is_ok() && std::fs::rename(&new, &self.path).is_ok();
        if !stored {
            let _ = std::fs::remove_file(&new);
        }
        stored
    }
}

struct Global {
    recorder: Arc<Mutex<Recorder>>,
    on: Arc<AtomicBool>,
    /// Raised on every opt-out, so a count still queued from before is not kept.
    generation: Arc<AtomicU64>,
    queue: mpsc::SyncSender<Queued>,
}

type Queued = (u64, Actor, Event, u32);
/// Counts waiting for the writing thread; more are dropped.
const QUEUE: usize = 1024;

static GLOBAL: OnceLock<Global> = OnceLock::new();

/// Starts counting for this process. The file is written and requests are made on a thread of
/// their own, so nothing here delays the start, the quit or the UI.
pub fn install(recorder: Recorder) {
    let on = Arc::new(AtomicBool::new(recorder.on()));
    let active = recorder.inactive().is_none();
    let recorder = Arc::new(Mutex::new(recorder));
    let (queue, events) = mpsc::sync_channel(QUEUE);
    let generation = Arc::new(AtomicU64::new(0));
    let global = Global {
        recorder: recorder.clone(),
        on: on.clone(),
        generation: generation.clone(),
        queue,
    };
    if GLOBAL.set(global).is_err() || !active {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("usage-stats".into())
        .spawn(move || worker(recorder, generation, events, FIRST_SEND));
}

fn worker(
    recorder: Arc<Mutex<Recorder>>,
    generation: Arc<AtomicU64>,
    events: mpsc::Receiver<Queued>,
    first_send: Duration,
) {
    let mut next_send = std::time::Instant::now() + first_send;
    loop {
        let wait = next_send.saturating_duration_since(std::time::Instant::now());
        match events.recv_timeout(wait) {
            Ok(first) => {
                let Ok(mut recorder) = recorder.lock() else {
                    return;
                };
                recorder.reload();
                let current = generation.load(Ordering::SeqCst);
                let mut changed = false;
                for (queued, actor, event, day) in std::iter::once(first).chain(events.try_iter()) {
                    if queued == current {
                        changed |= recorder.add(actor, event, day);
                    }
                }
                if changed {
                    recorder.save();
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        if std::time::Instant::now() >= next_send {
            next_send = std::time::Instant::now() + SEND_EVERY;
            let batch = recorder
                .lock()
                .ok()
                .and_then(|mut recorder| recorder.take_due(today()));
            if let Some(batch) = batch {
                batch.send();
            }
        }
    }
}

/// Counts one use. Cheap and silent when usage statistics are off, so call sites do not ask.
pub fn record(actor: Actor, event: Event) {
    if let Some(global) = GLOBAL.get() {
        if global.on.load(Ordering::Relaxed) {
            let generation = global.generation.load(Ordering::SeqCst);
            let _ = global.queue.try_send((generation, actor, event, today()));
        }
    }
}

/// What Settings and the question show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Status {
    pub inactive: Option<Inactive>,
    pub consent: Consent,
}

impl Status {
    pub fn on(&self) -> bool {
        self.inactive.is_none() && self.consent == Consent::Agreed
    }
    pub fn should_ask(&self) -> bool {
        self.inactive.is_none() && self.consent == Consent::Unasked
    }
}

fn with<R>(action: impl FnOnce(&mut Recorder) -> R) -> Option<R> {
    let mut recorder = GLOBAL.get()?.recorder.lock().ok()?;
    Some(action(&mut recorder))
}

/// The state of this process; a process that never installed has no key.
pub fn status() -> Status {
    with(|recorder| Status {
        inactive: recorder.inactive(),
        consent: recorder.consent(),
    })
    .unwrap_or(Status {
        inactive: Some(Inactive::NoKey),
        consent: Consent::Unasked,
    })
}

pub fn set_agreed(agreed: bool) -> bool {
    let Some(global) = GLOBAL.get() else {
        return true;
    };
    // Stop counting before the counts are deleted, so none arrives after them.
    if !agreed {
        global.on.store(false, Ordering::Relaxed);
        global.generation.fetch_add(1, Ordering::SeqCst);
    }
    let result = with(|recorder| {
        let stored = recorder.set_agreed(agreed);
        // The app is open on the day the user agrees.
        recorder.record(Actor::Person, Event::AppOpened, today());
        (stored, recorder.on())
    });
    let (stored, on) = result.unwrap_or((false, false));
    global.on.store(on, Ordering::Relaxed);
    stored
}

pub fn preview() -> Option<String> {
    with(|recorder| recorder.preview()).flatten()
}
