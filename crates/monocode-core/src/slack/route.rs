//! How a message reaches a Dot. Each way is a [`Route`]; [`deliver`] tries the ones the Dot's
//! setting names, in order. The next one is tried only when the one before is sure that nothing was
//! sent, so a Dot is never asked twice.
//!
//! Dot ignores posts that carry a bot or app id and answers only its owner (live test, December
//! 2026). So the first route types the message in the owner's own Slack session in Ardia
//! ([`super::browser_send`]). The second is the bot, with a `[Mono]` prefix. Dot ignores
//! messages of a bot (live: no answer to a mention in 80 minutes); only a recurring task the owner
//! gave it may read them.
use super::actions::{now, Context};
use super::api::Client;
use super::browser_send;
use super::dots::{Dot, RouteChoice};
use crate::mono::bridge::APP_CALL_SECS;
use crate::mono::browser::ardia;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

/// How long the message the browser sent is looked for with the API.
const FIND_POSTED: Duration = Duration::from_secs(15);
/// No key of a send to Dot is typed this long after it started: the app gives up on the call at
/// [`APP_CALL_SECS`], and nothing may be typed after the caller was told it failed.
pub(super) const TYPE_END: Duration = Duration::from_secs(APP_CALL_SECS - 10);
/// Typing starts by then ([`browser_send::TYPING_MIN`] before [`TYPE_END`]), or not at all, which
/// leaves the bot time to post the message instead.
pub(super) const TYPE_START: Duration = TYPE_END.saturating_sub(browser_send::TYPING_MIN);

/// A message for a Dot.
pub struct Outgoing<'a> {
    pub channel: &'a str,
    /// The task's thread; `None` starts one.
    pub thread_ts: Option<&'a str>,
    pub body: &'a str,
    pub dot: &'a Dot,
}

/// A message that is in Slack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub ts: String,
    /// It carries a real mention of the Dot.
    pub mentioned: bool,
    /// The bot posted it: the Dot sees it only if the owner gave it a recurring task.
    pub slow: bool,
}

/// Why a route did not deliver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// Nothing was sent: another route may try.
    NotSent(String),
    /// It was, or may have been, sent: nothing else may try.
    Unclear(String),
}

/// One way to reach a Dot.
pub trait Route {
    /// The `via` of the answer.
    fn via(&self) -> &'static str;
    fn send(&self, message: &Outgoing) -> Result<Sent, Failed>;
}

/// What [`deliver`] did.
#[derive(Debug, PartialEq, Eq)]
pub struct Delivery {
    pub via: &'static str,
    pub sent: Sent,
    /// Why the routes before this one sent nothing.
    pub before: Option<String>,
}

/// Sends by the first route that can.
pub fn deliver(routes: &[&dyn Route], message: &Outgoing) -> Result<Delivery, String> {
    let mut before: Option<String> = None;
    for route in routes {
        match route.send(message) {
            Ok(sent) => {
                return Ok(Delivery {
                    via: route.via(),
                    sent,
                    before,
                })
            }
            Err(Failed::Unclear(why)) => {
                return Err(match before {
                    Some(earlier) => format!("{why} (Before that: {earlier})"),
                    None => why,
                })
            }
            Err(Failed::NotSent(why)) => {
                before = Some(match before {
                    Some(earlier) => format!("{earlier} {why}"),
                    None => why,
                });
            }
        }
    }
    Err(format!(
        "Nothing was sent: {}",
        before.unwrap_or_else(|| "no route is set up.".into())
    ))
}

/// Sends `message` by the routes its Dot is set to.
pub(super) fn send(ctx: &Context, client: &Client, message: &Outgoing) -> Result<Delivery, String> {
    let browser = Browser { ctx, client };
    let bot = Bot { client };
    let routes: &[&dyn Route] = match message.dot.route {
        RouteChoice::Automatic => &[&browser, &bot],
        RouteChoice::Browser => &[&browser],
        RouteChoice::Bot => &[&bot],
    };
    let result = deliver(routes, message);
    if let Err(why) = &result {
        // The send's own error matters more than one of writing this down.
        let _ = ctx
            .shared
            .update(|s| s.note_failed_send(&message.dot.id, why));
    }
    result
}

/// The answer of `slack.send` for a delivered message. A follow-up in Dot's thread is typed without
/// a mention (Dot answers it anyway), so its note says that `mentioned: false` is no fault.
pub(super) fn answer(delivery: &Delivery, message: &Outgoing, thread: &str) -> Value {
    let sent = &delivery.sent;
    let mut answer = json!({
        "channel": message.channel, "ts": sent.ts, "threadTs": thread,
        "via": delivery.via, "dot": message.dot.name,
    });
    if sent.slow {
        answer["slow"] = json!(true);
        answer["note"] = json!("The bot posted it, and a Dot does not answer messages of a bot, so most likely no reply comes. Tell the user why the browser could not type it (browserError, when there is one) and that they can write to Dot in Slack themselves. A reply that does come arrives as a [Slack] turn. Do not send it again.");
    } else {
        answer["mentioned"] = json!(sent.mentioned);
        if !sent.mentioned {
            answer["note"] = json!(if message.thread_ts.is_some() {
                "mentioned: false is expected for a reply in Dot's thread: it is typed without a mention and Dot answers it anyway."
            } else {
                "Slack did not turn the handle into a mention, so Dot may not answer. Check the message in Slack."
            });
        }
    }
    if let Some(why) = &delivery.before {
        answer["browserError"] = json!(super::redact(why));
    }
    answer
}

/// The one channel a message may be typed as the owner in: the Dot's. Any other channel, private
/// ones included, is refused, so an agent cannot post as the owner elsewhere.
pub(super) fn dot_channel(given: Option<&str>, dot: &Dot) -> Result<String, String> {
    if dot.user_id.is_empty() || dot.channel.is_empty() {
        return Err(format!("The Dot {} is not set up yet. The user finishes it in Settings > Integrations > Slack: messages go to its channel (Slack does not let a bot DM Dot).", dot.name));
    }
    match given {
        None => Ok(dot.channel.clone()),
        Some(channel) if channel == dot.channel => Ok(dot.channel.clone()),
        Some(_) => Err(format!(
            "Messages for the Dot {} go only to its channel {}. Leave channel out, or send without naming Dot to post as the bot.",
            dot.name, dot.channel
        )),
    }
}

/// The bot's own post.
struct Bot<'a> {
    client: &'a Client,
}

impl Route for Bot<'_> {
    fn via(&self) -> &'static str {
        "bot"
    }

    fn send(&self, message: &Outgoing) -> Result<Sent, Failed> {
        let text = fallback_text(message.body, &message.dot.user_id);
        // A timeout can hide a message that was posted, so no failure here is a sure "not sent".
        let (_, ts) = self
            .client
            .post_message(message.channel, &text, message.thread_ts)
            .map_err(Failed::Unclear)?;
        Ok(Sent {
            ts,
            mentioned: true,
            slow: true,
        })
    }
}

/// What the bot posts for a Dot. Dot's recurring task answers posts that start with `[Mono`: a task
/// root already does (`[Mono <caller>] <title>`), so the mention goes after its tag instead of a
/// second `[Mono]` in front.
pub(super) fn fallback_text(body: &str, dot: &str) -> String {
    let body = body.trim();
    if body.starts_with("[Mono") {
        if let Some(end) = body.find(']') {
            return format!(
                "{} <@{dot}> {}",
                &body[..=end],
                body[end + 1..].trim_start()
            );
        }
    }
    format!("[Mono] <@{dot}> {body}")
}

/// Typed by the owner's own Slack session in Ardia.
struct Browser<'a> {
    ctx: &'a Context,
    client: &'a Client,
}

/// One browser send at a time in a profile: two would type into the same composer of its one tab.
fn profile_lock(profile: &str) -> Arc<Mutex<()>> {
    static LOCKS: Mutex<Option<HashMap<String, Arc<Mutex<()>>>>> = Mutex::new(None);
    let mut locks = LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    locks
        .get_or_insert_with(HashMap::new)
        .entry(profile.to_owned())
        .or_default()
        .clone()
}

/// The send's turn at the browser, waited for until `by`. `None`: another send still has it.
pub(super) fn turn_by(lock: &Mutex<()>, by: Instant) -> Option<MutexGuard<'_, ()>> {
    loop {
        match lock.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => {}
        }
        if Instant::now() >= by {
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Browser<'_> {
    fn team(&self) -> Result<String, String> {
        let known = self.ctx.shared.snapshot().identity;
        if let Some(me) = known.filter(|i| !i.team_id.is_empty()) {
            return Ok(me.team_id);
        }
        let me = self.client.auth_test()?;
        self.ctx.shared.update(|s| s.identity = Some(me.clone()))?;
        Ok(me.team_id)
    }

    /// The Slack user the Dot's profile is signed in as, whose message is looked for.
    fn owner(&self, dot: &Dot) -> Result<String, String> {
        if !dot.owner_user_id.is_empty() {
            return Ok(dot.owner_user_id.clone());
        }
        let known = self.ctx.shared.snapshot().owner_user_id;
        if !known.is_empty() {
            return Ok(known);
        }
        let token = super::user_token(&self.ctx.vault)
            .map_err(|_| "Your Slack user is not known: choose yourself for this Dot in Settings > Integrations > Slack.".to_owned())?;
        let id = self.ctx.client_for(token).auth_test()?.user_id;
        self.ctx.shared.update(|s| s.owner_user_id = id.clone())?;
        Ok(id)
    }
}

impl Route for Browser<'_> {
    fn via(&self) -> &'static str {
        "browser"
    }

    fn send(&self, message: &Outgoing) -> Result<Sent, Failed> {
        let not_sent = Failed::NotSent;
        let started = Instant::now();
        let Outgoing {
            channel,
            thread_ts,
            body,
            dot,
        } = *message;
        let team_id = self.team().map_err(not_sent)?;
        let owner_id = self.owner(dot).map_err(not_sent)?;
        let (handle, bot) = self.client.user_names(&dot.user_id).map_err(not_sent)?;
        if dot.handle != handle || dot.bot_id != bot || dot.bot_user != dot.user_id {
            self.ctx
                .shared
                .update(|s| s.learn_dot(&dot.id, &dot.user_id, &handle, &bot))
                .map_err(not_sent)?;
        }
        // A new task is typed with a mention, which could pick the other one.
        if thread_ts.is_none() {
            let known = Dot {
                handle: handle.clone(),
                ..dot.clone()
            };
            if let Some(twin) = self.ctx.shared.snapshot().handle_twin(&known) {
                return Err(Failed::NotSent(format!(
                    "The Dots {} and {} have the same name in Slack (@{handle}), so a mention could reach the wrong one. Rename one of them in ChatGPT.",
                    dot.name, twin.name
                )));
            }
        }
        // A follow-up in Dot's thread carries no mention of Dot: a typed `@handle` opens Slack's
        // member list, whose first fuzzy match may be someone else.
        let cleaned;
        let body = if thread_ts.is_some() {
            cleaned = browser_send::without_dot_mentions(body, &dot.user_id, &handle);
            if cleaned.is_empty() {
                return Err(Failed::NotSent(
                    "The follow-up is empty once Dot's mention is taken out.".into(),
                ));
            }
            cleaned.as_str()
        } else {
            body
        };
        // A little before now, for clock skew between this machine and Slack.
        let since = format!("{}.000000", now() - 30);
        // Every `ardia` command of this send ends by `TYPE_END`.
        let _budget = ardia::budget::enter(
            TYPE_END.saturating_sub(started.elapsed()) + ardia::budget::CLEANUP_RESERVE,
        );
        let mut driver = browser_send::Ardia::resolve(&dot.browser_profile).map_err(not_sent)?;
        driver.keep_tabs_in(self.ctx.tabs_file.as_deref());
        let url = browser_send::client_url(&team_id, channel, thread_ts);
        let lock = profile_lock(&driver.profile);
        let one = turn_by(&lock, started + TYPE_START).ok_or_else(|| {
            Failed::NotSent("Another message was still being typed in Slack.".into())
        })?;
        // Counted as a browser call, so Ardia is not quit or restarted for idleness mid-message.
        let controller = ardia::controller();
        driver.until = controller.deadline_in(TYPE_END.saturating_sub(started.elapsed()));
        let turn = driver.turn();
        let call = controller.begin_call(&turn);
        let mut typing = false;
        browser_send::expect_own(channel, thread_ts, &owner_id, body);
        let typed = browser_send::type_message_tracked(
            &driver,
            &url,
            thread_ts,
            &handle,
            body,
            &mut typing,
        );
        drop(call);
        controller.turn_ended(&turn);
        // The tab's idle time counts from the end of the send.
        controller.touch_tabs(&driver.session(), &turn);
        drop(one);
        match typed {
            Ok(()) => {}
            Err(error) if typing => return Err(Failed::Unclear(format!("Typing the message in Slack failed part way ({}), so it may have been sent or left as a draft. Look in Slack before sending again; it was not posted by the bot.", super::redact(&error)))),
            Err(error) => return Err(Failed::NotSent(error)),
        }
        let deadline = (Instant::now() + FIND_POSTED).min(started + TYPE_END);
        loop {
            // It was sent: an API error while looking for it is not a reason to post again.
            let messages = match thread_ts {
                Some(thread) => self.client.replies_after(channel, thread, &since),
                None => self.client.history(channel, &since),
            }
            .unwrap_or_default();
            if let Some((ts, mentioned)) =
                browser_send::find_posted(&messages, &owner_id, &since, body, &dot.user_id)
            {
                return Ok(Sent {
                    ts,
                    mentioned,
                    slow: false,
                });
            }
            if Instant::now() >= deadline {
                // Posting again would ask Dot twice.
                return Err(Failed::Unclear("The message was typed and sent in Slack, but it was not found with the API, so no reply is watched. Look in Slack, then use slack.read_thread.".into()));
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

/// The workspace the profile is signed in to, read in the sender's own tab.
pub(super) fn signed_in_team(ctx: &Context, profile: &str) -> Result<String, String> {
    let started = Instant::now();
    let mut driver = browser_send::Ardia::resolve(profile)?;
    driver.keep_tabs_in(ctx.tabs_file.as_deref());
    let lock = profile_lock(&driver.profile);
    let _one = turn_by(&lock, started + TYPE_START)
        .ok_or("A message is being typed in Slack. Check again in a moment.")?;
    let controller = ardia::controller();
    driver.until = controller.deadline_in(TYPE_END);
    let turn = driver.turn();
    let call = controller.begin_call(&turn);
    let team = driver.signed_in_team();
    drop(call);
    controller.turn_ended(&turn);
    controller.touch_tabs(&driver.session(), &turn);
    team
}

#[cfg(test)]
mod tests;
