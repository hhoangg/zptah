//! Sending to Dot as the owner: Dot (a ChatGPT Dots agent) ignores every message that carries a
//! `bot_id` or `app_id` and answers only its owner. So a message for Dot is typed by the owner's
//! own Slack web session, in the owner's Ardia browser, through the app's Ardia layer
//! (`mono::browser::ardia::controller`). Then the Web API finds the posted message (owner + text)
//! so its thread can be watched.
//!
//! The browser part sits behind [`Driver`], so the sequence is tested without a browser.
use crate::mono::browser::ardia::{self, runner::Failure};
use serde_json::Value;
use std::time::{Duration, Instant};

/// The `ardia browse` session the Slack sender uses. Its tabs are its own: no tab of the user's
/// is ever bound, typed in or closed.
pub const SESSION: &str = "zptah-slack";
/// The owner of the sender's tabs in the Ardia controller's table.
const TAB_OWNER: &str = "slack";
/// Each browser step's timeout.
const STEP: Duration = Duration::from_secs(15);
/// How long the composer may take to appear after the page opens.
const COMPOSER_WAIT: Duration = Duration::from_secs(20);
/// How long Slack's member list may take to offer the mention.
const MENTION_WAIT: Duration = Duration::from_millis(1500);

/// The browser steps the sender needs.
pub trait Driver {
    /// Ardia is up and the profile usable; never launches it.
    fn ready(&self) -> Result<(), String>;
    /// Shows `url` in the sender's own tab (reused when it still exists, else opened).
    fn show(&self, url: &str) -> Result<(), String>;
    /// The interactive snapshot's refs: `{eN: {role, name}}`.
    fn refs(&self) -> Result<Value, String>;
    fn type_text(&self, target: &str, text: &str) -> Result<(), String>;
    fn press(&self, target: &str, key: &str) -> Result<(), String>;
    fn pause(&self, how_long: Duration);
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

/// The message composer among the snapshot's refs: the textbox Slack names "Message …" (or
/// "Reply …" in a thread pane).
pub fn find_composer(refs: &Value, thread: bool) -> Option<String> {
    let mut best: Option<(u8, String)> = None;
    for (id, item) in refs.as_object()? {
        if item["role"].as_str() != Some("textbox") {
            continue;
        }
        let name = item["name"].as_str().unwrap_or("").to_ascii_lowercase();
        let rank = match (
            thread,
            name.starts_with("reply"),
            name.starts_with("message"),
        ) {
            (true, true, _) => 2,
            (false, _, true) => 2,
            (_, _, true) | (_, true, _) => 1,
            _ => continue,
        };
        if best.as_ref().is_none_or(|(r, _)| rank > *r) {
            best = Some((rank, id.clone()));
        }
    }
    best.map(|(_, id)| id)
}

/// Types `@handle`, picks Slack's suggestion (a real mention), then the text, and sends it. A line
/// break becomes Shift+Enter, so only the final Enter sends.
pub fn type_message(
    driver: &dyn Driver,
    url: &str,
    thread: bool,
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
    thread: bool,
    handle: &str,
    text: &str,
    typing: &mut bool,
) -> Result<(), String> {
    driver.ready()?;
    driver.show(url)?;
    let started = Instant::now();
    let composer = loop {
        if let Some(found) = find_composer(&driver.refs()?, thread) {
            break found;
        }
        if started.elapsed() >= COMPOSER_WAIT {
            return Err("The Slack message box did not appear. Sign in to Slack (app.slack.com) in Ardia and try again.".into());
        }
        driver.pause(Duration::from_secs(1));
    };
    let target = format!("@{composer}");
    *typing = true;
    let mut lines = text.split('\n').map(|l| l.trim_end_matches('\r'));
    if thread {
        // Dot answers every message of its owner in its own thread, and the thread composer's
        // mention list can pick another member for the handle (seen live): no mention there.
        driver.type_text(&target, lines.next().unwrap_or(""))?;
    } else {
        driver.type_text(&target, &format!("@{}", handle.trim_start_matches('@')))?;
        driver.pause(MENTION_WAIT);
        driver.press(&target, "Tab")?;
        driver.type_text(&target, &format!(" {}", lines.next().unwrap_or("")))?;
    }
    for line in lines {
        driver.press(&target, "Shift+Enter")?;
        if !line.is_empty() {
            driver.type_text(&target, line)?;
        }
    }
    driver.press(&target, "Enter")
}

/// The messages typed as the owner in the last [`OWN_ECHO_WINDOW`]: (channel, text key, typed at).
/// Their own Socket Mode event is not a reply, so the listener drops it (it can arrive before the
/// send has found and registered the message).
static OWN_SENDS: std::sync::Mutex<Vec<(String, String, Instant)>> =
    std::sync::Mutex::new(Vec::new());
const OWN_ECHO_WINDOW: Duration = Duration::from_secs(90);

/// Notes a message about to be typed as the owner in `channel`.
pub fn expect_own(channel: &str, typed: &str) {
    let want: String = letters(typed).chars().take(40).collect();
    if want.is_empty() {
        return;
    }
    let mut own = OWN_SENDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    own.retain(|(_, _, at)| at.elapsed() < OWN_ECHO_WINDOW);
    own.push((channel.to_owned(), want, Instant::now()));
}

/// Whether `msg` is the echo of a message typed as the owner (taken once).
pub fn take_own(msg: &super::events::Incoming) -> bool {
    let mut own = OWN_SENDS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    own.retain(|(_, _, at)| at.elapsed() < OWN_ECHO_WINDOW);
    let text = letters(&unescape(&msg.text));
    match own
        .iter()
        .position(|(channel, want, _)| *channel == msg.channel && text.contains(want.as_str()))
    {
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
}

fn failure(what: &str, failure: Failure) -> String {
    format!("Ardia could not {what}: {}", failure.text())
}

impl Ardia {
    /// The profile to use: the configured one, else Ardia's only profile.
    pub fn resolve(configured: &str) -> Result<Self, String> {
        if !configured.trim().is_empty() {
            return Ok(Self {
                profile: configured.trim().to_owned(),
            });
        }
        let controller = ardia::controller();
        let profiles = controller.profiles().map_err(|r| r.message())?;
        match profiles.as_slice() {
            [only] => Ok(Self {
                profile: only.id.clone(),
            }),
            [] => Err("Ardia has no profile.".into()),
            _ => Err("Ardia has several profiles: set browserProfile with slack.config (the profile where you are signed in to Slack).".into()),
        }
    }

    fn browse(&self, cmd: &[&str], values: &[&str]) -> Result<Value, Failure> {
        ardia::controller()
            .cli()
            .browse_timeout(SESSION, cmd, values, STEP)
    }

    fn bind(&self, tab: &str) -> Result<(), String> {
        let data = self
            .browse(&["tab", tab], &[])
            .map_err(|f| failure("select the Slack tab", f))?;
        if data["appTabId"].as_str() != Some(tab) {
            return Err(
                "Ardia selected another tab than the Slack one, so nothing was typed.".into(),
            );
        }
        Ok(())
    }
}

impl Driver for Ardia {
    fn ready(&self) -> Result<(), String> {
        ardia::controller()
            .check_live(&self.profile, false)
            .map(drop)
            .map_err(|r| format!("Ardia is not ready: {}", r.message()))
    }

    fn show(&self, url: &str) -> Result<(), String> {
        let controller = ardia::controller();
        // Reuse the sender's own tab; one that is gone is forgotten (never a tab of the user's).
        for tab in controller.session_tabs_in(SESSION, &self.profile) {
            if self.bind(&tab).is_ok() {
                return self
                    .browse(&["open"], &[url])
                    .map(drop)
                    .map_err(|f| failure("open Slack", f));
            }
            controller.remove_tab(SESSION, &tab);
        }
        let tab = controller
            .keep_focus(|| controller.cli().tabs_open(url, &self.profile))
            .map_err(|f| failure("open a Slack tab", f))?;
        controller.add_tab(SESSION, TAB_OWNER, &self.profile, &tab);
        self.bind(&tab)
    }

    fn refs(&self) -> Result<Value, String> {
        self.browse(&["snapshot", "-i"], &[])
            .map(|data| data["refs"].clone())
            .map_err(|f| failure("read the Slack page", f))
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

    fn pause(&self, how_long: Duration) {
        std::thread::sleep(how_long);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        steps: RefCell<Vec<String>>,
        refs: Vec<Value>,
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
        fn pause(&self, _: Duration) {}
    }

    fn composer() -> Value {
        json!({"e1": {"role": "button", "name": "Send"}, "e7": {"role": "textbox", "name": "Message all-zptah-dot"}})
    }

    #[test]
    fn a_thread_follow_up_is_typed_without_a_mention() {
        let fake = Fake {
            refs: vec![json!({"e7": {"role": "textbox", "name": "Reply…"}})],
            ..Fake::default()
        };
        type_message(&fake, "u", true, "@dot-agent", "again").unwrap();
        let steps = fake.steps.into_inner();
        assert!(!steps.iter().any(|s| s.contains("dot-agent")), "{steps:?}");
        assert!(steps.iter().any(|s| s.ends_with("again")), "{steps:?}");
        assert_eq!(steps.last().map(String::as_str), Some("press @e7 Enter"));
    }

    #[test]
    fn it_types_a_real_mention_then_the_text_and_sends() {
        let fake = Fake {
            refs: vec![json!({}), composer()],
            ..Fake::default()
        };
        type_message(
            &fake,
            "https://app.slack.com/client/T1/C1",
            false,
            "@dot-agent",
            "do X\nthen Y",
        )
        .unwrap();
        assert_eq!(
            fake.steps.into_inner(),
            vec![
                "show https://app.slack.com/client/T1/C1",
                "refs",
                "refs",
                "type @e7 @dot-agent",
                "press @e7 Tab",
                "type @e7  do X",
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
        let err = type_message(&fake, "u", false, "dot", "x").unwrap_err();
        assert!(err.contains("Ardia is not ready"), "{err}");
        assert!(fake.steps.into_inner().is_empty());
    }

    #[test]
    fn a_missing_composer_asks_to_sign_in() {
        let fake = Fake {
            refs: vec![json!({"e1": {"role": "link", "name": "Sign in"}})],
            ..Fake::default()
        };
        let err = type_message(&fake, "u", false, "dot", "x").unwrap_err();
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
        assert_eq!(
            find_composer(&json!({"e3": {"role": "textbox", "name": "Search"}}), false),
            None
        );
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
        // The echo of a message typed as the owner is recognised once, in its channel only.
        expect_own("C9", "please do X & Y");
        let echo = |channel: &str| crate::slack::events::Incoming {
            channel: channel.into(),
            text: "please do X &amp; Y".into(),
            ..Default::default()
        };
        assert!(!take_own(&echo("C8")));
        assert!(take_own(&echo("C9")));
        assert!(!take_own(&echo("C9")));
        // Text with nothing to match on never claims some other message of the owner.
        assert_eq!(find_posted(&messages, "UOWN", "10.0", "👍", "UDOT"), None);
    }
}
