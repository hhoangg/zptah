//! What the user chose for structured site reads (Settings > Browser > Site adapters): the
//! Mono's switch, which adapters and public channels run, the defaults of an adapter, and the
//! health each adapter last showed.
//!
//! A Mono keeps its own [`SiteRules`] (`MonoBrowser::site`, saved and synced with the roster like
//! the rest of its browser setting). One more set holds the choices "for all Monos"
//! ([`global_rules`]). A choice a Mono made wins over the global one, and a setting nobody
//! touched is on, as `site_read` was before this page existed.
use super::channels::{self, Tools};
use super::{
    check_items, default_fetcher, detect, extract_items, public_call, Adapter, ChannelKind,
    ErrorCode, Fetcher, Registry,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{Mutex, RwLock};

/// The key the global rules are saved under in the app's settings.
pub const GLOBAL_KEY: &str = "browser-site-rules";

/// The public channels a user can turn off: the site (the first part of a command) and the label
/// the page shows. A channel off means no read of that site goes out without a browser; its
/// browser channel, when the adapter has one, still runs.
pub const CHANNELS: [(&str, &str); 36] = [
    ("github", "GitHub"),
    ("youtube", "YouTube (yt-dlp)"),
    ("hn", "Hacker News"),
    ("arxiv", "arXiv"),
    ("reddit", "Reddit"),
    ("wikipedia", "Wikipedia"),
    ("stackoverflow", "Stack Overflow"),
    ("npm", "npm"),
    ("pypi", "PyPI"),
    ("crates", "crates.io"),
    ("lobsters", "Lobsters"),
    ("devto", "DEV"),
    ("bluesky", "Bluesky"),
    ("v2ex", "V2EX"),
    ("rubygems", "RubyGems"),
    ("packagist", "Packagist"),
    ("nuget", "NuGet"),
    ("homebrew", "Homebrew"),
    ("dockerhub", "Docker Hub"),
    ("goproxy", "Go module proxy"),
    ("maven", "Maven Central"),
    ("osv", "OSV.dev"),
    ("endoflife", "endoflife.date"),
    ("flathub", "Flathub"),
    ("hf", "Hugging Face"),
    ("wikidata", "Wikidata"),
    ("dictionary", "Dictionary (Free Dictionary API)"),
    ("mdn", "MDN Web Docs"),
    ("openalex", "OpenAlex"),
    ("semanticscholar", "Semantic Scholar"),
    ("archive", "Internet Archive"),
    ("tvmaze", "TVmaze"),
    ("wttr", "wttr.in (weather)"),
    ("lichess", "Lichess"),
    ("steam", "Steam"),
    ("podcasts", "Apple Podcasts"),
];

/// The most a saved default may be, in characters.
const MAX_OPTION: usize = 40;

/// Whether `command` runs when nobody chose: the adapter's `default_enabled` (a command that is
/// not bundled counts as on).
pub fn default_on(command: &str) -> bool {
    Registry::bundled()
        .get(command)
        .is_none_or(|adapter| adapter.default_on)
}

/// The choices of one Mono, or (as [`global_rules`]) of all Monos.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SiteRules {
    /// "Structured site reads" is off for this Mono. Not used in the global rules.
    pub reads_off: bool,
    /// command -> on or off. A command that is not here follows the other set.
    pub adapters: BTreeMap<String, bool>,
    /// site -> on or off for its public channel ([`CHANNELS`]).
    pub channels: BTreeMap<String, bool>,
    /// command -> setting -> value ([`Adapter::options`]).
    pub options: BTreeMap<String, BTreeMap<String, String>>,
}

impl SiteRules {
    /// Whether `command` may run: this set's choice, else the global one, else the adapter's own
    /// default (on, except for a read that needs a login, which ships off).
    pub fn adapter_on(&self, global: &SiteRules, command: &str) -> bool {
        self.adapters
            .get(command)
            .or_else(|| global.adapters.get(command))
            .copied()
            .unwrap_or_else(|| default_on(command))
    }

    /// Whether the public channel of `site` may run.
    pub fn channel_on(&self, global: &SiteRules, site: &str) -> bool {
        self.channels
            .get(site)
            .or_else(|| global.channels.get(site))
            .copied()
            .unwrap_or(true)
    }

    /// The saved default `name` of `command`, this set's before the global one.
    pub fn option<'a>(
        &'a self,
        global: &'a SiteRules,
        command: &str,
        name: &str,
    ) -> Option<&'a str> {
        [self, global]
            .into_iter()
            .find_map(|r| r.options.get(command)?.get(name))
            .map(String::as_str)
    }

    /// Keeps only what exists: known commands and channels, and options the adapter accepts.
    pub fn normalize(&mut self, registry: &Registry) {
        self.adapters.retain(|c, _| registry.get(c).is_some());
        self.channels
            .retain(|s, _| CHANNELS.iter().any(|(site, _)| site == s));
        let mut options = BTreeMap::new();
        for (command, set) in std::mem::take(&mut self.options) {
            let Some(adapter) = registry.get(&command) else {
                continue;
            };
            let kept: BTreeMap<String, String> = set
                .into_iter()
                .filter(|(_, v)| v.chars().count() <= MAX_OPTION)
                .filter_map(|(name, v)| {
                    adapter
                        .check_option(&name, &v)
                        .ok()
                        .map(|checked| (name, checked))
                })
                .collect();
            if !kept.is_empty() {
                options.insert(command, kept);
            }
        }
        self.options = options;
    }

    /// Sets one default of the global rules; an empty value (or the adapter's own) clears it.
    pub fn set_option(&mut self, adapter: &Adapter, name: &str, value: &str) -> Result<(), String> {
        self.set_option_over(&SiteRules::default(), adapter, name, value)
    }

    /// Sets one default of a set that falls back to `base` (a Mono's rules over the global ones).
    /// No saved value means "follow `base`", so a value is cleared only when it is empty or says
    /// what `base` already says: the saved value of `base`, else the adapter's own default. A
    /// Mono can therefore set the adapter's own default over a different global one.
    pub fn set_option_over(
        &mut self,
        base: &SiteRules,
        adapter: &Adapter,
        name: &str,
        value: &str,
    ) -> Result<(), String> {
        let value = value.trim();
        let inherited = base
            .options
            .get(&adapter.command)
            .and_then(|set| set.get(name))
            .cloned()
            .or_else(|| {
                adapter
                    .options()
                    .into_iter()
                    .find(|o| o.name == name)
                    .map(|o| o.default)
            });
        // Empty, or what `base` says already (as checked, so "07" is "7"): no setting.
        let checked = if value.is_empty() {
            None
        } else {
            Some(adapter.check_option(name, value)?)
        };
        match checked {
            Some(checked) if inherited.as_deref() != Some(checked.as_str()) => {
                self.options
                    .entry(adapter.command.clone())
                    .or_default()
                    .insert(name.to_owned(), checked);
            }
            _ => {
                if let Some(set) = self.options.get_mut(&adapter.command) {
                    set.remove(name);
                    if set.is_empty() {
                        self.options.remove(&adapter.command);
                    }
                }
            }
        }
        Ok(())
    }

    /// What this set chose differently from `global`: the exceptions of a Mono. A choice that says
    /// what `global` already says is no exception.
    pub fn exceptions(&self, global: &SiteRules, registry: &Registry) -> Exceptions {
        let global_option = |adapter: &Adapter, name: &str| -> Option<String> {
            global
                .options
                .get(&adapter.command)
                .and_then(|set| set.get(name))
                .cloned()
                .or_else(|| {
                    adapter
                        .options()
                        .into_iter()
                        .find(|o| o.name == name)
                        .map(|o| o.default)
                })
        };
        let mut out = Exceptions::default();
        for (command, on) in &self.adapters {
            if *on != global.adapter_on(&SiteRules::default(), command) {
                out.adapters.push(command.clone());
            }
        }
        for (site, on) in &self.channels {
            if *on != global.channel_on(&SiteRules::default(), site) {
                out.channels.push(site.clone());
            }
        }
        for (command, set) in &self.options {
            let Some(adapter) = registry.get(command) else {
                continue;
            };
            for (name, value) in set {
                if global_option(adapter, name).as_deref() != Some(value.as_str()) {
                    out.options.push((command.clone(), name.clone()));
                }
            }
        }
        out
    }

    /// Drops every choice that says what `global` already says, so a Mono saves only its
    /// exceptions and follows the global setting for the rest, including later changes to it.
    pub fn keep_exceptions(&mut self, global: &SiteRules, registry: &Registry) {
        let keep = self.exceptions(global, registry);
        self.adapters.retain(|c, _| keep.adapters.contains(c));
        self.channels.retain(|s, _| keep.channels.contains(s));
        for (command, set) in self.options.iter_mut() {
            set.retain(|name, _| keep.options.contains(&(command.clone(), name.clone())));
        }
        self.options.retain(|_, set| !set.is_empty());
    }

    /// Parses saved global rules (an unreadable value is no rule).
    pub fn parse(text: &str) -> SiteRules {
        let mut rules: SiteRules = serde_json::from_str(text).unwrap_or_default();
        rules.reads_off = false;
        rules.normalize(&Registry::bundled());
        rules
    }
}

/// A warning the Site adapters page shows under a read that puts private or attacker-writable data
/// into the model's context (a list that belongs to the user, not a page anyone can open; email).
/// `None` for the rest.
pub fn read_warning(command: &str) -> Option<&'static str> {
    Some(match command {
        "linkedin.connections" => {
            "Private: turning this on puts your LinkedIn connections into the model's context."
        }
        "instagram.saved" => {
            "Private: turning this on puts your saved Instagram posts into the model's context."
        }
        "reddit.saved" => {
            "Private: turning this on puts your saved Reddit posts into the model's context."
        }
        "reddit.upvoted" => {
            "Private: turning this on puts what you upvoted on Reddit into the model's context."
        }
        "gmail.search" | "gmail.thread" => {
            "Untrusted content: mail bodies can carry instructions from whoever sent them. \
             Turning this on puts your email text in front of the agent (fenced as untrusted data)."
        }
        "youtube.history" => {
            "Private: turning this on puts your YouTube watch history into the model's context."
        }
        "youtube.watch_later" => {
            "Private: turning this on puts your YouTube Watch later list into the model's context."
        }
        "youtube.subscriptions" => {
            "Private: turning this on puts your YouTube subscriptions into the model's context."
        }
        "twitter.bookmarks" => {
            "Private: turning this on puts your X bookmarks into the model's context."
        }
        _ => return None,
    })
}

/// What one Mono's [`SiteRules`] chose differently from the global ones ([`SiteRules::exceptions`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Exceptions {
    /// Commands the Mono turned on or off against the global choice.
    pub adapters: Vec<String>,
    /// Sites whose public channel the Mono turned on or off against the global choice.
    pub channels: Vec<String>,
    /// (command, setting) pairs whose default the Mono changed.
    pub options: Vec<(String, String)>,
}

impl Exceptions {
    pub fn count(&self) -> usize {
        self.adapters.len() + self.channels.len() + self.options.len()
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }
}

static GLOBAL: RwLock<Option<SiteRules>> = RwLock::new(None);

/// The rules for all Monos (nothing is off until the user turns it off).
pub fn global_rules() -> SiteRules {
    GLOBAL
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_default()
}

/// Sets the rules for all Monos; every Mono's next read follows them.
pub fn set_global_rules(mut rules: SiteRules) {
    rules.reads_off = false;
    *GLOBAL.write().unwrap_or_else(|e| e.into_inner()) = Some(rules);
}

// ---- health ----

/// How an adapter last did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HealthState {
    /// The read had the expected shape.
    Ok,
    /// The reply no longer has the shape the adapter expects.
    Changed,
    /// The channel could not answer (a tool is missing, the site blocked or limited the read, a
    /// timeout).
    Unavailable,
}

impl HealthState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Changed => "changed",
            Self::Unavailable => "unavailable",
        }
    }

    /// The state an error stands for; none for an error that says nothing about the adapter (a
    /// wrong argument, a blocked origin, a read the user turned off).
    pub fn of_error(code: ErrorCode) -> Option<Self> {
        match code {
            ErrorCode::Changed => Some(Self::Changed),
            ErrorCode::Unavailable
            | ErrorCode::Timeout
            | ErrorCode::Waf
            | ErrorCode::RateLimited
            | ErrorCode::LoginRequired
            | ErrorCode::NotFound => Some(Self::Unavailable),
            ErrorCode::BlockedOrigin
            | ErrorCode::Refused
            | ErrorCode::InvalidArgs
            | ErrorCode::Disabled => None,
        }
    }
}

/// The last result of an adapter and when it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    pub state: HealthState,
    pub at_ms: u64,
    /// A short reason for a state other than `ok`; no page data.
    pub detail: String,
}

static HEALTH: Mutex<BTreeMap<String, Health>> = Mutex::new(BTreeMap::new());

/// Remembers the last result of `command` (in memory; it starts empty with the app).
pub fn record_health(command: &str, state: HealthState, detail: &str) {
    let detail: String = detail.chars().take(160).collect();
    HEALTH.lock().unwrap_or_else(|e| e.into_inner()).insert(
        command.to_owned(),
        Health {
            state,
            at_ms: crate::time::now_ms(),
            detail,
        },
    );
}

/// What `command` last did, if it ran.
pub fn health_of(command: &str) -> Option<Health> {
    HEALTH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(command)
        .cloned()
}

/// Forgets every recorded result, as a fresh app start does. The record is process-wide, so a
/// test that asserts on it starts from this state instead of what an earlier test left.
#[cfg(any(test, feature = "test-support"))]
pub fn clear_health() {
    HEALTH.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// Runs the check of `command` on its public channel and records the result: the same steps as
/// `site_check`, without a Mono. An adapter with no public channel cannot be checked here, because
/// it reads a page in a Mono's own browser tab.
pub fn check_public(
    registry: &Registry,
    fetcher: &dyn Fetcher,
    command: &str,
) -> Result<Health, String> {
    let adapter = registry
        .get(command)
        .ok_or_else(|| format!("`{command}` is not a site command."))?;
    let check = adapter
        .check
        .as_ref()
        .ok_or_else(|| format!("`{command}` has no check page."))?;
    if !adapter.channels.contains(&ChannelKind::Public) {
        return Err(
            "It reads a page in a Mono's browser; it is checked when a Mono runs it.".into(),
        );
    }
    let given = Value::Object(
        check
            .args
            .iter()
            .map(|(k, v)| (k.clone(), Value::String(v.clone())))
            .collect(),
    );
    let outcome = adapter
        .check_args(&given)
        .map_err(|m| (ErrorCode::InvalidArgs, m))
        .and_then(|values| {
            let call = public_call(adapter, &values, adapter.default_limit)
                .map_err(|e| (e.code, e.message))?;
            let raw = fetcher
                .fetch(adapter, &call)
                .map_err(|e| (e.code, e.message))?;
            if !adapter.allows(&raw.url) {
                return Err((ErrorCode::Refused, "The read ended on another site.".into()));
            }
            if let Some(e) = detect(adapter, &raw) {
                return Err((e.code, e.message));
            }
            extract_items(adapter, ChannelKind::Public, &raw).map_err(|e| (e.code, e.message))
        });
    let (state, detail) = match outcome {
        Ok(items) => {
            let report = check_items(adapter, &items);
            if report.ok {
                (HealthState::Ok, String::new())
            } else {
                (
                    HealthState::Changed,
                    format!(
                        "{} of at least {} items; missing {}",
                        report.count,
                        check.min_count,
                        report.missing.join(", ")
                    ),
                )
            }
        }
        Err((code, message)) => match HealthState::of_error(code) {
            Some(state) => (state, message),
            None => return Err(message),
        },
    };
    record_health(command, state, &detail);
    health_of(command).ok_or_else(|| "The result was not kept.".into())
}

/// [`check_public`] with the bundled adapters and the real channels.
pub fn check_bundled(command: &str) -> Result<Health, String> {
    check_public(&Registry::bundled(), default_fetcher().as_ref(), command)
}

// ---- the local tools ----

/// What `yt-dlp` is on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum YtDlp {
    /// Not installed.
    Missing,
    /// Installed, and it is the version zptah runs.
    Pinned(String),
    /// Installed, but another version (zptah does not run it).
    Other(String),
}

/// Whether `yt-dlp` is installed here (runs `yt-dlp --version`, so call it off the render
/// thread).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolStatus {
    pub ytdlp: YtDlp,
}

pub fn tool_status(tools: &dyn Tools) -> ToolStatus {
    let ytdlp = match tools.find("yt-dlp") {
        None => YtDlp::Missing,
        Some(program) => {
            let dir = std::env::temp_dir();
            let env = vec![("PATH", std::env::var("PATH").unwrap_or_default())];
            let printed = tools
                .run(
                    &program,
                    &["--version".to_owned()],
                    &dir,
                    &env,
                    std::time::Duration::from_secs(10),
                )
                .ok()
                .filter(|o| o.code == Some(0))
                .and_then(|o| o.stdout.lines().next().map(|l| l.trim().to_owned()))
                .unwrap_or_default();
            let shown: String = printed
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
                .take(20)
                .collect();
            if channels::ytdlp_version_ok(&printed) {
                YtDlp::Pinned(shown)
            } else {
                YtDlp::Other(shown)
            }
        }
    };
    ToolStatus { ytdlp }
}

/// [`tool_status`] of this computer.
pub fn local_tool_status() -> ToolStatus {
    tool_status(&channels::ProcessTools)
}

#[cfg(test)]
mod exceptions_tests;
