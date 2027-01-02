//! `site_list`, `site_read` and `site_check` on the Ardia upstream (`docs/browser/site-read.md`).
//!
//! A read runs at every level and never asks: before it runs, the adapter's steps (open the
//! address, then read) are judged by the same flow classifier as a saved data flow, and a step it
//! finds anything in is refused, never turned into a card. Every address is checked against the
//! adapter's own origins and the Mono's origin lists. The browser channel uses the conversation's
//! own tab only (`navigate`, then `read` or `snapshot`), with the usual checks after the call.
//! The reply is page content: the gate fences, scans and taints it (`Inner::defend`), and the
//! words of the data are remembered here to spot them being carried to another site.
use super::flow_model;
use super::*;
use crate::mono::browser::risk::Category;
use crate::mono::browser::sites::rules::{self, HealthState};
use crate::mono::browser::sites::{
    self, Adapter, ChannelKind, ErrorCode, Fetcher, Raw, Registry, Request, SiteError, SiteRules,
};
use std::collections::BTreeMap;
use std::time::Instant;

/// The adapters and the public channels an upstream uses.
#[derive(Clone)]
pub(in crate::mono::browser::ardia) struct SiteSetup {
    pub registry: Arc<Registry>,
    pub fetcher: Arc<dyn Fetcher>,
}

impl Default for SiteSetup {
    fn default() -> Self {
        Self {
            registry: Registry::bundled(),
            fetcher: sites::default_fetcher(),
        }
    }
}

/// Why a read that the user turned off does not run.
const DISABLED_NOTE: &str = "Structured site reads are turned off for this Mono in Settings > Browser > Site adapters. Use browser_open and browser_read instead, and do not ask the user to turn them on.";

/// `args` with the defaults the user saved for `command` for every argument the call left out.
fn with_saved_defaults(
    adapter: &Adapter,
    mine: &SiteRules,
    global: &SiteRules,
    args: &Value,
) -> Value {
    let mut map = match args {
        Value::Object(m) => m.clone(),
        Value::Null => serde_json::Map::new(),
        other => return other.clone(),
    };
    for option in adapter.options() {
        if option.name == "limit" || map.get(&option.name).is_some_and(|v| !v.is_null()) {
            continue;
        }
        if let Some(saved) = mine.option(global, &adapter.command, &option.name) {
            map.insert(option.name, Value::String(saved.to_owned()));
        }
    }
    Value::Object(map)
}

/// Records what a failed read says about the adapter.
fn note_failure(command: &str, error: &SiteError) {
    if let Some(state) = HealthState::of_error(error.code) {
        rules::record_health(command, state, &error.message);
    }
}

/// What one read produced, before it is shaped.
struct Read {
    adapter: Adapter,
    channel: ChannelKind,
    raw: Raw,
    items: Vec<serde_json::Map<String, Value>>,
    /// The Ardia profile of the tab that was read (`None`: a public read).
    profile: Option<String>,
}

/// A failed read: the adapter when it was found, and why.
type Failed = Box<(Option<Adapter>, SiteError)>;

impl ArdiaUpstream {
    /// Replaces the adapters and public channels (tests).
    #[cfg(test)]
    pub(in crate::mono::browser) fn set_sites(
        &self,
        registry: Arc<Registry>,
        fetcher: Arc<dyn Fetcher>,
    ) {
        *self.sites.lock().unwrap_or_else(|e| e.into_inner()) = SiteSetup { registry, fetcher };
    }

    /// The Mono's own site choices and the ones for all Monos.
    fn site_rules_now(&self) -> (SiteRules, SiteRules) {
        let mine = self
            .site_rules
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        (mine, rules::global_rules())
    }

    fn site_setup(&self) -> SiteSetup {
        self.sites.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// `site_list {site?}`: the commands, their arguments and fields. Adapters that were refused
    /// (a file that does not load, a hash not in the manifest) are listed with the reason.
    pub(super) fn site_list(&self, args: &Value) -> Result<String, String> {
        let setup = self.site_setup();
        let site = args["site"].as_str().map(|s| s.trim().to_lowercase());
        let wanted = |command: &str| {
            site.as_deref()
                .is_none_or(|s| s.is_empty() || command.split('.').next() == Some(s))
        };
        let (mine, global) = self.site_rules_now();
        let reads_off = mine.reads_off;
        let commands: Vec<Value> = setup
            .registry
            .all()
            .filter(|a| wanted(&a.command))
            .map(|a| {
                let mut described = a.describe();
                described["enabled"] = json!(!reads_off && mine.adapter_on(&global, &a.command));
                described
            })
            .collect();
        let refused: Vec<Value> = setup
            .registry
            .refused_all()
            .iter()
            .filter(|r| r.command.as_deref().is_none_or(wanted))
            .map(|r| json!({"file": r.file, "command": r.command, "reason": r.reason}))
            .collect();
        let mut out = json!({"commands": commands});
        if !refused.is_empty() {
            out["refused"] = Value::Array(refused);
        }
        if reads_off {
            out["note"] = json!(DISABLED_NOTE);
        } else if commands.is_empty() {
            out["note"] = json!("No site command matches. Use browser_open and browser_read.");
        }
        Ok(out.to_string())
    }

    /// `site_read`: one structured read, answered with the envelope (an error envelope is the
    /// tool's error).
    pub(super) fn site_read(&self, id: i64, args: &Value) -> Result<String, String> {
        let started = Instant::now();
        let mut request = match Request::parse(args) {
            Ok(r) => r,
            Err(message) => {
                let command = args["command"].as_str().unwrap_or("").to_owned();
                let error = SiteError::new(ErrorCode::InvalidArgs, message);
                return Err(sites::error_envelope(&command, None, &error).to_string());
            }
        };
        if request.limit.is_none() {
            let (mine, global) = self.site_rules_now();
            request.limit = mine
                .option(&global, &request.command, "limit")
                .and_then(|v| v.parse().ok());
        }
        let limit_hint = request.limit;
        // The profile the read is made in, when it uses the browser.
        let named = args["profile"]
            .as_str()
            .map(str::trim)
            .filter(|p| !p.is_empty());
        let wanted = match named {
            Some(profile) => self.profile_for(Some(profile))?,
            None => self.acting_profile(id),
        };
        let _pin = self.pin(id, wanted);
        self.conv(id, |c| c.named = named.is_some());
        let read = self.site_run(id, &request.command, &request.args, limit_hint);
        self.conv(id, |c| c.named = false);
        match read {
            Ok(read) => {
                let shaped = match sites::shape(&read.adapter, &request, read.items) {
                    Ok(s) => s,
                    Err(error) => {
                        note_failure(&request.command, &error);
                        self.site_audit(id, &request.command, Some(&read.adapter), "", 0, &error);
                        return Err(sites::error_envelope(
                            &request.command,
                            Some(&read.adapter),
                            &error,
                        )
                        .to_string());
                    }
                };
                let meta = sites::Meta {
                    channel: read.channel,
                    url: read.raw.url.clone(),
                    elapsed_ms: started.elapsed().as_millis(),
                };
                let envelope = sites::ok_envelope(&read.adapter, &shaped, &meta);
                rules::record_health(&request.command, HealthState::Ok, "");
                // What the Mono reads is remembered (in memory) to spot it being sent elsewhere.
                self.note_read(id, &read.raw.url, &shaped.text);
                let entry = format!(
                    "{} {} count={} ok",
                    read.adapter.command,
                    short_hash(&read.adapter.hash),
                    shaped.count
                );
                self.audit(id, "site_read", &read.raw.url, &entry);
                Ok(format!(
                    "{}{}",
                    match read.profile.as_deref().and_then(|p| self.named_profile(p)) {
                        Some(name) => format!(
                            "{}Ardia profile: {name}\n",
                            reply_header(read.channel, &read.raw.url)
                        ),
                        None => reply_header(read.channel, &read.raw.url),
                    },
                    envelope
                ))
            }
            Err(failed) => {
                let (adapter, error) = *failed;
                note_failure(&request.command, &error);
                self.site_audit(id, &request.command, adapter.as_ref(), "", 0, &error);
                Err(sites::error_envelope(&request.command, adapter.as_ref(), &error).to_string())
            }
        }
    }

    /// `site_check {command}`: runs the adapter on the public page its `[check]` names and says
    /// whether the result still has the expected shape. No data is returned.
    pub(super) fn site_check(&self, id: i64, args: &Value) -> Result<String, String> {
        let command = args["command"].as_str().unwrap_or("").trim().to_owned();
        if command.is_empty() {
            return Err("site_check needs `command` (see site_list).".into());
        }
        let setup = self.site_setup();
        let Some(adapter) = setup.registry.get(&command).cloned() else {
            return Err(format!(
                "`{command}` is not a site command. Call site_list."
            ));
        };
        let Some(check) = adapter.check.clone() else {
            return Err(format!("`{command}` has no check page."));
        };
        let check_args = Value::Object(
            check
                .args
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect(),
        );
        let started = Instant::now();
        // A browser check moves the tab, so its reply names the page like any page reply
        // (`- Page URL:`) and the gate's remembered page stays current. A public check does not.
        let mut header = String::new();
        let report = match self.site_run(id, &command, &check_args, None) {
            Ok(read) => {
                if read.channel == ChannelKind::Browser {
                    header = reply_header(read.channel, &read.raw.url);
                }
                let report = sites::check_items(&read.adapter, &read.items);
                if report.ok {
                    rules::record_health(&command, HealthState::Ok, "");
                } else {
                    rules::record_health(
                        &command,
                        HealthState::Changed,
                        "the reply lost its shape",
                    );
                }
                json!({
                    "command": command,
                    "ok": report.ok,
                    "channel": read.channel.name(),
                    "count": report.count,
                    "min_count": check.min_count,
                    "missing_fields": report.missing,
                    "elapsed_ms": started.elapsed().as_millis() as u64,
                    "error": null,
                })
            }
            Err(failed) => {
                note_failure(&command, &failed.1);
                json!({
                    "command": command,
                    "ok": false,
                    "count": 0,
                    "elapsed_ms": started.elapsed().as_millis() as u64,
                    "error": failed.1.json(),
                })
            }
        };
        let entry = format!(
            "check {command} {} {}",
            short_hash(&adapter.hash),
            if report["ok"] == true { "ok" } else { "failed" }
        );
        self.audit(id, "site_check", "", &entry);
        Ok(format!("{header}{report}"))
    }

    /// Finds the adapter, checks the arguments, then tries its channels in order.
    fn site_run(
        &self,
        id: i64,
        command: &str,
        args: &Value,
        limit: Option<usize>,
    ) -> Result<Read, Failed> {
        let setup = self.site_setup();
        let Some(adapter) = setup.registry.get(command).cloned() else {
            let error = match setup.registry.refused(command) {
                Some(refused) => SiteError::new(
                    ErrorCode::Refused,
                    format!("`{command}` is not run: {}.", refused.reason),
                ),
                None => SiteError::new(
                    ErrorCode::InvalidArgs,
                    format!("`{command}` is not a site command. Call site_list to see them."),
                ),
            };
            return Err(Box::new((None, error)));
        };
        let fail = |error: SiteError| Box::new((Some(adapter.clone()), error));
        let (mine, global) = self.site_rules_now();
        if mine.reads_off {
            return Err(fail(SiteError::new(ErrorCode::Disabled, DISABLED_NOTE)));
        }
        if !mine.adapter_on(&global, command) {
            return Err(fail(SiteError::new(
                ErrorCode::Disabled,
                format!("`{command}` is turned off in Settings > Browser > Site adapters. Use browser_open and browser_read instead, and do not ask the user to turn it on."),
            )));
        }
        let channels: Vec<ChannelKind> = adapter
            .channels
            .iter()
            .copied()
            .filter(|c| *c == ChannelKind::Browser || mine.channel_on(&global, &adapter.site))
            .collect();
        if channels.is_empty() {
            return Err(fail(SiteError::new(
                ErrorCode::Disabled,
                format!("The public channel for {} is turned off in Settings > Browser > Site adapters. Use browser_open and browser_read instead, and do not ask the user to turn it on.", adapter.site),
            )));
        }
        let args = with_saved_defaults(&adapter, &mine, &global, args);
        let values = adapter
            .check_args(&args)
            .map_err(|m| fail(SiteError::new(ErrorCode::InvalidArgs, m)))?;
        let limit = limit
            .or_else(|| {
                mine.option(&global, command, "limit")
                    .and_then(|v| v.parse().ok())
            })
            .unwrap_or(adapter.default_limit)
            .min(adapter.max_limit);
        let mut last: Option<SiteError> = None;
        for (index, channel) in channels.iter().copied().enumerate() {
            let more = index + 1 < channels.len();
            let outcome = self.site_channel(id, &adapter, channel, &values, limit, &setup);
            match outcome {
                Ok(read) => return Ok(read),
                Err(error)
                    if more
                        && (error.code.falls_through()
                            || error.code == ErrorCode::BlockedOrigin) =>
                {
                    last = Some(error);
                }
                Err(error) => return Err(fail(error)),
            }
        }
        Err(fail(last.unwrap_or_else(|| {
            SiteError::new(
                ErrorCode::Unavailable,
                "No channel of this adapter could run.",
            )
        })))
    }

    fn site_channel(
        &self,
        id: i64,
        adapter: &Adapter,
        channel: ChannelKind,
        values: &BTreeMap<String, String>,
        limit: usize,
        setup: &SiteSetup,
    ) -> Result<Read, SiteError> {
        let (url, call) = match channel {
            ChannelKind::Public => {
                let call = sites::public_call(adapter, values, limit)?;
                (call.url().to_owned(), Some(call))
            }
            ChannelKind::Browser => {
                let open = adapter
                    .browser
                    .as_ref()
                    .map(|b| adapter.expand(&b.open, values, limit))
                    .unwrap_or_default();
                if !adapter.allows(&open) {
                    return Err(SiteError::new(
                        ErrorCode::Refused,
                        "The address is not one of this adapter's sites.",
                    ));
                }
                (open, None)
            }
        };
        if let Err(refusal) = self.config().origins.check(&url) {
            return Err(SiteError::new(
                ErrorCode::BlockedOrigin,
                tabs_origin_refusal(refusal),
            ));
        }
        self.site_classify(id, adapter, channel, &url)?;
        let (raw, profile) = match call {
            Some(call) => (setup.fetcher.fetch(adapter, &call)?, None),
            None => self.site_browser(id, adapter, &url)?,
        };
        // A redirect may only land on the adapter's own sites, and never on a blocked one.
        if !adapter.allows(&raw.url) {
            return Err(SiteError::new(
                ErrorCode::Refused,
                "The read ended on a site that is not one of this adapter's sites, so nothing was read.",
            ));
        }
        if let Err(refusal) = self.config().origins.check(&raw.url) {
            return Err(SiteError::new(
                ErrorCode::BlockedOrigin,
                tabs_origin_refusal(refusal),
            ));
        }
        if let Some(error) = sites::detect(adapter, &raw) {
            return Err(error);
        }
        let items = sites::extract_items(adapter, channel, &raw)?;
        Ok(Read {
            adapter: adapter.clone(),
            channel,
            raw,
            items,
            profile,
        })
    }

    /// The adapter's steps for this address, judged by the flow classifier. Anything it finds is
    /// a refusal: a read at Read only can not ask.
    fn site_classify(
        &self,
        id: i64,
        adapter: &Adapter,
        channel: ChannelKind,
        url: &str,
    ) -> Result<(), SiteError> {
        let data = sites::compiled_flow(adapter, channel, url);
        let flow = flow_model::parse_flow(&data, &adapter.command, &adapter.site).map_err(|e| {
            SiteError::new(
                ErrorCode::Refused,
                format!("The adapter's steps could not be checked ({e})."),
            )
        })?;
        let classified = self.classify_flow(id, flow, &BTreeMap::new());
        if let Some(refusal) = classified.refusal {
            return Err(SiteError::new(ErrorCode::Refused, refusal.text));
        }
        if classified.categories.is_empty() {
            return Ok(());
        }
        if classified
            .categories
            .iter()
            .all(|c| matches!(c, Category::Tainted | Category::Injection))
        {
            return Err(SiteError::new(
                ErrorCode::Refused,
                "The arguments carry text read on another site, so this read is not run on its own. Use browser_open, which asks the user when it needs to.",
            ));
        }
        let names: Vec<&str> = classified.categories.iter().map(|c| c.as_str()).collect();
        self.audit(
            id,
            "site_read",
            url,
            &format!(
                "adapter bug: {} {} classified as {}",
                adapter.command,
                short_hash(&adapter.hash),
                names.join(",")
            ),
        );
        Err(SiteError::new(
            ErrorCode::Refused,
            format!(
                "zptah's check found a risky step in this adapter ({}), so it is not run. Use the browser tools instead.",
                names.join(", ")
            ),
        ))
    }

    /// The browser channel: the conversation's own tab goes to `url`, then reads it. The page it
    /// ends on must be one of the adapter's sites.
    fn site_browser(
        &self,
        id: i64,
        adapter: &Adapter,
        url: &str,
    ) -> Result<(Raw, Option<String>), SiteError> {
        let browser = adapter
            .browser
            .as_ref()
            .ok_or_else(|| SiteError::new(ErrorCode::Refused, "no browser channel"))?;
        let unavailable = |m: String| SiteError::new(ErrorCode::Unavailable, clean(&m));
        self.ready(id).map_err(unavailable)?;
        // Never in the user's own tab or in a popup (a login window would be lost): when the
        // conversation works in one, the read gets a new tab of its own.
        // Nor in a tab of another profile than the one the read is for.
        let wanted = self.acting_profile(id);
        let new_tab = self.conv(id, |c| c.bound.clone()).is_some_and(|tab| {
            self.is_user_tab(id, &tab)
                || self.is_popup(id, &tab)
                || self.tab_profile(id, &tab).is_some_and(|p| p != wanted)
        });
        if new_tab {
            self.open_in(id, url, Some(&wanted), false)
                .map_err(unavailable)?;
        } else {
            self.navigate(id, url).map_err(unavailable)?;
        }
        let mut cmd: Vec<&str> = vec![match browser.read {
            sites::BrowserRead::Text => "read",
            sites::BrowserRead::Snapshot => "snapshot",
        }];
        if let Some(selector) = browser.selector.as_deref() {
            cmd.extend(["-s", selector]);
        }
        let (data, tab) = self.in_tab(id, &cmd, &[]).map_err(unavailable)?;
        let read_in = self.tab_profile(id, &tab);
        let page = match browser.read {
            sites::BrowserRead::Text => data["finalUrl"]
                .as_str()
                .or_else(|| data["url"].as_str())
                .filter(|u| !u.is_empty())
                .map(str::to_owned),
            sites::BrowserRead::Snapshot => None,
        };
        let page = match page {
            Some(p) => p,
            None => self.current_url(id).map_err(unavailable)?,
        };
        self.after(id, &tab, &page, "site_read")
            .map_err(|m| SiteError::new(ErrorCode::BlockedOrigin, clean(&m)))?;
        self.guard_first_read(id, "browser_read", &page)
            .map_err(|m| SiteError::new(ErrorCode::Refused, clean(&m)))?;
        let body = match browser.read {
            sites::BrowserRead::Text => data["content"].as_str().unwrap_or(""),
            sites::BrowserRead::Snapshot => data["snapshot"].as_str().unwrap_or(""),
        };
        let raw = Raw {
            status: 200,
            body: cap(body),
            url: page,
            retry_after_s: None,
        };
        Ok((raw, read_in))
    }

    /// One audit row per failed call: command, adapter hash, the error code. Never data.
    fn site_audit(
        &self,
        id: i64,
        command: &str,
        adapter: Option<&Adapter>,
        url: &str,
        count: usize,
        error: &SiteError,
    ) {
        let hash = adapter.map(|a| short_hash(&a.hash)).unwrap_or_default();
        let command: String = command
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_'))
            .take(60)
            .collect();
        self.audit(
            id,
            "site_read",
            url,
            &format!("{command} {hash} count={count} error={}", error.code.name()),
        );
    }
}

/// The first 12 hex digits of a `sha256:` hash.
fn short_hash(hash: &str) -> String {
    let hex = hash.strip_prefix("sha256:").unwrap_or(hash);
    format!("sha256:{}", &hex[..hex.len().min(12)])
}

/// The first lines of a reply. A browser read moved the tab, so it names the page like any page
/// reply (`- Page URL:`, which the gate remembers); a public read names where the data came from
/// (`- Source URL:`, which the gate taints the turn with but does not take as the tab's page).
fn reply_header(channel: ChannelKind, url: &str) -> String {
    match channel {
        ChannelKind::Browser => format!("{}### Site read\n", header(url, "")),
        ChannelKind::Public => format!(
            "### Site read\n- Source URL: {}\n",
            defense::redact_url_secrets(&one_line(url))
        ),
    }
}
