//! Structured site reads (`site_list`, `site_read`, `site_check`): per-site adapters that return
//! typed data in one call instead of open, snapshot, scroll and snapshot again
//! (`docs/browser/site-read.md`).
//!
//! An adapter is a small TOML file bundled into the binary (`sites/adapters/<site>/<verb>.toml`).
//! Its SHA-256 must match `sites/manifest.json`, or it is refused: the manifest entry is the
//! approval of a bundled adapter. The loader accepts only read steps: an adapter can name a public
//! GET request or open a page and read it, never click, type, press, run code or send a non-GET
//! request (unknown keys are refused, so a `click` or `eval` key does not load).
//!
//! What the adapter returns is page content: every string is cleaned (`redact_page_text`), the
//! reply is fenced, scanned and taints the turn in the gate like `browser_read`, and only the
//! fields the adapter declares, of the declared type, reach the Mono.
use crate::mono::browser::defense;
use crate::mono::browser::risk::signals::site_category;
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};

mod bundled;
pub mod channels;
mod extract;
mod render;
pub mod rules;

pub use extract::{select_json, JsonPath};
pub use render::Format;
pub use rules::{Health, HealthState, SiteRules};

/// The adapter file format this build reads.
pub const SCHEMA: u32 = 1;
/// The most items one call may return.
pub const MAX_LIMIT: usize = 100;
/// The items a call returns when the adapter sets no default.
pub const DEFAULT_LIMIT: usize = 20;
/// The most bytes of rendered data in one reply (about 8k tokens); more is cut and the envelope
/// says so.
pub const MAX_DATA_BYTES: usize = 32_000;
/// The longest value of a `string` field, and of a `text` field, in characters.
const MAX_STRING: usize = 500;
const MAX_TEXT_FIELD: usize = 4_000;
/// The longest argument value.
const MAX_ARG: usize = 300;

/// The manifest of bundled adapters: command to `sha256:<hex>` of the file.
const MANIFEST: &str = include_str!("sites/manifest.json");

// ---- the adapter file ----

/// Whether a command needs the user to be logged in on the site.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Login {
    #[default]
    None,
    Optional,
    Required,
}

/// Where an adapter gets its data.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ChannelKind {
    /// A public GET request (or a read-only local tool), no browser.
    Public,
    /// The conversation's own Ardia tab: open, then read.
    Browser,
}
impl ChannelKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Browser => "browser",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ArgType {
    String,
    /// An https address whose host is one of the adapter's origins.
    Url,
    Int,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArgSpec {
    #[serde(rename = "type")]
    pub kind: ArgType,
    /// A regex the whole value must match.
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default = "yes")]
    pub required: bool,
    #[serde(default)]
    pub default: Option<String>,
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub max: Option<i64>,
    /// Keep `/` unescaped when the value goes into an address (an `owner/repo` path). The pattern
    /// must then allow only safe characters, and `..` is refused.
    #[serde(default)]
    pub raw_slash: bool,
    #[serde(default)]
    pub description: String,
}

/// How a public channel gets its data.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PublicKind {
    /// A GET request to `url`.
    Http,
    /// GitHub's REST API at `path`, read anonymously (never with the user's `gh` login).
    Github,
    /// `yt-dlp`, metadata or subtitles, never a download.
    Ytdlp,
}

/// The shape of a public reply.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BodyFormat {
    #[default]
    Json,
    /// An Atom feed (arXiv): every `<entry>` is an item.
    Atom,
    /// WebVTT subtitles: one item per cue.
    Vtt,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PublicSpec {
    pub kind: PublicKind,
    #[serde(default)]
    pub format: BodyFormat,
    /// `http`: the address template.
    #[serde(default)]
    pub url: Option<String>,
    /// `github`: the API path template (`repos/{repo}/issues/{number}`).
    #[serde(default)]
    pub path: Option<String>,
    /// `ytdlp`: `metadata` or `transcript`, and the video address template.
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub video: Option<String>,
    /// The JSON path of the items (`$.hits[*]`). Absent: the whole reply is one item.
    #[serde(default)]
    pub select: Option<String>,
    /// Output field to JSON path inside one item. A field without an entry reads the key of the
    /// same name.
    #[serde(default)]
    pub map: BTreeMap<String, String>,
}

/// What a browser adapter reads after it opened its page.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BrowserRead {
    /// `ardia browse read`: the page's main text.
    Text,
    /// `ardia browse snapshot`: the accessibility tree.
    Snapshot,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrowserSpec {
    /// The address template the tab opens.
    pub open: String,
    pub read: BrowserRead,
    /// A CSS selector the read is limited to.
    #[serde(default)]
    pub selector: Option<String>,
    /// A regex with named groups, matched over the read text: every match is an item, every
    /// group a field.
    pub pattern: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FieldType {
    String,
    /// Longer free text (a body, a comment).
    Text,
    Int,
    Float,
    Bool,
    Url,
    Datetime,
    /// A list of short strings (authors, labels).
    List,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detector {
    /// HTTP statuses (public channel).
    #[serde(default)]
    pub status: Vec<u16>,
    /// Phrases of the reply or the page text, matched case-insensitively.
    #[serde(default)]
    pub text: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detect {
    #[serde(default)]
    pub login_required: Option<Detector>,
    #[serde(default)]
    pub waf: Option<Detector>,
    #[serde(default)]
    pub rate_limited: Option<Detector>,
    #[serde(default)]
    pub not_found: Option<Detector>,
}

/// What `site_check` runs: arguments of a known public page and what its result must hold.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckSpec {
    #[serde(default)]
    pub args: BTreeMap<String, String>,
    #[serde(default = "one")]
    pub min_count: usize,
    #[serde(default)]
    pub required: Vec<String>,
}
fn one() -> usize {
    1
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Limits {
    #[serde(default)]
    default: Option<usize>,
    #[serde(default)]
    max: Option<usize>,
}

/// One adapter file as written.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AdapterFile {
    schema: u32,
    command: String,
    version: String,
    summary: String,
    origins: Vec<String>,
    #[serde(default)]
    login: Login,
    /// `false`: the read ships off until the user turns it on in Settings. Required for every
    /// adapter that needs a login.
    #[serde(default = "yes")]
    default_enabled: bool,
    channel: Vec<ChannelKind>,
    #[serde(default)]
    limit: Option<Limits>,
    #[serde(default)]
    args: BTreeMap<String, ArgSpec>,
    #[serde(default)]
    public: Option<PublicSpec>,
    #[serde(default)]
    browser: Option<BrowserSpec>,
    fields: BTreeMap<String, FieldType>,
    /// The fields every item should have: more than half missing means the site changed.
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    detect: Detect,
    #[serde(default)]
    check: Option<CheckSpec>,
}

/// One default a user may change for an adapter ([`Adapter::options`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionSpec {
    pub name: String,
    /// The adapter's own default.
    pub default: String,
    /// The most a number may be (the item limit only).
    pub max: Option<usize>,
}

/// A loaded, checked adapter.
#[derive(Clone, Debug)]
pub struct Adapter {
    pub command: String,
    pub site: String,
    pub version: String,
    pub summary: String,
    pub origins: Vec<String>,
    pub login: Login,
    /// On until the user turns it off (`false`: off until the user turns it on).
    pub default_on: bool,
    pub channels: Vec<ChannelKind>,
    pub default_limit: usize,
    pub max_limit: usize,
    pub args: BTreeMap<String, ArgSpec>,
    pub public: Option<PublicSpec>,
    pub browser: Option<BrowserSpec>,
    pub fields: BTreeMap<String, FieldType>,
    pub required: Vec<String>,
    pub detect: Detect,
    pub check: Option<CheckSpec>,
    /// `sha256:<hex>` of the file.
    pub hash: String,
    pattern: Option<Regex>,
    arg_patterns: BTreeMap<String, Regex>,
}

/// `sha256:<hex>` of an adapter file.
pub fn file_hash(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("sha256:{hex}")
}

fn command_ok(command: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z0-9]{1,20}\.[a-z0-9_]{1,30}$").expect("valid"))
        .is_match(command)
}

fn host_ok(host: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+[a-z]{2,}$").expect("valid")
    })
    .is_match(host)
}

/// The placeholders of a template: `{name}`.
fn placeholders(template: &str) -> Vec<String> {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\{([a-z_][a-z0-9_]*)\}").expect("valid"))
        .captures_iter(template)
        .map(|c| c[1].to_owned())
        .collect()
}

impl Adapter {
    /// Parses and checks one adapter file. `Err` says why it is refused.
    pub fn load(text: &str) -> Result<Self, String> {
        let file: AdapterFile = toml::from_str(text).map_err(|e| {
            format!(
                "not a valid adapter: {}",
                e.message().lines().next().unwrap_or("")
            )
        })?;
        Self::check_file(file, file_hash(text))
    }

    fn check_file(f: AdapterFile, hash: String) -> Result<Self, String> {
        if f.schema != SCHEMA {
            return Err(format!("schema {} is not {SCHEMA}", f.schema));
        }
        if !command_ok(&f.command) {
            return Err(format!("command `{}` is not <site>.<verb>", f.command));
        }
        let site = f.command.split('.').next().unwrap_or("").to_owned();
        semver::Version::parse(&f.version)
            .map_err(|_| format!("version `{}` is not semver", f.version))?;
        if f.summary.trim().is_empty() || f.summary.len() > 200 {
            return Err("summary is empty or too long".into());
        }
        // ---- origins ----
        if f.origins.is_empty() {
            return Err("origins is empty".into());
        }
        for origin in &f.origins {
            if !host_ok(origin) {
                return Err(format!(
                    "origin `{origin}` is not a plain host name (no scheme, port, path or wildcard)"
                ));
            }
            if site_category(&format!("https://{origin}/")).is_some() {
                return Err(format!(
                    "origin `{origin}` is a sensitive site (bank, broker, wallet, government): never an adapter target"
                ));
            }
        }
        // ---- channels ----
        if f.channel.is_empty() {
            return Err("channel is empty".into());
        }
        let mut seen = BTreeSet::new();
        for c in &f.channel {
            if !seen.insert(*c) {
                return Err(format!("channel {} is listed twice", c.name()));
            }
        }
        if f.channel.contains(&ChannelKind::Public) != f.public.is_some() {
            return Err("channel `public` and the [public] section go together".into());
        }
        if f.channel.contains(&ChannelKind::Browser) != f.browser.is_some() {
            return Err("channel `browser` and the [browser] section go together".into());
        }
        // A read that needs a login runs only in the Mono's own tab (the user's session in Ardia,
        // never a credential of ours) and ships off.
        if f.login != Login::None {
            if f.channel != [ChannelKind::Browser] {
                return Err("a read that needs a login uses the browser channel only".into());
            }
            if f.default_enabled {
                return Err(
                    "a read that needs a login ships off (`default_enabled = false`)".into(),
                );
            }
        }
        // ---- limits ----
        let max_limit = f
            .limit
            .as_ref()
            .and_then(|l| l.max)
            .unwrap_or(MAX_LIMIT)
            .min(MAX_LIMIT);
        let default_limit = f
            .limit
            .as_ref()
            .and_then(|l| l.default)
            .unwrap_or(DEFAULT_LIMIT)
            .min(max_limit);
        if max_limit == 0 || default_limit == 0 {
            return Err("limit must be at least 1".into());
        }
        // ---- args ----
        let mut arg_patterns = BTreeMap::new();
        for (name, spec) in &f.args {
            if !placeholders(&format!("{{{name}}}")).contains(name) || name == "limit" {
                return Err(format!("argument name `{name}` is not allowed"));
            }
            if let Some(pattern) = &spec.pattern {
                let re = regex::RegexBuilder::new(&format!("^(?:{pattern})$"))
                    .size_limit(1 << 20)
                    .build()
                    .map_err(|_| format!("argument `{name}`: the pattern is not a valid regex"))?;
                arg_patterns.insert(name.clone(), re);
            }
            if spec.raw_slash && spec.pattern.is_none() {
                return Err(format!(
                    "argument `{name}`: raw_slash needs a pattern that limits its characters"
                ));
            }
        }
        // ---- fields ----
        if f.fields.is_empty() {
            return Err("fields is empty".into());
        }
        for name in f.fields.keys() {
            if !placeholders(&format!("{{{name}}}")).contains(name) {
                return Err(format!("field name `{name}` is not allowed"));
            }
        }
        for name in &f.required {
            if !f.fields.contains_key(name) {
                return Err(format!("required field `{name}` is not in [fields]"));
            }
        }
        // ---- templates ----
        let check_template = |what: &str, template: &str| -> Result<(), String> {
            for p in placeholders(template) {
                if p != "limit" && !f.args.contains_key(&p) {
                    return Err(format!("{what} names `{{{p}}}`, which is not an argument"));
                }
            }
            // A `url` argument is only ever the start of the address: anywhere else it would be
            // put into a query or path, where its own `&`, `#` or `/` could change the request.
            for p in placeholders(template) {
                if f.args.get(&p).is_some_and(|a| a.kind == ArgType::Url)
                    && !template.starts_with(&format!("{{{p}}}"))
                {
                    return Err(format!(
                        "{what}: `{{{p}}}` (a url argument) may only start the address"
                    ));
                }
            }
            check_address_template(what, template, &f.origins, &f.args)
        };
        if let Some(public) = &f.public {
            match public.kind {
                PublicKind::Http => {
                    let url = public.url.as_deref().ok_or("[public] http needs `url`")?;
                    check_template("[public] url", url)?;
                    if public.path.is_some() || public.mode.is_some() || public.video.is_some() {
                        return Err("[public] http takes `url` only".into());
                    }
                }
                PublicKind::Github => {
                    let path = public
                        .path
                        .as_deref()
                        .ok_or("[public] github needs `path`")?;
                    if !path.starts_with("repos/") && !path.starts_with("search/") {
                        return Err("[public] github path must start with repos/ or search/".into());
                    }
                    if path.contains("..") || path.contains("://") || path.starts_with('/') {
                        return Err("[public] github path is not a plain API path".into());
                    }
                    for p in placeholders(path) {
                        if p != "limit" && !f.args.contains_key(&p) {
                            return Err(format!(
                                "[public] path names `{{{p}}}`, which is not an argument"
                            ));
                        }
                    }
                    if !f.origins.iter().any(|o| o == "api.github.com") {
                        return Err("[public] github needs origin api.github.com".into());
                    }
                    if public.url.is_some() || public.mode.is_some() || public.video.is_some() {
                        return Err("[public] github takes `path` only".into());
                    }
                }
                PublicKind::Ytdlp => {
                    let mode = public
                        .mode
                        .as_deref()
                        .ok_or("[public] ytdlp needs `mode`")?;
                    if !matches!(mode, "metadata" | "transcript") {
                        return Err("[public] ytdlp mode is metadata or transcript".into());
                    }
                    let video = public
                        .video
                        .as_deref()
                        .ok_or("[public] ytdlp needs `video`")?;
                    check_template("[public] video", video)?;
                    if public.url.is_some() || public.path.is_some() {
                        return Err("[public] ytdlp takes `mode` and `video` only".into());
                    }
                }
            }
            if let Some(select) = &public.select {
                JsonPath::parse(select).map_err(|e| format!("[public] select: {e}"))?;
            }
            for (field, path) in &public.map {
                if !f.fields.contains_key(field) {
                    return Err(format!("[public.map] `{field}` is not in [fields]"));
                }
                JsonPath::parse(path).map_err(|e| format!("[public.map] {field}: {e}"))?;
            }
        }
        let mut pattern = None;
        if let Some(browser) = &f.browser {
            check_template("[browser] open", &browser.open)?;
            if let Some(selector) = &browser.selector {
                crate::mono::browser::ardia::runner::plain_value("selector", selector)?;
            }
            let re = regex::RegexBuilder::new(&browser.pattern)
                .size_limit(1 << 20)
                .build()
                .map_err(|_| "[browser] pattern is not a valid regex".to_owned())?;
            let groups: Vec<&str> = re.capture_names().flatten().collect();
            if groups.is_empty() {
                return Err("[browser] pattern has no named group".into());
            }
            for g in &groups {
                if !f.fields.contains_key(*g) {
                    return Err(format!("[browser] pattern group `{g}` is not in [fields]"));
                }
            }
            pattern = Some(re);
        }
        if let Some(check) = &f.check {
            for name in &check.required {
                if !f.fields.contains_key(name) {
                    return Err(format!("[check] required `{name}` is not in [fields]"));
                }
            }
        }
        Ok(Self {
            command: f.command,
            site,
            version: f.version,
            summary: f.summary,
            origins: f.origins,
            login: f.login,
            default_on: f.default_enabled,
            channels: f.channel,
            default_limit,
            max_limit,
            args: f.args,
            public: f.public,
            browser: f.browser,
            fields: f.fields,
            required: f.required,
            detect: f.detect,
            check: f.check,
            hash,
            pattern,
            arg_patterns,
        })
    }

    /// The regex of a browser adapter.
    pub fn pattern(&self) -> Option<&Regex> {
        self.pattern.as_ref()
    }

    /// The entry `site_list` shows.
    pub fn describe(&self) -> Value {
        let args: Map<String, Value> = self
            .args
            .iter()
            .map(|(name, a)| {
                let kind = match a.kind {
                    ArgType::String => "string",
                    ArgType::Url => "url",
                    ArgType::Int => "int",
                };
                (
                    name.clone(),
                    json!({"type": kind, "required": a.required && a.default.is_none(), "description": a.description}),
                )
            })
            .collect();
        json!({
            "command": self.command,
            "summary": self.summary,
            "version": self.version,
            "channels": self.channels.iter().map(|c| c.name()).collect::<Vec<_>>(),
            "login": match self.login { Login::None => "none", Login::Optional => "optional", Login::Required => "required" },
            "default_enabled": self.default_on,
            "args": args,
            "fields": self.fields.keys().collect::<Vec<_>>(),
            "limit": {"default": self.default_limit, "max": self.max_limit},
        })
    }

    /// The call's arguments, checked against the adapter: every value typed, pattern-checked and
    /// never starting with `-`. Defaults fill what is missing.
    pub fn check_args(&self, given: &Value) -> Result<BTreeMap<String, String>, String> {
        let given = match given {
            Value::Null => Map::new(),
            Value::Object(m) => m.clone(),
            _ => return Err("`args` must be an object".into()),
        };
        for key in given.keys() {
            if !self.args.contains_key(key) {
                return Err(format!(
                    "`{}` has no argument `{key}`; see site_list",
                    self.command
                ));
            }
        }
        let mut out = BTreeMap::new();
        for (name, spec) in &self.args {
            let raw = match given.get(name) {
                None | Some(Value::Null) => match &spec.default {
                    Some(d) => d.clone(),
                    None if spec.required => {
                        return Err(format!("`{}` needs argument `{name}`", self.command))
                    }
                    None => continue,
                },
                Some(Value::String(s)) => s.trim().to_owned(),
                Some(Value::Number(n)) => n.to_string(),
                Some(_) => return Err(format!("argument `{name}` must be text or a number")),
            };
            let raw = self.check_value(name, spec, raw)?;
            out.insert(name.clone(), raw);
        }
        Ok(out)
    }

    /// One argument value, checked against its spec: typed, pattern-checked and never starting
    /// with `-`. Also used to check the defaults a user sets in Settings.
    pub fn check_value(&self, name: &str, spec: &ArgSpec, raw: String) -> Result<String, String> {
        let bad = |why: &str| Err(format!("argument `{name}` {why}"));
        if raw.is_empty() {
            return bad("is empty");
        }
        if raw.starts_with('-') && spec.kind != ArgType::Int {
            return bad("must not start with `-`");
        }
        if raw.chars().any(char::is_control) {
            return bad("must not contain control characters");
        }
        if raw.chars().count() > MAX_ARG {
            return bad("is too long");
        }
        match spec.kind {
            ArgType::Int => {
                let n: i64 = raw
                    .parse()
                    .map_err(|_| format!("argument `{name}` must be a whole number"))?;
                if spec.min.is_some_and(|m| n < m) || spec.max.is_some_and(|m| n > m) {
                    return bad("is out of range");
                }
            }
            ArgType::Url => {
                let host = https_host(&raw)
                    .ok_or_else(|| format!("argument `{name}` must be an https address"))?;
                if !self.origins.contains(&host) {
                    return bad(&format!(
                        "must be an address on {}",
                        self.origins.join(", ")
                    ));
                }
            }
            ArgType::String => {}
        }
        if let Some(re) = self.arg_patterns.get(name) {
            if !re.is_match(&raw) {
                return bad("does not have the expected form; see site_list");
            }
        }
        if spec.raw_slash
            && raw
                .split('/')
                .any(|s| s == ".." || s == "." || s.is_empty())
        {
            return bad("is not a plain path");
        }
        Ok(raw)
    }

    /// What a user may set as this adapter's default: the number of items and every argument
    /// that has a default (a subtitle language, a trending period).
    pub fn options(&self) -> Vec<OptionSpec> {
        let mut out = vec![OptionSpec {
            name: "limit".into(),
            default: self.default_limit.to_string(),
            max: Some(self.max_limit),
        }];
        out.extend(self.args.iter().filter_map(|(name, spec)| {
            spec.default.as_ref().map(|d| OptionSpec {
                name: name.clone(),
                default: d.clone(),
                max: None,
            })
        }));
        out
    }

    /// Checks a default set in Settings: `limit` is 1 to the adapter's maximum; any other name
    /// is an argument with a default and its value must pass the argument's own check.
    pub fn check_option(&self, name: &str, value: &str) -> Result<String, String> {
        let value = value.trim();
        if name == "limit" {
            let n: usize = value
                .parse()
                .map_err(|_| "the limit must be a whole number".to_owned())?;
            if n == 0 || n > self.max_limit {
                return Err(format!("the limit is 1 to {}", self.max_limit));
            }
            return Ok(n.to_string());
        }
        match self.args.get(name) {
            Some(spec) if spec.default.is_some() => self.check_value(name, spec, value.to_owned()),
            _ => Err(format!("`{}` has no setting `{name}`", self.command)),
        }
    }

    /// `template` with every placeholder replaced: a `url` argument as it is (already checked)
    /// only when it is the whole start of the template (the address itself), every other
    /// placeholder percent-encoded (`/` kept for a `raw_slash` argument), so a `url` value can
    /// never add query parameters or fragments to another address.
    pub fn expand(&self, template: &str, args: &BTreeMap<String, String>, limit: usize) -> String {
        let mut out = template.to_owned();
        for name in placeholders(template) {
            let value = if name == "limit" {
                limit.to_string()
            } else {
                let raw = args.get(&name).cloned().unwrap_or_default();
                match self.args.get(&name) {
                    Some(spec)
                        if spec.kind == ArgType::Url
                            && template.starts_with(&format!("{{{name}}}")) =>
                    {
                        raw
                    }
                    Some(spec) => encode(&raw, spec.raw_slash),
                    None => String::new(),
                }
            };
            out = out.replace(&format!("{{{name}}}"), &value);
        }
        out
    }

    /// Whether an address may be fetched or opened for this adapter: https and one of its
    /// origins, exactly.
    pub fn allows(&self, url: &str) -> bool {
        https_host(url).is_some_and(|h| self.origins.contains(&h))
    }
}

/// The host of an https address with no user info and the default port; `None` otherwise.
pub fn https_host(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return None;
    }
    parsed
        .host_str()
        .map(|h| h.trim_end_matches('.').to_lowercase())
}

/// Percent-encodes everything but the unreserved characters (and `/` when `keep_slash`).
fn encode(value: &str, keep_slash: bool) -> String {
    let mut out = String::new();
    for b in value.bytes() {
        let keep = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'.' | b'_' | b'~')
            || (keep_slash && b == b'/');
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// An address template is `https://<origin>/...` with a literal host, or exactly one `url`
/// argument (whose host is checked when it is given).
fn check_address_template(
    what: &str,
    template: &str,
    origins: &[String],
    args: &BTreeMap<String, ArgSpec>,
) -> Result<(), String> {
    if let Some(rest) = template.strip_prefix("https://") {
        let host: String = rest
            .chars()
            .take_while(|c| !matches!(c, '/' | '?' | '#'))
            .collect();
        if host.contains('{') || host.contains('@') || host.contains(':') {
            return Err(format!(
                "{what}: the host must be written out, not templated"
            ));
        }
        if !origins.contains(&host) {
            return Err(format!("{what}: host `{host}` is not in origins"));
        }
        return Ok(());
    }
    // `{url}` alone, or `{url}` followed by a fixed suffix.
    let first = placeholders(template).into_iter().next();
    match first {
        Some(name)
            if template.starts_with(&format!("{{{name}}}"))
                && args.get(&name).is_some_and(|a| a.kind == ArgType::Url) =>
        {
            let suffix = &template[name.len() + 2..];
            if suffix.starts_with(['/', '?', '#', '.']) || suffix.is_empty() {
                if suffix.starts_with('.') && !suffix.starts_with(".json") {
                    return Err(format!("{what}: only `.json` may follow the address"));
                }
                Ok(())
            } else {
                Err(format!("{what}: the address must start with https://"))
            }
        }
        _ => Err(format!("{what}: the address must start with https://")),
    }
}

// ---- the registry ----

/// A bundled adapter that did not load or whose hash is not the manifest's: listed by
/// `site_list` as refused, never run.
#[derive(Clone, Debug)]
pub struct Refused {
    pub file: String,
    pub command: Option<String>,
    pub reason: String,
}

/// The adapters this build may run.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    adapters: BTreeMap<String, Adapter>,
    refused: Vec<Refused>,
}

impl Registry {
    /// The bundled adapters, each checked against the manifest.
    pub fn bundled() -> Arc<Registry> {
        static CELL: OnceLock<Arc<Registry>> = OnceLock::new();
        CELL.get_or_init(|| Arc::new(Self::build(bundled::FILES, MANIFEST)))
            .clone()
    }

    /// The registry of `files` (path, text) against a manifest (`{"adapters": {command: hash}}`).
    pub fn build(files: &[(&str, &str)], manifest: &str) -> Registry {
        let approved: BTreeMap<String, String> = serde_json::from_str::<Value>(manifest)
            .ok()
            .and_then(|v| v.get("adapters").cloned())
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let mut registry = Registry::default();
        for (file, text) in files {
            let refuse = |command: Option<String>, reason: String| Refused {
                file: (*file).to_owned(),
                command,
                reason,
            };
            match Adapter::load(text) {
                Err(reason) => registry.refused.push(refuse(None, reason)),
                Ok(adapter) => {
                    let expected_file = format!("{}.toml", adapter.command.replacen('.', "/", 1));
                    if *file != expected_file {
                        registry.refused.push(refuse(
                            Some(adapter.command.clone()),
                            format!("the file of {} must be {expected_file}", adapter.command),
                        ));
                    } else if approved.get(&adapter.command) != Some(&adapter.hash) {
                        registry.refused.push(refuse(
                            Some(adapter.command.clone()),
                            "its hash is not the one in the build manifest".into(),
                        ));
                    } else if registry.adapters.contains_key(&adapter.command) {
                        registry.refused.push(refuse(
                            Some(adapter.command.clone()),
                            "the command is defined twice".into(),
                        ));
                    } else {
                        registry.adapters.insert(adapter.command.clone(), adapter);
                    }
                }
            }
        }
        registry.refuse_session_reads_that_ship_on();
        registry
    }

    /// A browser-only read opens its page in the user's own Ardia tab, with their cookies, whatever
    /// it declares. On a site where a login read also lives (youtube.com, medium.com, ...) the user
    /// is likely signed in, so such a read must ship off like the login ones: an adapter that
    /// declares `login = "none"`, uses the browser channel only and ships on, on an origin that a
    /// login read also uses, is refused.
    fn refuse_session_reads_that_ship_on(&mut self) {
        let login_origins: BTreeSet<String> = self
            .adapters
            .values()
            .filter(|a| a.login != Login::None)
            .flat_map(|a| a.origins.iter().cloned())
            .collect();
        let risky: Vec<String> = self
            .adapters
            .values()
            .filter(|a| {
                a.login == Login::None
                    && a.channels == [ChannelKind::Browser]
                    && a.default_on
                    && a.origins.iter().any(|o| login_origins.contains(o))
            })
            .map(|a| a.command.clone())
            .collect();
        for command in risky {
            self.adapters.remove(&command);
            self.refused.push(Refused {
                file: format!("{}.toml", command.replacen('.', "/", 1)),
                command: Some(command),
                reason: "a browser-only read on a site with login reads ships off \
                         (`default_enabled = false`): it runs in the user's signed-in tab"
                    .into(),
            });
        }
    }

    pub fn get(&self, command: &str) -> Option<&Adapter> {
        self.adapters.get(command)
    }
    pub fn refused(&self, command: &str) -> Option<&Refused> {
        self.refused
            .iter()
            .find(|r| r.command.as_deref() == Some(command))
    }
    pub fn all(&self) -> impl Iterator<Item = &Adapter> {
        self.adapters.values()
    }
    pub fn refused_all(&self) -> &[Refused] {
        &self.refused
    }
}

// ---- the request ----

/// One `site_read` call, checked.
#[derive(Clone, Debug)]
pub struct Request {
    pub command: String,
    pub args: Value,
    pub limit: Option<usize>,
    pub fields: Option<Vec<String>>,
    pub format: Format,
}

impl Request {
    pub fn parse(args: &Value) -> Result<Self, String> {
        if let Some(obj) = args.as_object() {
            for key in obj.keys() {
                if !matches!(
                    key.as_str(),
                    "command" | "args" | "limit" | "fields" | "format" | "profile"
                ) {
                    return Err(format!("site_read has no parameter `{key}`"));
                }
            }
        }
        let command = args["command"]
            .as_str()
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .ok_or("site_read needs `command` (see site_list)")?
            .to_owned();
        let limit = match &args["limit"] {
            Value::Null => None,
            v => Some(
                v.as_u64()
                    .filter(|n| (1..=MAX_LIMIT as u64).contains(n))
                    .ok_or(format!(
                        "`limit` must be a whole number from 1 to {MAX_LIMIT}"
                    ))? as usize,
            ),
        };
        let fields = match &args["fields"] {
            Value::Null => None,
            Value::Array(items) => Some(
                items
                    .iter()
                    .map(|f| {
                        f.as_str()
                            .map(str::to_owned)
                            .ok_or("`fields` is a list of names")
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            _ => return Err("`fields` is a list of names".into()),
        };
        let format = match &args["format"] {
            Value::Null => Format::Json,
            Value::String(s) => Format::parse(s).ok_or("`format` is json, markdown or csv")?,
            _ => return Err("`format` is json, markdown or csv".into()),
        };
        Ok(Self {
            command,
            args: args["args"].clone(),
            limit,
            fields,
            format,
        })
    }
}

// ---- errors and the envelope ----

/// Why a read returned no data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    LoginRequired,
    BlockedOrigin,
    RateLimited,
    Waf,
    /// The page or reply no longer has the shape the adapter expects.
    Changed,
    NotFound,
    Timeout,
    /// The channel cannot run here (a tool not installed, Ardia not reachable).
    Unavailable,
    /// zptah will not run it (a hash mismatch, a risky step, a sensitive site).
    Refused,
    InvalidArgs,
    /// The user turned this read off in Settings (the Mono's site reads, the adapter or its
    /// public channel).
    Disabled,
}
impl ErrorCode {
    pub fn name(self) -> &'static str {
        match self {
            Self::LoginRequired => "login_required",
            Self::BlockedOrigin => "blocked_origin",
            Self::RateLimited => "rate_limited",
            Self::Waf => "waf",
            Self::Changed => "changed",
            Self::NotFound => "not_found",
            Self::Timeout => "timeout",
            Self::Unavailable => "unavailable",
            Self::Refused => "refused",
            Self::InvalidArgs => "invalid_args",
            Self::Disabled => "disabled",
        }
    }
    /// Whether the next channel of the adapter is tried after this error.
    pub fn falls_through(self) -> bool {
        matches!(
            self,
            Self::RateLimited | Self::Waf | Self::Unavailable | Self::Timeout
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteError {
    pub code: ErrorCode,
    pub message: String,
    pub retry_after_s: Option<u64>,
}
impl SiteError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            retry_after_s: None,
        }
    }
    pub fn json(&self) -> Value {
        let mut e = json!({"code": self.code.name(), "message": self.message});
        if let Some(s) = self.retry_after_s {
            e["retry_after_s"] = json!(s);
        }
        e
    }
}

/// The raw reply of a channel, before extraction.
#[derive(Clone, Debug, Default)]
pub struct Raw {
    /// The HTTP status (public), or 200.
    pub status: u16,
    pub body: String,
    /// The address the data came from (after any redirect).
    pub url: String,
    pub retry_after_s: Option<u64>,
}

/// Classifies a raw reply by the adapter's detectors and the HTTP status. `None`: it looks like
/// data.
pub fn detect(adapter: &Adapter, raw: &Raw) -> Option<SiteError> {
    let hit = |d: &Option<Detector>| {
        d.as_ref().is_some_and(|d| {
            d.status.contains(&raw.status) || {
                let body = raw.body.to_lowercase();
                d.text
                    .iter()
                    .any(|t| !t.is_empty() && body.contains(&t.to_lowercase()))
            }
        })
    };
    let d = &adapter.detect;
    let with_retry = |mut e: SiteError| {
        e.retry_after_s = raw.retry_after_s;
        e
    };
    if hit(&d.rate_limited) || raw.status == 429 {
        return Some(with_retry(SiteError::new(
            ErrorCode::RateLimited,
            "The site is rate limiting reads. Wait before trying again.",
        )));
    }
    if hit(&d.waf) || raw.status == 403 {
        return Some(SiteError::new(
            ErrorCode::Waf,
            "The site blocked the read (bot check or firewall).",
        ));
    }
    if hit(&d.login_required) || raw.status == 401 {
        return Some(SiteError::new(
            ErrorCode::LoginRequired,
            "The site needs a login for this read. Ask the user to log in in Ardia, then try again.",
        ));
    }
    if hit(&d.not_found) || raw.status == 404 || raw.status == 410 {
        return Some(SiteError::new(
            ErrorCode::NotFound,
            "Not found on the site.",
        ));
    }
    if !(200..300).contains(&raw.status) {
        return Some(SiteError::new(
            ErrorCode::Unavailable,
            format!("The site answered with status {}.", raw.status),
        ));
    }
    None
}

/// The items of a raw reply, typed by `[fields]` and cleaned. `Err(Changed)` when the reply does
/// not have the shape the adapter expects.
pub fn extract_items(
    adapter: &Adapter,
    channel: ChannelKind,
    raw: &Raw,
) -> Result<Vec<Map<String, Value>>, SiteError> {
    let rows = match channel {
        ChannelKind::Public => extract::public_rows(adapter, raw)?,
        ChannelKind::Browser => extract::browser_rows(adapter, raw)?,
    };
    let items: Vec<Map<String, Value>> = rows
        .into_iter()
        .map(|row| extract::typed(adapter, &row, &raw.url))
        .collect();
    if changed(adapter, &items) {
        return Err(SiteError::new(
            ErrorCode::Changed,
            "The site's reply no longer has the shape this adapter expects. Fall back to browser_open and browser_read.",
        ));
    }
    Ok(items)
}

/// Whether more than half of the items miss a required field.
fn changed(adapter: &Adapter, items: &[Map<String, Value>]) -> bool {
    if adapter.required.is_empty() || items.is_empty() {
        return false;
    }
    let missing = items
        .iter()
        .filter(|item| {
            adapter
                .required
                .iter()
                .any(|f| item.get(f).is_none_or(Value::is_null))
        })
        .count();
    missing * 2 > items.len()
}

/// The data and meta of a successful read: limit, projection, size cap.
pub struct Shaped {
    pub data: Value,
    pub count: usize,
    pub truncated: bool,
    /// The plain text of every string, for the taint record.
    pub text: String,
}

/// Applies the call's limit and field list, renders `format`, and cuts to [`MAX_DATA_BYTES`].
pub fn shape(
    adapter: &Adapter,
    request: &Request,
    mut items: Vec<Map<String, Value>>,
) -> Result<Shaped, SiteError> {
    let limit = request
        .limit
        .unwrap_or(adapter.default_limit)
        .min(adapter.max_limit);
    let fields: Vec<String> = match &request.fields {
        Some(wanted) => {
            for f in wanted {
                if !adapter.fields.contains_key(f) {
                    return Err(SiteError::new(
                        ErrorCode::InvalidArgs,
                        format!(
                            "`{}` has no field `{f}`; its fields: {}",
                            adapter.command,
                            adapter
                                .fields
                                .keys()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    ));
                }
            }
            wanted.clone()
        }
        None => adapter.fields.keys().cloned().collect(),
    };
    let mut truncated = items.len() > limit;
    items.truncate(limit);
    let mut projected: Vec<Map<String, Value>> = items
        .into_iter()
        .map(|item| {
            fields
                .iter()
                .filter_map(|f| item.get(f).map(|v| (f.clone(), v.clone())))
                .collect()
        })
        .collect();
    loop {
        let data = render::render(request.format, &fields, &projected);
        let size = match &data {
            Value::String(s) => s.len(),
            v => v.to_string().len(),
        };
        if size <= MAX_DATA_BYTES || projected.len() <= 1 {
            let mut text = String::new();
            for item in &projected {
                for v in item.values() {
                    collect_text(v, &mut text);
                }
            }
            let data = if size > MAX_DATA_BYTES {
                // One item larger than the cap: its text fields are cut.
                truncated = true;
                let cut: Vec<Map<String, Value>> = projected
                    .iter()
                    .map(|item| {
                        item.iter()
                            .map(|(k, v)| (k.clone(), cut_value(v, MAX_DATA_BYTES / 2)))
                            .collect()
                    })
                    .collect();
                render::render(request.format, &fields, &cut)
            } else {
                data
            };
            return Ok(Shaped {
                data,
                count: projected.len(),
                truncated,
                text,
            });
        }
        truncated = true;
        let keep = (projected.len() * MAX_DATA_BYTES / size)
            .max(1)
            .min(projected.len() - 1);
        projected.truncate(keep);
    }
}

fn cut_value(v: &Value, max: usize) -> Value {
    match v {
        Value::String(s) if s.len() > max => {
            let mut end = max;
            while !s.is_char_boundary(end) {
                end -= 1;
            }
            Value::String(format!("{}…", &s[..end]))
        }
        other => other.clone(),
    }
}

fn collect_text(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => {
            out.push_str(s);
            out.push('\n');
        }
        Value::Array(items) => items.iter().for_each(|i| collect_text(i, out)),
        _ => {}
    }
}

/// What the envelope says about the call besides data.
pub struct Meta {
    pub channel: ChannelKind,
    pub url: String,
    pub elapsed_ms: u128,
}

/// The envelope of a successful read.
pub fn ok_envelope(adapter: &Adapter, shaped: &Shaped, meta: &Meta) -> Value {
    json!({
        "ok": true,
        "command": adapter.command,
        "adapter": {"version": adapter.version, "hash": adapter.hash, "source": "bundled"},
        "channel": meta.channel.name(),
        "data": shaped.data,
        "meta": {
            "count": shaped.count,
            "truncated": shaped.truncated,
            "url": defense::redact_url_secrets(&meta.url),
            "elapsed_ms": meta.elapsed_ms as u64,
            "tainted_origin": https_host(&meta.url),
        },
        "error": null,
    })
}

/// The envelope of a failed read.
pub fn error_envelope(command: &str, adapter: Option<&Adapter>, error: &SiteError) -> Value {
    json!({
        "ok": false,
        "command": command,
        "adapter": adapter.map(|a| json!({"version": a.version, "hash": a.hash, "source": "bundled"})),
        "channel": null,
        "data": null,
        "meta": null,
        "error": error.json(),
    })
}

/// What `site_check` reports for items: whether they meet the adapter's `[check]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckReport {
    pub count: usize,
    /// Required fields missing in at least one item.
    pub missing: Vec<String>,
    pub ok: bool,
}

/// Checks extracted items against the adapter's `[check]` (or `min_count = 1` and the adapter's
/// required fields when it has none). Used by `site_check` live and by the fixture tests.
pub fn check_items(adapter: &Adapter, items: &[Map<String, Value>]) -> CheckReport {
    let (min_count, required) = match &adapter.check {
        Some(c) => (c.min_count, c.required.clone()),
        None => (1, adapter.required.clone()),
    };
    let missing: Vec<String> = required
        .into_iter()
        .filter(|f| {
            items
                .iter()
                .any(|item| item.get(f).is_none_or(Value::is_null))
        })
        .collect();
    CheckReport {
        count: items.len(),
        ok: items.len() >= min_count && missing.is_empty(),
        missing,
    }
}

/// The flow-shaped steps of a read, in the JSON of `ardia browse flow show`, so the shared flow
/// classifier judges an adapter exactly like a saved data flow: open the address, then read.
pub fn compiled_flow(adapter: &Adapter, channel: ChannelKind, url: &str) -> Value {
    let read = match (channel, adapter.browser.as_ref().map(|b| b.read)) {
        (ChannelKind::Browser, Some(BrowserRead::Snapshot)) => "snapshot",
        _ => "read",
    };
    let mut read_cmd = vec![read.to_owned()];
    if channel == ChannelKind::Browser {
        if let Some(sel) = adapter.browser.as_ref().and_then(|b| b.selector.clone()) {
            read_cmd.push("-s".into());
            read_cmd.push(sel);
        }
    }
    json!({"flow": {
        "name": adapter.command,
        "site": adapter.site,
        "description": adapter.summary,
        "startUrl": url,
        "params": [],
        "steps": [
            {"seq": 1, "command": ["open", url], "action": {"type": "navigate", "value": url}, "url": url},
            {"seq": 2, "command": read_cmd, "action": {"type": "read"}, "url": url},
        ],
    }})
}

// ---- public channels ----

/// One public read, with every address already expanded and checked against the adapter's
/// origins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublicCall {
    /// A GET of `url`.
    Http { url: String },
    /// The GitHub API at `path` (`repos/o/r/issues/1`); `url` is the anonymous REST address of it.
    Github { path: String, url: String },
    /// `yt-dlp` on one video: its metadata, or its subtitles in `lang`.
    Ytdlp {
        video: String,
        transcript: bool,
        lang: String,
    },
}

impl PublicCall {
    /// The address the data comes from (shown in the envelope and taints the turn).
    pub fn url(&self) -> &str {
        match self {
            Self::Http { url } | Self::Github { url, .. } => url,
            Self::Ytdlp { video, .. } => video,
        }
    }
}

/// Runs public reads. The real one is [`channels::Channels`]; tests answer from fixtures.
pub trait Fetcher: Send + Sync {
    fn fetch(&self, adapter: &Adapter, call: &PublicCall) -> Result<Raw, SiteError>;
}

/// The public call of an adapter for `args`.
pub fn public_call(
    adapter: &Adapter,
    args: &BTreeMap<String, String>,
    limit: usize,
) -> Result<PublicCall, SiteError> {
    let public = adapter
        .public
        .as_ref()
        .ok_or_else(|| SiteError::new(ErrorCode::Refused, "this adapter has no public channel"))?;
    let refuse = |url: &str| {
        SiteError::new(
            ErrorCode::Refused,
            format!(
                "The address {} is not one of this adapter's sites.",
                defense::redact_url_secrets(url)
            ),
        )
    };
    let call = match public.kind {
        PublicKind::Http => {
            let url = adapter.expand(public.url.as_deref().unwrap_or(""), args, limit);
            PublicCall::Http { url }
        }
        PublicKind::Github => {
            let path = adapter.expand(public.path.as_deref().unwrap_or(""), args, limit);
            let url = format!("https://api.github.com/{path}");
            PublicCall::Github { path, url }
        }
        PublicKind::Ytdlp => {
            let video = adapter.expand(public.video.as_deref().unwrap_or(""), args, limit);
            let lang = args.get("lang").cloned().unwrap_or_else(|| "en".into());
            PublicCall::Ytdlp {
                video,
                transcript: public.mode.as_deref() == Some("transcript"),
                lang,
            }
        }
    };
    if !adapter.allows(call.url()) {
        return Err(refuse(call.url()));
    }
    Ok(call)
}

/// The fetcher production uses.
pub fn default_fetcher() -> Arc<dyn Fetcher> {
    Arc::new(channels::Channels::default())
}

#[cfg(test)]
mod tests;
