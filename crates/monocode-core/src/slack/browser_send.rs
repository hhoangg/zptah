//! Sending to Dot as the owner: Dot (a ChatGPT Dots agent) ignores every message that carries a
//! `bot_id` or `app_id` and answers only its owner. So a message for Dot is typed by the owner's
//! own Slack web session, in the owner's Ardia browser, through the app's Ardia layer
//! (`mono::browser::ardia::controller`). Then the Web API finds the posted message (owner + text)
//! so its thread can be watched.
//!
//! The browser part sits behind [`Driver`], so the sequence is tested without a browser.
use crate::mono::browser::ardia::{
    self,
    controller::{Bound, SingleTab},
    runner::Failure,
    ArdiaProfile, Controller,
};
use serde_json::Value;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The `ardia browse` session the Slack sender uses. It works in one tab per profile, for every
/// send. Only tabs zptah opened for this session are bound, typed in or closed: never one of the
/// user's ([`Controller::bind_single_tab`]). The tab closes when nothing was sent for
/// [`ardia::controller::STALE_SESSION_MINUTES`].
///
/// [`session_name`] adds the zptah instance, so two installs never share a session, and the profile,
/// so two Dots with a profile each keep their own tab.
const SESSION: &str = "zptah-slack";
/// The sender's session name for one zptah instance ([`Controller::instance`]) and profile id.
pub fn session_name(instance: &str, profile: &str) -> String {
    let profile: String = profile
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    if instance.is_empty() {
        format!("{SESSION}-{profile}")
    } else {
        format!("{SESSION}-{instance}-{profile}")
    }
}
/// The owner of the sender's tabs in the Ardia controller's table.
const TAB_OWNER: &str = "slack";
/// The key the sender's sends run under, with the profile (they are serialised in each).
const TURN: &str = "slack-send";
/// The pause before a bind of the sender's tab is tried again.
const BIND_DELAY: Duration = Duration::from_millis(500);
/// Each browser step's timeout.
const STEP: Duration = Duration::from_secs(15);
/// How long the composer may take to appear after the page opens.
const COMPOSER_WAIT: Duration = Duration::from_secs(20);
/// How long Slack's member list may take to offer the mention.
const MENTION_WAIT: Duration = Duration::from_millis(1500);

/// The least time left with which typing starts: a message half typed stays as a draft.
pub const TYPING_MIN: Duration = Duration::from_secs(15);
/// What typing needs besides one second for each line.
const TYPING_BASE: Duration = Duration::from_secs(5);
const NO_TIME: &str = "There was not enough time left to type the message in Slack.";

/// The browser steps the sender needs.
pub trait Driver {
    /// Ardia is up and the profile usable; never launches it.
    fn ready(&self) -> Result<(), String>;
    /// Shows `url` in the sender's own tab (reused when it still exists, else opened).
    fn show(&self, url: &str) -> Result<(), String>;
    /// The interactive snapshot's refs: `{eN: {role, name}}`.
    fn refs(&self) -> Result<Value, String>;
    /// How many elements of the page match the CSS `selector` now (no waiting for one).
    fn count(&self, selector: &str) -> Result<u64, String>;
    fn type_text(&self, target: &str, text: &str) -> Result<(), String>;
    fn press(&self, target: &str, key: &str) -> Result<(), String>;
    fn click(&self, target: &str) -> Result<(), String>;
    fn pause(&self, how_long: Duration);
    /// How long the composer may take to appear.
    fn composer_wait(&self) -> Duration {
        COMPOSER_WAIT
    }
    /// How long keys may still be typed.
    fn left(&self) -> Duration {
        Duration::MAX
    }
}

/// The Slack web client address of a channel, or of a thread in it.
pub fn client_url(team_id: &str, channel: &str, thread_ts: Option<&str>) -> String {
    match thread_ts {
        Some(ts) => {
            format!("https://app.slack.com/client/{team_id}/{channel}/thread/{channel}-{ts}")
        }
        None => format!("https://app.slack.com/client/{team_id}/{channel}"),
    }
}

/// The message composer among the snapshot's refs: the textbox Slack names "Reply …" in a thread
/// pane, "Message …" in a channel. Only the kind asked for: the channel box is on the page next to
/// an open thread (and can render first), and a reply box of an earlier thread can still be open
/// next to the channel.
pub fn find_composer(refs: &Value, thread: bool) -> Option<String> {
    let want = if thread { "reply" } else { "message" };
    refs.as_object()?
        .iter()
        .find(|(_, item)| {
            item["role"].as_str() == Some("textbox")
                && item["name"]
                    .as_str()
                    .is_some_and(|name| name.to_ascii_lowercase().starts_with(want))
        })
        .map(|(id, _)| id.clone())
}

/// The links a thread's replies carry (their timestamps name the thread). The address does not say
/// which thread is open: Slack drops `/thread/…` from it once the page has loaded.
fn reply_links(thread_ts: &str) -> String {
    format!("a[href*=\"thread_ts={thread_ts}\"]")
}

/// The suggestion in Slack's mention list that is Dot: an option whose name holds `handle` as a
/// whole word (case aside). Never the first or a fuzzy match: `kimdat546_mono` is not
/// `kimdat546-mono`. `None` when no option, or more than one, is exactly Dot.
pub fn find_mention(refs: &Value, handle: &str) -> Option<String> {
    let handle = handle.trim().trim_start_matches('@').to_lowercase();
    if handle.is_empty() {
        return None;
    }
    let mut found = refs.as_object()?.iter().filter(|(_, item)| {
        matches!(
            item["role"].as_str(),
            Some("option" | "listitem" | "menuitem")
        ) && item["name"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .split(|c: char| c.is_whitespace() || matches!(c, '@' | '(' | ')' | ',' | '·'))
            .any(|word| word == handle)
    });
    let first = found.next()?;
    // Two options both named exactly so: not sure which is Dot, so none is picked.
    found.next().is_none().then(|| first.0.clone())
}

/// `text` without the case-insensitive occurrences of `at` (`@handle`) that end the word. Matching
/// is on characters, never on byte offsets of a lowercased copy: a character can change its length
/// when lowercased (`İ` becomes two characters).
fn remove_handle(text: &str, at: &str) -> String {
    let want: Vec<char> = at.chars().flat_map(char::to_lowercase).collect();
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        // The end of the source characters whose lowercase forms spell `want`.
        let mut lowered = 0;
        let mut end = i;
        let mut matched = false;
        while end < chars.len() && lowered < want.len() {
            let piece: Vec<char> = chars[end].to_lowercase().collect();
            if want[lowered..].len() < piece.len()
                || want[lowered..lowered + piece.len()] != piece[..]
            {
                break;
            }
            lowered += piece.len();
            end += 1;
            matched = lowered == want.len();
        }
        if matched {
            let whole = !chars
                .get(end)
                .is_some_and(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if !whole {
                out.extend(&chars[i..end]);
            }
            i = end;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// `text` with every mention of Dot (`<@DOT>` or `@handle`) taken out: a follow-up goes in Dot's
/// own thread, where Dot answers its owner anyway, and a typed `@…` opens Slack's member list,
/// whose first fuzzy match the next Enter would pick (seen live: another member got mentioned).
pub fn without_dot_mentions(text: &str, dot: &str, handle: &str) -> String {
    let handle = handle.trim().trim_start_matches('@');
    let mut out = text.to_owned();
    if !dot.is_empty() {
        out = out.replace(&format!("<@{dot}>"), "");
    }
    if !handle.is_empty() {
        out = remove_handle(&out, &format!("@{handle}"));
    }
    out.lines()
        .map(|l| {
            l.split(' ')
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// Types `@handle`, picks the suggestion that is exactly Dot ([`find_mention`]), then the text,
/// and sends it. A line break becomes Shift+Enter, so only the final Enter sends. A line holding
/// an `@` is followed by Escape, so an open member list cannot turn the next key into a mention.
pub fn type_message(
    driver: &dyn Driver,
    url: &str,
    thread: Option<&str>,
    handle: &str,
    text: &str,
) -> Result<(), String> {
    type_message_tracked(driver, url, thread, handle, text, &mut false)
}

/// [`type_message`], setting `typing` once the first keystroke went to the composer: from then on
/// a failure may have left a draft or sent the message, so the caller must not send it again.
pub fn type_message_tracked(
    driver: &dyn Driver,
    url: &str,
    thread: Option<&str>,
    handle: &str,
    text: &str,
    typing: &mut bool,
) -> Result<(), String> {
    driver.ready()?;
    driver.show(url)?;
    let started = Instant::now();
    let composer = loop {
        let found = find_composer(&driver.refs()?, thread.is_some());
        // The tab is reused: a reply box counts only once the page shows a reply of the asked
        // thread. A thread without replies has none, so it is never typed into here.
        let unproven = match (&found, thread) {
            (Some(_), Some(ts)) => driver.count(&reply_links(ts))? == 0,
            _ => false,
        };
        if let Some(found) = found.filter(|_| !unproven) {
            break found;
        }
        if driver.left() < TYPING_MIN {
            return Err(NO_TIME.into());
        }
        if started.elapsed() >= driver.composer_wait() {
            return Err(match (thread.is_some(), unproven) {
                (_, true) => "Slack showed no reply of the asked thread (a thread without replies can not be told from another), so nothing was typed.",
                (true, false) => "The thread's reply box did not appear in Slack, so nothing was typed. Sign in to Slack (app.slack.com) in Ardia and try again.",
                (false, false) => "The Slack message box did not appear. Sign in to Slack (app.slack.com) in Ardia and try again.",
            }
            .into());
        }
        driver.pause(Duration::from_secs(1));
    };
    let target = format!("@{composer}");
    // Checked before the first key, so a message that can not be finished is not started.
    let lines = u64::try_from(text.split('\n').count()).unwrap_or(u64::MAX);
    if driver.left() < TYPING_MIN.max(TYPING_BASE.saturating_add(Duration::from_secs(lines))) {
        return Err(NO_TIME.into());
    }
    *typing = true;
    let mut lines = text.split('\n').map(|l| l.trim_end_matches('\r'));
    let first = lines.next().unwrap_or("");
    if thread.is_some() {
        // Dot answers every message of its owner in its own thread: no mention there.
        driver.type_text(&target, first)?;
    } else {
        driver.type_text(&target, &format!("@{}", handle.trim_start_matches('@')))?;
        driver.pause(MENTION_WAIT);
        match find_mention(&driver.refs()?, handle) {
            Some(option) => driver.click(&format!("@{option}"))?,
            // Not offered, or not surely Dot: leave the handle as plain text (the send then
            // reports that Dot was not mentioned) rather than mention someone else.
            None => driver.press(&target, "Escape")?,
        }
        driver.type_text(&target, &format!(" {first}"))?;
    }
    close_member_list(driver, &target, first)?;
    for line in lines {
        driver.press(&target, "Shift+Enter")?;
        if !line.is_empty() {
            driver.type_text(&target, line)?;
            close_member_list(driver, &target, line)?;
        }
    }
    driver.press(&target, "Enter")
}

/// Escape after a typed `@`, so the member list it opened cannot take the next Shift+Enter or
/// Enter as the pick of its first match.
fn close_member_list(driver: &dyn Driver, target: &str, typed: &str) -> Result<(), String> {
    if typed.contains('@') {
        driver.press(target, "Escape")?;
    }
    Ok(())
}

/// A message typed as the owner and not yet seen coming back.
struct OwnSend {
    channel: String,
    /// The thread it was typed into; `None` for a new root.
    thread: Option<String>,
    /// The owner's user id, who the echo comes from.
    user: String,
    text: String,
    at: Instant,
}

/// The messages typed as the owner in the last [`OWN_ECHO_WINDOW`]. Their own Socket Mode event is
/// not a reply, so the listener drops it (it can arrive before the send has found and registered
/// the message). The echo must match channel, thread, sender and text, so the owner's other
/// messages are never swallowed.
static OWN_SENDS: std::sync::Mutex<Vec<OwnSend>> = std::sync::Mutex::new(Vec::new());
const OWN_ECHO_WINDOW: Duration = Duration::from_secs(90);

/// Notes a message about to be typed as `user` (the owner) in `channel`, in `thread` when given.
pub fn expect_own(channel: &str, thread: Option<&str>, user: &str, typed: &str) {
    let want: String = letters(typed).chars().take(40).collect();
    if want.is_empty() || user.is_empty() {
        return;
    }
    let mut own = OWN_SENDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    own.retain(|s| s.at.elapsed() < OWN_ECHO_WINDOW);
    own.push(OwnSend {
        channel: channel.to_owned(),
        thread: thread.map(str::to_owned),
        user: user.to_owned(),
        text: want,
        at: Instant::now(),
    });
}

/// Whether `msg` is the echo of a message typed as the owner (taken once): same channel, thread
/// and sender, the typed text, and within [`OWN_ECHO_WINDOW`] of the send.
pub fn take_own(msg: &super::events::Incoming) -> bool {
    let mut own = OWN_SENDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    own.retain(|s| s.at.elapsed() < OWN_ECHO_WINDOW);
    let text = letters(&unescape(&msg.text));
    // A root echo carries no thread (or its own ts as thread).
    let in_thread = msg.thread_ts.as_deref().filter(|t| *t != msg.ts);
    match own.iter().position(|s| {
        s.channel == msg.channel
            && s.thread.as_deref() == in_thread
            && s.user == msg.user
            && text.contains(s.text.as_str())
    }) {
        Some(at) => {
            own.remove(at);
            true
        }
        None => false,
    }
}

/// Letters and digits only, lower case: Slack rewrites `&`, `<`, links and mentions.
fn letters(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Slack's three escapes (`&amp;`, `&lt;`, `&gt;`) undone, so posted text compares with typed text.
fn unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The message the owner just posted: by `owner`, after `after`, whose text carries the start of
/// what was typed. Answers its ts and whether it holds a real mention of `dot`.
pub fn find_posted(
    messages: &[Value],
    owner: &str,
    after: &str,
    typed: &str,
    dot: &str,
) -> Option<(String, bool)> {
    let want: String = letters(typed).chars().take(40).collect();
    if want.is_empty() {
        // Nothing to match on: any message of the owner would do, so none is taken.
        return None;
    }
    messages
        .iter()
        .filter(|m| m["user"].as_str() == Some(owner) && m["bot_id"].is_null())
        .filter(|m| {
            m["ts"]
                .as_str()
                .is_some_and(|ts| super::api::ts_after(ts, after))
        })
        .find(|m| letters(&unescape(m["text"].as_str().unwrap_or(""))).contains(&want))
        .map(|m| {
            let text = m["text"].as_str().unwrap_or("");
            (
                m["ts"].as_str().unwrap_or_default().to_owned(),
                text.contains(&format!("<@{dot}>")),
            )
        })
}

/// The Ardia driver: the process-wide controller and its `ardia browse` session.
pub struct Ardia {
    pub profile: String,
    pub(crate) controller: Arc<Controller>,
    pub(crate) bind_delay: Duration,
    /// No key is typed from this time on (the controller's clock).
    pub(crate) until: u64,
    /// The tab [`Driver::show`] bound.
    pub(crate) bound: Mutex<Option<String>>,
}

fn failure(what: &str, failure: Failure) -> String {
    format!("Ardia could not {what}: {}", failure.text())
}

const NOT_LISTED: &str = "not_listed";

fn left_tab() -> Failure {
    Failure::Refused {
        code: Some("wrong_tab".into()),
        message: "The browser is not on zptah's Slack tab, so nothing more was done.".into(),
        data: Box::new(Value::Null),
    }
}

/// Ardia's profiles, or why they cannot be listed (Ardia is not running, for one).
pub fn profiles() -> Result<Vec<ArdiaProfile>, String> {
    ardia::controller().profiles().map_err(|r| r.message())
}

/// The id of the profile `configured` means. It is an id or a name as Ardia shows it (compared
/// without case); empty means Ardia's only profile. An unknown or ambiguous name is an error that
/// says what to type instead.
pub fn pick_profile(configured: &str, profiles: &[ArdiaProfile]) -> Result<String, String> {
    let want = configured.trim();
    let names = || {
        profiles
            .iter()
            .map(|p| format!("'{}'", if p.name.is_empty() { &p.id } else { &p.name }))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if want.is_empty() {
        return match profiles {
            [only] => Ok(only.id.clone()),
            [] => Err("Ardia has no profile.".into()),
            _ => Err(format!("Ardia has several profiles ({}): enter the one where you are signed in to Slack in Settings > Integrations > Slack > Ardia profile.", names())),
        };
    }
    if let Some(p) = profiles.iter().find(|p| p.id == want) {
        return Ok(p.id.clone());
    }
    let named: Vec<&ArdiaProfile> = profiles
        .iter()
        .filter(|p| p.name.to_lowercase() == want.to_lowercase())
        .collect();
    match named.as_slice() {
        [one] => Ok(one.id.clone()),
        [] if profiles.is_empty() => Err("Ardia has no profile.".into()),
        [] => Err(format!(
            "Ardia has no profile named '{want}'. Its profiles: {}.",
            names()
        )),
        several => Err(format!(
            "Several Ardia profiles are named '{want}' (ids {}): enter the id of the one you mean.",
            several
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

impl Ardia {
    /// The profile to use: the configured one (a name as Ardia shows it, or an id), else Ardia's
    /// only profile.
    pub fn resolve(configured: &str) -> Result<Self, String> {
        let profiles = profiles()?;
        Ok(Self {
            profile: pick_profile(configured, &profiles)?,
            controller: ardia::controller().clone(),
            bind_delay: BIND_DELAY,
            until: u64::MAX,
            bound: Mutex::new(None),
        })
    }

    /// Keeps the ids of the sender's tabs in `file`, so a later run of the app closes them.
    pub(crate) fn keep_tabs_in(&self, file: Option<&std::path::Path>) {
        if let Some(file) = file {
            self.controller.set_state_file(file.to_path_buf());
        }
    }

    /// The browse session of this zptah instance.
    pub(crate) fn session(&self) -> String {
        session_name(&self.controller.instance(), &self.profile)
    }

    /// The key a send in this profile runs under.
    pub(crate) fn turn(&self) -> String {
        format!("{TURN}-{}", self.profile)
    }

    /// The tab `show` bound, the only one this sender works in. The session may hold another: one
    /// the user looks at is left alone.
    fn tab(&self) -> Result<String, Failure> {
        let bound = self.bound.lock().unwrap_or_else(PoisonError::into_inner);
        bound.clone().ok_or_else(left_tab)
    }

    /// One command in the sender's tab. `ardia browse` acts in whatever tab its session is on,
    /// so that is checked first: nothing is read or typed anywhere else.
    fn browse(&self, cmd: &[&str], values: &[&str]) -> Result<Value, Failure> {
        let tab = self.tab()?;
        let listed = self.run(&["tab", "list"], &[])?;
        let on = listed["tabs"]
            .as_array()
            .and_then(|tabs| tabs.iter().find(|t| t["active"] == true));
        match on {
            Some(t) if t["appTabId"] == tab.as_str() || t["targetId"] == tab.as_str() => {
                self.run(cmd, values)
            }
            Some(_) => Err(left_tab()),
            // Ardia leaves out a page still on `about:blank`, as a new tab's can be.
            None => Err(Failure::Refused {
                code: Some(NOT_LISTED.into()),
                message: "The Slack tab is still loading.".into(),
                data: Box::new(Value::Null),
            }),
        }
    }

    /// One command in the sender's session. None starts once the time is up.
    fn run(&self, cmd: &[&str], values: &[&str]) -> Result<Value, Failure> {
        let step = STEP.min(self.left());
        if step.is_zero() {
            return Err(Failure::BudgetSpent);
        }
        self.controller
            .cli()
            .browse_timeout(&self.session(), cmd, values, step)
    }
}

/// The workspace in the address of a signed-in Slack page (`/client/T…`).
pub fn team_in(address: &str) -> Option<String> {
    let url = url::Url::parse(address).ok()?;
    if url.host_str() != Some("app.slack.com") {
        return None;
    }
    let mut path = url.path_segments()?;
    let team = (path.next() == Some("client"))
        .then(|| path.next())
        .flatten()?;
    let valid = team.starts_with(['T', 'E']) && team.chars().all(|c| c.is_ascii_alphanumeric());
    (valid && team.len() > 1).then(|| team.to_owned())
}

impl Ardia {
    /// Opens Slack in the sender's own tab and answers the workspace it is signed in to. Slack
    /// answers a signed-out browser with its sign-in page.
    pub(crate) fn signed_in_team(&self) -> Result<String, String> {
        self.ready()?;
        self.show("https://app.slack.com/client")?;
        let started = Instant::now();
        loop {
            let data = match self.browse(&["get", "url"], &[]) {
                // A new tab Ardia does not list yet: it is still loading.
                Err(f) if f.code() == Some(NOT_LISTED) => Value::Null,
                other => other.map_err(|f| failure("read the Slack page's address", f))?,
            };
            if let Some(team) = data["url"].as_str().and_then(team_in) {
                return Ok(team);
            }
            if started.elapsed() >= COMPOSER_WAIT || self.left().is_zero() {
                return Err("This profile is not signed in to Slack. Open Ardia, sign in at app.slack.com and check again.".into());
            }
            self.pause(Duration::from_secs(1));
        }
    }
}

impl Ardia {
    /// Loads `url` in the sender's tab, which is named to Ardia. Never `ardia browse open`: it
    /// opens a tab of the default profile instead, and the session moves there.
    fn load(&self, url: &str) -> Result<(), String> {
        let failed = |f| failure("open Slack", f);
        let tab = self.tab().map_err(failed)?;
        let params = serde_json::json!({ "url": url }).to_string();
        let sent = self
            .browse(&["cdp", "--target", &tab], &["Page.navigate", &params])
            .map_err(failed)?;
        let result = match &sent["result"] {
            Value::Null => &sent,
            result => result,
        };
        if let Some(why) = result["errorText"].as_str().filter(|w| !w.is_empty()) {
            return Err(format!("Ardia could not open Slack: {why}"));
        }
        // The page before is still there until this one loads.
        self.browse(&["wait", "--load", "load"], &[])
            .map(drop)
            .map_err(failed)
    }
}

impl Driver for Ardia {
    fn ready(&self) -> Result<(), String> {
        self.controller
            .check_live(&self.profile, false)
            .map(drop)
            .map_err(|r| format!("Ardia is not ready: {}", r.message()))
    }

    fn show(&self, url: &str) -> Result<(), String> {
        let session = self.session();
        self.controller.touch_tabs(&session, &self.turn());
        let remember = |tab: Option<String>| {
            *self.bound.lock().unwrap_or_else(PoisonError::into_inner) = tab;
        };
        remember(None);
        let bound = self.controller.bind_single_tab(&SingleTab {
            session: &session,
            owner: TAB_OWNER,
            profile: &self.profile,
            url,
            step: STEP,
            delay: self.bind_delay,
            until: self.until,
        })?;
        // A new tab is already loading the address.
        match bound {
            Bound::Opened(tab) => {
                remember(Some(tab));
                Ok(())
            }
            Bound::Reused(tab) => {
                remember(Some(tab));
                self.load(url)
            }
        }
    }

    fn refs(&self) -> Result<Value, String> {
        match self.browse(&["snapshot", "-i"], &[]) {
            Ok(data) => Ok(data["refs"].clone()),
            // Nothing to read yet: the caller waits for the message box.
            Err(f) if f.code() == Some(NOT_LISTED) => Ok(Value::Null),
            Err(f) => Err(failure("read the Slack page", f)),
        }
    }

    fn count(&self, selector: &str) -> Result<u64, String> {
        // No match is a successful answer of 0; only a failed command is an error.
        let data = self
            .browse(&["get", "count"], &[selector])
            .map_err(|f| failure("look for the thread on the Slack page", f))?;
        data["count"]
            .as_u64()
            .ok_or_else(|| "Ardia answered no count for the thread on the Slack page.".into())
    }

    fn type_text(&self, target: &str, text: &str) -> Result<(), String> {
        self.browse(&["type"], &[target, text])
            .map(drop)
            .map_err(|f| failure("type in Slack", f))
    }

    fn press(&self, target: &str, key: &str) -> Result<(), String> {
        self.browse(&["press"], &[target, key])
            .map(drop)
            .map_err(|f| failure("press a key in Slack", f))
    }

    fn click(&self, target: &str) -> Result<(), String> {
        self.browse(&["click"], &[target])
            .map(drop)
            .map_err(|f| failure("pick Dot in Slack's member list", f))
    }

    fn pause(&self, how_long: Duration) {
        std::thread::sleep(how_long);
    }

    fn left(&self) -> Duration {
        self.controller.left_until(self.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    fn profile(id: &str, name: &str) -> ArdiaProfile {
        ArdiaProfile {
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn the_profile_is_found_by_name_or_id() {
        let list = [
            profile("default", "Main"),
            profile("p-mwz3kap1pqq0-8", "Work"),
        ];
        assert_eq!(pick_profile("Main", &list).unwrap(), "default");
        assert_eq!(pick_profile("  wOrK ", &list).unwrap(), "p-mwz3kap1pqq0-8");
        assert_eq!(
            pick_profile("p-mwz3kap1pqq0-8", &list).unwrap(),
            "p-mwz3kap1pqq0-8"
        );
        assert_eq!(pick_profile("default", &list).unwrap(), "default");
        assert_eq!(pick_profile("", &list[..1]).unwrap(), "default");
    }

    #[test]
    fn an_unknown_or_ambiguous_profile_is_an_error_that_says_what_to_type() {
        let list = [
            profile("p-1", "Main"),
            profile("p-2", "main"),
            profile("p-3", "Work"),
        ];
        let unknown = pick_profile("Home", &list).unwrap_err();
        assert!(
            unknown.contains("'Home'") && unknown.contains("'Work'"),
            "{unknown}"
        );
        let ambiguous = pick_profile("MAIN", &list).unwrap_err();
        assert!(
            ambiguous.contains("p-1") && ambiguous.contains("p-2"),
            "{ambiguous}"
        );
        // An id wins over a same-looking name, so the ambiguity can always be resolved.
        assert_eq!(pick_profile("p-2", &list).unwrap(), "p-2");
        assert!(pick_profile("", &list).unwrap_err().contains("several"));
        assert!(pick_profile("Main", &[])
            .unwrap_err()
            .contains("no profile"));
    }

    /// The thread replied to in these tests.
    const THREAD: &str = "1.000002";

    #[derive(Default)]
    struct Fake {
        steps: RefCell<Vec<String>>,
        refs: Vec<Value>,
        /// The thread whose replies the pane shows. As in Slack, only the pane's links say so: the
        /// loaded page's address has lost its `/thread/…`, and the driver offers none.
        pane: Option<&'static str>,
        /// The wait for the composer is over after the first look.
        no_wait: bool,
        down: bool,
    }

    impl Driver for Fake {
        fn ready(&self) -> Result<(), String> {
            if self.down {
                return Err("Ardia is not ready: Ardia is not running.".into());
            }
            Ok(())
        }
        fn show(&self, url: &str) -> Result<(), String> {
            self.steps.borrow_mut().push(format!("show {url}"));
            Ok(())
        }
        fn refs(&self) -> Result<Value, String> {
            let n = self.steps.borrow().iter().filter(|s| *s == "refs").count();
            self.steps.borrow_mut().push("refs".into());
            Ok(self
                .refs
                .get(n)
                .or(self.refs.last())
                .cloned()
                .unwrap_or_default())
        }
        fn count(&self, selector: &str) -> Result<u64, String> {
            Ok(u64::from(
                self.pane.is_some_and(|ts| selector == reply_links(ts)),
            ))
        }
        fn type_text(&self, target: &str, text: &str) -> Result<(), String> {
            self.steps
                .borrow_mut()
                .push(format!("type {target} {text}"));
            Ok(())
        }
        fn press(&self, target: &str, key: &str) -> Result<(), String> {
            self.steps
                .borrow_mut()
                .push(format!("press {target} {key}"));
            Ok(())
        }
        fn click(&self, target: &str) -> Result<(), String> {
            self.steps.borrow_mut().push(format!("click {target}"));
            Ok(())
        }
        fn pause(&self, _: Duration) {}
        fn composer_wait(&self) -> Duration {
            if self.no_wait {
                Duration::ZERO
            } else {
                COMPOSER_WAIT
            }
        }
    }

    fn composer() -> Value {
        json!({"e1": {"role": "button", "name": "Send"}, "e7": {"role": "textbox", "name": "Message all-zptah-dot"}})
    }

    #[test]
    fn a_thread_follow_up_is_typed_without_a_mention() {
        let fake = Fake {
            refs: vec![json!({"e7": {"role": "textbox", "name": "Reply…"}})],
            pane: Some(THREAD),
            ..Fake::default()
        };
        type_message(&fake, "u", Some(THREAD), "@dot-agent", "again").unwrap();
        let steps = fake.steps.into_inner();
        assert!(!steps.iter().any(|s| s.contains("dot-agent")), "{steps:?}");
        assert!(steps.iter().any(|s| s.ends_with("again")), "{steps:?}");
        assert_eq!(steps.last().map(String::as_str), Some("press @e7 Enter"));
    }

    fn member_list() -> Value {
        // Seen live: a member with a look-alike handle is offered first.
        json!({
            "e7": {"role": "textbox", "name": "Message all-zptah-dot"},
            "e20": {"role": "option", "name": "Kim Dat kimdat546_mono"},
            "e21": {"role": "option", "name": "Dot kimdat546-mono"},
            "e22": {"role": "option", "name": "kimdat546-mono-old"}
        })
    }

    #[test]
    fn the_mention_picks_the_member_that_is_dot_not_the_first_match() {
        assert_eq!(
            find_mention(&member_list(), "@kimdat546-mono").as_deref(),
            Some("e21")
        );
        assert_eq!(find_mention(&member_list(), "kimdat546-mon"), None);
        let twins = json!({
            "e1": {"role": "option", "name": "dot"},
            "e2": {"role": "option", "name": "Dot"}
        });
        assert_eq!(find_mention(&twins, "dot"), None);
        // The live list: Dot is an app, offered with a suffix.
        let live = json!({
            "e194": {"role": "listbox", "name": "Users"},
            "e195": {"role": "option", "name": "kimdat546-mono (APP)"},
            "e196": {"role": "option", "name": "kimdat546_mono"}
        });
        assert_eq!(
            find_mention(&live, "kimdat546-mono").as_deref(),
            Some("e195")
        );
        assert_eq!(find_mention(&live, "kimdat546mono"), None);
        let fake = Fake {
            refs: vec![composer(), member_list()],
            ..Fake::default()
        };
        type_message(&fake, "u", None, "kimdat546-mono", "do X").unwrap();
        let steps = fake.steps.into_inner();
        assert!(steps.contains(&"click @e21".to_owned()), "{steps:?}");
        assert!(!steps.iter().any(|s| s.contains("e20")), "{steps:?}");
        assert!(!steps.iter().any(|s| s.ends_with(" Tab")), "{steps:?}");
    }

    #[test]
    fn without_dot_in_the_list_no_one_is_mentioned() {
        let fake = Fake {
            refs: vec![
                composer(),
                json!({"e7": {"role": "textbox", "name": "Message x"}, "e20": {"role": "option", "name": "kimdat546_mono"}}),
            ],
            ..Fake::default()
        };
        type_message(&fake, "u", None, "kimdat546-mono", "do X").unwrap();
        let steps = fake.steps.into_inner();
        assert!(!steps.iter().any(|s| s.starts_with("click")), "{steps:?}");
        assert!(steps.contains(&"press @e7 Escape".to_owned()), "{steps:?}");
    }

    #[test]
    fn a_follow_up_drops_dots_mention_and_closes_any_member_list() {
        assert_eq!(
            without_dot_mentions(
                "@kimdat546-mono please <@UDOT> retry",
                "UDOT",
                "kimdat546-mono"
            ),
            "please retry"
        );
        // A character that changes length when lowercased (İ) before the handle: no panic, and
        // the text around the mention stays whole.
        assert_eq!(
            without_dot_mentions("İİİ @Kimdat546-Mono ok İ", "UDOT", "kimdat546-mono"),
            "İİİ ok İ"
        );
        assert_eq!(
            without_dot_mentions("İ@kimdat546-mono", "UDOT", "kimdat546-mono"),
            "İ"
        );
        // Another member's look-alike handle is left as it is.
        assert_eq!(
            without_dot_mentions("cc @kimdat546-mono-old", "UDOT", "kimdat546-mono"),
            "cc @kimdat546-mono-old"
        );
        let fake = Fake {
            refs: vec![json!({"e7": {"role": "textbox", "name": "Reply…"}})],
            pane: Some(THREAD),
            ..Fake::default()
        };
        type_message(&fake, "u", Some(THREAD), "dot", "ask @alice\nthen go").unwrap();
        assert_eq!(
            fake.steps.into_inner(),
            vec![
                "show u",
                "refs",
                "type @e7 ask @alice",
                "press @e7 Escape",
                "press @e7 Shift+Enter",
                "type @e7 then go",
                "press @e7 Enter",
            ]
        );
    }

    #[test]
    fn it_types_a_real_mention_then_the_text_and_sends() {
        let fake = Fake {
            refs: vec![json!({}), composer(), member_list()],
            ..Fake::default()
        };
        type_message(
            &fake,
            "https://app.slack.com/client/T1/C1",
            None,
            "kimdat546-mono",
            "do X\n\nthen Y",
        )
        .unwrap();
        assert_eq!(
            fake.steps.into_inner(),
            vec![
                "show https://app.slack.com/client/T1/C1",
                "refs",
                "refs",
                "type @e7 @kimdat546-mono",
                "refs",
                "click @e21",
                "type @e7  do X",
                "press @e7 Shift+Enter",
                "press @e7 Shift+Enter",
                "type @e7 then Y",
                "press @e7 Enter",
            ]
        );
    }

    #[test]
    fn ardia_off_is_a_clear_error_before_anything_is_typed() {
        let fake = Fake {
            down: true,
            ..Fake::default()
        };
        let err = type_message(&fake, "u", None, "dot", "x").unwrap_err();
        assert!(err.contains("Ardia is not ready"), "{err}");
        assert!(fake.steps.into_inner().is_empty());
    }

    #[test]
    fn a_missing_composer_asks_to_sign_in() {
        let fake = Fake {
            refs: vec![json!({"e1": {"role": "link", "name": "Sign in"}})],
            ..Fake::default()
        };
        let err = type_message(&fake, "u", None, "dot", "x").unwrap_err();
        assert!(err.contains("Sign in to Slack"), "{err}");
        assert!(!fake
            .steps
            .into_inner()
            .iter()
            .any(|s| s.starts_with("type")));
    }

    #[test]
    fn the_thread_pane_reply_box_wins_in_a_thread() {
        let refs = json!({
            "e2": {"role": "textbox", "name": "Message all-zptah-dot"},
            "e9": {"role": "textbox", "name": "Reply…"},
            "e3": {"role": "textbox", "name": "Search"}
        });
        assert_eq!(find_composer(&refs, true).as_deref(), Some("e9"));
        assert_eq!(find_composer(&refs, false).as_deref(), Some("e2"));
        assert_eq!(find_composer(&channel_box(), true), None);
        let reply_only = json!({"e9": {"role": "textbox", "name": "Reply…"}});
        assert_eq!(find_composer(&reply_only, false), None);
        assert_eq!(
            find_composer(&json!({"e3": {"role": "textbox", "name": "Search"}}), false),
            None
        );
    }

    fn channel_box() -> Value {
        json!({"e7": {"role": "textbox", "name": "Message all-zptah-dot"}})
    }

    /// The thread pane next to its channel.
    fn both_boxes() -> Value {
        json!({
            "e7": {"role": "textbox", "name": "Message all-zptah-dot"},
            "e9": {"role": "textbox", "name": "Reply…"}
        })
    }

    #[test]
    fn a_thread_reply_waits_for_the_reply_box_when_the_channel_box_renders_first() {
        let url = client_url("T1", "C1", Some(THREAD));
        let fake = Fake {
            refs: vec![channel_box(), channel_box(), both_boxes()],
            pane: Some(THREAD),
            ..Fake::default()
        };
        type_message(&fake, &url, Some(THREAD), "dot", "again").unwrap();
        assert_eq!(
            fake.steps.into_inner(),
            vec![
                format!("show {url}"),
                "refs".into(),
                "refs".into(),
                "refs".into(),
                "type @e9 again".into(),
                "press @e9 Enter".into(),
            ]
        );
    }

    #[test]
    fn without_a_reply_box_nothing_is_typed() {
        let url = client_url("T1", "C1", Some(THREAD));
        let fake = Fake {
            refs: vec![channel_box()],
            no_wait: true,
            ..Fake::default()
        };
        let mut typing = false;
        let err = type_message_tracked(&fake, &url, Some(THREAD), "dot", "again", &mut typing)
            .unwrap_err();
        assert!(err.contains("reply box did not appear"), "{err}");
        assert!(!typing);
        assert!(!fake
            .steps
            .into_inner()
            .iter()
            .any(|s| s.starts_with("type") || s.starts_with("press")));
    }

    #[test]
    fn a_reply_box_without_a_reply_of_the_asked_thread_is_not_typed_in() {
        let url = client_url("T1", "C1", Some(THREAD));
        // The pane of an earlier thread, then a thread that has no reply yet.
        for pane in [Some("1.000001"), None] {
            let fake = Fake {
                refs: vec![both_boxes()],
                pane,
                no_wait: true,
                ..Fake::default()
            };
            let mut typing = false;
            let err = type_message_tracked(&fake, &url, Some(THREAD), "dot", "again", &mut typing)
                .unwrap_err();
            assert!(err.contains("no reply of the asked thread"), "{err}");
            assert!(!typing);
            assert!(!fake
                .steps
                .into_inner()
                .iter()
                .any(|s| s.starts_with("type") || s.starts_with("press")));
        }
        assert_eq!(
            reply_links("1798731296.614349"),
            r#"a[href*="thread_ts=1798731296.614349"]"#
        );
    }

    #[test]
    fn a_new_message_goes_to_the_channel_box_past_an_old_thread_pane() {
        let reply_only = json!({"e9": {"role": "textbox", "name": "Reply…"}});
        let fake = Fake {
            refs: vec![reply_only, both_boxes()],
            ..Fake::default()
        };
        type_message(&fake, "u", None, "dot", "do X").unwrap();
        let steps = fake.steps.into_inner();
        assert!(!steps.iter().any(|s| s.contains("e9")), "{steps:?}");
        assert_eq!(steps.last().map(String::as_str), Some("press @e7 Enter"));
    }

    #[test]
    fn urls_for_a_channel_and_a_thread() {
        assert_eq!(
            client_url("T1", "C1", None),
            "https://app.slack.com/client/T1/C1"
        );
        assert_eq!(
            client_url("T1", "C1", Some("1.2")),
            "https://app.slack.com/client/T1/C1/thread/C1-1.2"
        );
    }

    #[test]
    fn the_posted_message_is_found_by_owner_and_text() {
        let messages = vec![
            json!({"user": "UOWN", "ts": "5.0", "text": "older one"}),
            json!({"user": "UBOT", "bot_id": "B1", "ts": "11.0", "text": "<@UDOT> please do X &amp; Y"}),
            json!({"user": "UOWN", "ts": "12.0", "text": "<@UDOT> please do X &amp; Y"}),
        ];
        assert_eq!(
            find_posted(&messages, "UOWN", "10.0", "please do X & Y", "UDOT"),
            Some(("12.0".into(), true))
        );
        let plain = vec![json!({"user": "UOWN", "ts": "12.0", "text": "@dot please do X"})];
        assert_eq!(
            find_posted(&plain, "UOWN", "10.0", "please do X", "UDOT"),
            Some(("12.0".into(), false))
        );
        assert_eq!(
            find_posted(&messages, "UOWN", "12.0", "please do X & Y", "UDOT"),
            None
        );
        // The echo of a message typed as the owner is recognised once, in its channel, thread and
        // from the owner only.
        expect_own("C9", Some("7.0"), "UOWN", "please do X & Y");
        let echo =
            |channel: &str, thread: Option<&str>, user: &str| crate::slack::events::Incoming {
                channel: channel.into(),
                user: user.into(),
                thread_ts: thread.map(str::to_owned),
                ts: "8.0".into(),
                text: "please do X &amp; Y".into(),
                ..Default::default()
            };
        assert!(!take_own(&echo("C8", Some("7.0"), "UOWN")));
        assert!(!take_own(&echo("C9", None, "UOWN")), "another thread");
        assert!(
            !take_own(&echo("C9", Some("6.0"), "UOWN")),
            "another thread"
        );
        assert!(
            !take_own(&echo("C9", Some("7.0"), "UELSE")),
            "another sender"
        );
        assert!(take_own(&echo("C9", Some("7.0"), "UOWN")));
        assert!(!take_own(&echo("C9", Some("7.0"), "UOWN")));
        // A root echo has no thread, or its own ts.
        expect_own("C9", None, "UOWN", "please do X & Y");
        assert!(!take_own(&echo("C9", Some("7.0"), "UOWN")));
        assert!(take_own(&echo("C9", Some("8.0"), "UOWN")));
        // Text with nothing to match on never claims some other message of the owner.
        assert_eq!(find_posted(&messages, "UOWN", "10.0", "👍", "UDOT"), None);
    }
}
