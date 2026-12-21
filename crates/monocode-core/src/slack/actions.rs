//! The `slack.*` app actions a Mono or an agent session calls.
//!
//! - `slack.send {channel | user, text, threadTs?, mention?}` posts as the owner's bot and watches
//!   the thread, so a reply comes back to the caller as a new turn. Answers `{channel, ts, threadTs}`.
//! - `slack.read_thread {channel, threadTs, sinceTs?}` reads a thread.
//! - `slack.list_channels {}` lists the channels the bot can see.
//! - `slack.wait_reply {channel, threadTs, timeoutSec?, sinceTs?}` waits (at most 600 s) for a
//!   reply from someone other than the bot.
use super::api::{self, Client};
use super::watch::{Owner, Shared, Watch};
use crate::mono::vault::Vault;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub const ACTIONS: [&str; 4] = [
    "slack.send",
    "slack.read_thread",
    "slack.list_channels",
    "slack.wait_reply",
];
/// The longest `slack.wait_reply`.
pub const MAX_WAIT_SECS: u64 = 600;
const DEFAULT_WAIT_SECS: u64 = 120;
const POLL: Duration = Duration::from_secs(5);
const MAX_CHANNELS: usize = 500;

pub fn is_action(action: &str) -> bool {
    ACTIONS.contains(&action)
}

/// Whether the action only reads.
pub fn is_read(action: &str) -> bool {
    matches!(action, "slack.read_thread" | "slack.list_channels")
}

/// The fields each action takes (`api::validate`).
pub fn fields(action: &str) -> Option<&'static str> {
    Some(match action {
        "slack.send" => "channel user text threadTs mention",
        "slack.read_thread" => "channel threadTs sinceTs",
        "slack.list_channels" => "",
        "slack.wait_reply" => "channel threadTs timeoutSec sinceTs",
        _ => return None,
    })
}

/// What an action needs: the vault for the bot token and the shared watch table.
pub struct Context {
    pub vault: Vault,
    pub shared: Shared,
    /// The Slack Web API base URL; `None` for slack.com.
    pub base: Option<String>,
}

impl Context {
    /// The context of the app's native store.
    pub fn for_store(store: &crate::store::Store) -> Result<Self, String> {
        Ok(Self {
            vault: Vault::for_store(store)?,
            shared: Shared::for_store(store)?,
            base: None,
        })
    }

    fn client(&self) -> Result<Client, String> {
        let token = super::bot_token(&self.vault)?;
        Ok(match &self.base {
            Some(base) => Client::with_base(token, base.clone()),
            None => Client::new(token),
        })
    }
}

fn text(input: &Value, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_owned())),
        Some(_) => Err(format!("{key} must be text")),
    }
}

/// A Slack id (channel, user): letters and digits, as Slack prints them (`C0123`, `U0456`).
fn id(input: &Value, key: &str) -> Result<Option<String>, String> {
    let Some(value) = text(input, key)? else {
        return Ok(None);
    };
    // Accept a pasted mention or channel link: <@U123>, <#C123|name>.
    let value = value
        .trim_start_matches("<@")
        .trim_start_matches("<#")
        .trim_end_matches('>')
        .split('|')
        .next()
        .unwrap_or_default()
        .to_owned();
    if value.is_empty() || value.len() > 32 || !value.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!(
            "{key} must be a Slack id such as C0123ABCD or U0123ABCD (slack.list_channels lists channels)"
        ));
    }
    Ok(Some(value))
}

/// A Slack timestamp: `seconds.micros`.
fn ts(input: &Value, key: &str) -> Result<Option<String>, String> {
    let Some(value) = text(input, key)? else {
        return Ok(None);
    };
    let valid = value.len() <= 32
        && value.split_once('.').is_some_and(|(s, f)| {
            !s.is_empty()
                && !f.is_empty()
                && s.chars().all(|c| c.is_ascii_digit())
                && f.chars().all(|c| c.is_ascii_digit())
        });
    if !valid {
        return Err(format!(
            "{key} must be a Slack ts such as 1700000000.000100"
        ));
    }
    Ok(Some(value))
}

fn required(value: Option<String>, key: &str) -> Result<String, String> {
    value.ok_or_else(|| format!("Provide {key}"))
}

/// What `slack.send` posts: the text, with the mention first when given.
pub fn message_text(text: &str, mention: Option<&str>) -> Result<String, String> {
    if text.chars().count() > api::MAX_TEXT {
        return Err(format!("text is longer than {} characters", api::MAX_TEXT));
    }
    Ok(match mention {
        Some(user) if !text.contains(&format!("<@{user}>")) => format!("<@{user}> {text}"),
        _ => text.to_owned(),
    })
}

fn now() -> i64 {
    (crate::time::now_ms() / 1000) as i64
}

/// Checks the input and runs an action for `owner`.
pub fn call(ctx: &Context, owner: Owner, action: &str, input: &Value) -> Result<Value, String> {
    let fields = fields(action).ok_or("Unknown app action. Run app help")?;
    for key in input.as_object().ok_or("Input must be an object")?.keys() {
        if !fields.split_whitespace().any(|f| f == key) {
            return Err(format!("{action} does not take {key}"));
        }
    }
    let result = match action {
        "slack.send" => send(ctx, owner, input),
        "slack.read_thread" => read_thread(ctx, input),
        "slack.list_channels" => {
            Ok(json!({"channels": ctx.client()?.list_channels(MAX_CHANNELS)?}))
        }
        "slack.wait_reply" => wait_reply(ctx, owner, input),
        _ => Err("Unknown app action. Run app help".into()),
    };
    result.map_err(|e| super::redact(&e))
}

fn send(ctx: &Context, owner: Owner, input: &Value) -> Result<Value, String> {
    let channel = id(input, "channel")?;
    let user = id(input, "user")?;
    let thread_ts = ts(input, "threadTs")?;
    let mention = id(input, "mention")?;
    let body = required(text(input, "text")?, "text")?;
    let body = message_text(&body, mention.as_deref())?;
    let client = ctx.client()?;
    let (channel, dm_user) = match (channel, user) {
        (Some(_), Some(_)) => return Err("Provide channel or user, not both".into()),
        (None, None) => return Err("Provide channel or user".into()),
        (Some(channel), None) => (channel, None),
        (None, Some(user)) => (client.open_dm(&user)?, Some(user)),
    };
    let (channel, ts) = client.post_message(&channel, &body, thread_ts.as_deref())?;
    let thread = thread_ts.unwrap_or_else(|| ts.clone());
    ctx.shared.update(|s| {
        s.mark_seen(format!("{channel}:{ts}"));
        s.watch(Watch {
            channel: channel.clone(),
            thread_ts: thread.clone(),
            owner,
            dm_user,
            created_at: now(),
        });
    })?;
    Ok(json!({"channel": channel, "ts": ts, "threadTs": thread}))
}

/// The thread's messages after `since`, each marked `ours` when the bot posted it.
fn thread_after(
    ctx: &Context,
    client: &Client,
    channel: &str,
    thread: &str,
    since: Option<&str>,
) -> Result<Vec<Value>, String> {
    let me = ctx.shared.snapshot().identity.unwrap_or_default();
    let messages = client.replies(channel, thread)?;
    Ok(messages
        .iter()
        .filter(|m| {
            since.is_none_or(|since| m["ts"].as_str().is_some_and(|t| api::ts_after(t, since)))
        })
        .map(|m| {
            let mut out = api::thread_message(m);
            let ours = (!me.user_id.is_empty() && m["user"].as_str() == Some(me.user_id.as_str()))
                || (!me.bot_id.is_empty() && m["bot_id"].as_str() == Some(me.bot_id.as_str()));
            out["ours"] = json!(ours);
            out
        })
        .collect())
}

fn read_thread(ctx: &Context, input: &Value) -> Result<Value, String> {
    let channel = required(id(input, "channel")?, "channel")?;
    let thread = required(ts(input, "threadTs")?, "threadTs")?;
    let since = ts(input, "sinceTs")?;
    let client = ctx.client()?;
    let messages = thread_after(ctx, &client, &channel, &thread, since.as_deref())?;
    Ok(json!({"channel": channel, "threadTs": thread, "messages": messages}))
}

fn wait_reply(ctx: &Context, owner: Owner, input: &Value) -> Result<Value, String> {
    let channel = required(id(input, "channel")?, "channel")?;
    let thread = required(ts(input, "threadTs")?, "threadTs")?;
    let timeout = match input.get("timeoutSec") {
        None | Some(Value::Null) => DEFAULT_WAIT_SECS,
        Some(value) => value
            .as_u64()
            .filter(|s| (1..=MAX_WAIT_SECS).contains(s))
            .ok_or(format!("timeoutSec must be 1 to {MAX_WAIT_SECS}"))?,
    };
    let client = ctx.client()?;
    // Without sinceTs, wait for something newer than the thread's latest message now.
    let since = match ts(input, "sinceTs")? {
        Some(since) => since,
        None => thread_after(ctx, &client, &channel, &thread, None)?
            .last()
            .and_then(|m| m["ts"].as_str().map(str::to_owned))
            .unwrap_or_else(|| thread.clone()),
    };
    let deadline = Instant::now() + Duration::from_secs(timeout);
    loop {
        let replies: Vec<Value> = thread_after(ctx, &client, &channel, &thread, Some(&since))?
            .into_iter()
            .filter(|m| m["ours"] != json!(true))
            .collect();
        if !replies.is_empty() {
            // Answered here, so the listener does not deliver them again as a turn.
            let keys: Vec<String> = replies
                .iter()
                .filter_map(|m| m["ts"].as_str().map(|t| format!("{channel}:{t}")))
                .collect();
            ctx.shared.update(|s| {
                for key in &keys {
                    s.mark_seen(key.clone());
                }
                s.delivered(&owner, &keys);
            })?;
            return Ok(
                json!({"channel": channel, "threadTs": thread, "messages": replies, "timedOut": false}),
            );
        }
        if Instant::now() + POLL > deadline {
            return Ok(
                json!({"channel": channel, "threadTs": thread, "messages": [], "timedOut": true}),
            );
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> (tempfile::TempDir, Context) {
        let dir = tempfile::tempdir().unwrap();
        let ctx = Context {
            vault: Vault::at(dir.path().join("native.db")),
            shared: Shared::open(super::super::watch::path_in(dir.path())),
            base: Some("http://127.0.0.1:9".into()),
        };
        (dir, ctx)
    }

    #[test]
    fn inputs_are_checked_before_slack_is_called() {
        let (_dir, ctx) = ctx();
        let owner = Owner::Session(1);
        let err = call(&ctx, owner.clone(), "slack.send", &json!({"chanel": "C1"})).unwrap_err();
        assert_eq!(err, "slack.send does not take chanel");
        let err = call(
            &ctx,
            owner.clone(),
            "slack.send",
            &json!({"channel": "#general", "text": "x"}),
        )
        .unwrap_err();
        assert!(err.contains("Slack id"), "{err}");
        let err = call(
            &ctx,
            owner.clone(),
            "slack.read_thread",
            &json!({"channel": "C1", "threadTs": "abc"}),
        )
        .unwrap_err();
        assert!(err.contains("Slack ts"), "{err}");
        let err = call(
            &ctx,
            owner.clone(),
            "slack.wait_reply",
            &json!({"channel": "C1", "threadTs": "1.2", "timeoutSec": 601}),
        )
        .unwrap_err();
        assert!(
            err.contains("bot-token") || err.contains("timeoutSec"),
            "{err}"
        );
        let err = call(&ctx, owner, "slack.send", &json!({"channel": "C1"})).unwrap_err();
        assert_eq!(err, "Provide text");
    }

    #[test]
    fn without_a_token_the_error_names_the_vault_entry() {
        let (_dir, ctx) = ctx();
        let err = call(
            &ctx,
            Owner::Mono("m".into()),
            "slack.list_channels",
            &json!({}),
        )
        .unwrap_err();
        assert!(err.contains("slack-bot-token"), "{err}");
    }

    #[test]
    fn ids_accept_pasted_mentions_and_links() {
        assert_eq!(
            id(&json!({"u": "<@U123>"}), "u").unwrap().as_deref(),
            Some("U123")
        );
        assert_eq!(
            id(&json!({"c": "<#C9|general>"}), "c").unwrap().as_deref(),
            Some("C9")
        );
        assert!(id(&json!({"c": "C 9"}), "c").is_err());
        assert_eq!(id(&json!({}), "c").unwrap(), None);
    }

    #[test]
    fn the_mention_goes_first_once() {
        assert_eq!(message_text("do X", Some("UDOT")).unwrap(), "<@UDOT> do X");
        assert_eq!(
            message_text("<@UDOT> do X", Some("UDOT")).unwrap(),
            "<@UDOT> do X"
        );
        assert_eq!(message_text("hi", None).unwrap(), "hi");
        assert!(message_text(&"x".repeat(api::MAX_TEXT + 1), None).is_err());
    }

    #[test]
    fn every_action_has_fields() {
        for action in ACTIONS {
            assert!(fields(action).is_some() && is_action(action));
        }
        assert!(!is_action("slack.delete"));
        assert!(is_read("slack.read_thread") && !is_read("slack.send"));
    }
}
