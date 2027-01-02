//! The owner's Dots: who each one is, which one a send is for, who may speak in its threads, and
//! the state "asked, but it does not answer". Saved in `slack.json` with the watches
//! ([`super::watch::State`]).
//!
//! A thread belongs to one Dot for its whole life. A Dot is trusted only in its own threads, so a
//! second Dot can not steer a Mono that works with the first.
use super::events::Incoming;
use super::watch::{Owner, State, Watch, SLOW_WAIT_SECS};
use serde::{Deserialize, Serialize};

/// What a Mono saves instead of a Dot id when it must not use any.
pub const NO_DOT: &str = "none";
/// How long a Dot that was asked through the browser may stay silent before the Mono and the owner
/// are told. It answers in about half a minute, a long task in a few minutes.
pub const ANSWER_SECS: i64 = 10 * 60;
/// How long "does not answer" is believed: Dot's limit is a daily one.
pub const SILENT_SECS: i64 = 24 * 3600;
/// How much later a check of an overdue thread is tried again when Slack could not be asked.
pub const RECHECK_SECS: i64 = 5 * 60;
/// What a silent Dot most likely means. Slack gives no reason, so it is said as a guess.
pub const SILENT: &str = "does not answer, maybe out of its daily limit";
/// The same for a message the bot posted.
pub const IGNORES_BOT: &str = "did not answer: the bot posted the message, and a Dot ignores those";

/// How a message for a Dot is sent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum RouteChoice {
    /// The owner's browser; the bot when nothing could be typed there.
    #[default]
    Automatic,
    Browser,
    Bot,
}

impl RouteChoice {
    pub const ALL: [Self; 3] = [Self::Automatic, Self::Browser, Self::Bot];

    pub fn key(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::Browser => "browser",
            Self::Bot => "bot",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Automatic",
            Self::Browser => "Browser only",
            Self::Bot => "Bot only",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.key() == key)
    }
}

/// A route this version does not know is Automatic, so a newer app's file still loads.
impl From<String> for RouteChoice {
    fn from(key: String) -> Self {
        Self::from_key(&key).unwrap_or_default()
    }
}

impl From<RouteChoice> for String {
    fn from(route: RouteChoice) -> Self {
        route.key().into()
    }
}

/// One Dot: a ChatGPT agent in the owner's Slack workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Dot {
    pub id: String,
    /// What the owner calls it; `slack.send`'s `dot` takes it too.
    pub name: String,
    /// Its Slack user id.
    pub user_id: String,
    /// Its `bot_id` (Dot is a Slack app), learned from `users.info`: a Socket Mode event can carry
    /// only the bot, not the user.
    pub bot_id: String,
    /// The user id `bot_id` was learned for: it names nobody once the Dot was replaced.
    pub bot_user: String,
    /// The name Slack shows for it, which a mention is typed with.
    pub handle: String,
    /// The one channel it works in.
    pub channel: String,
    /// The Ardia profile where its owner is signed in to Slack; empty: Ardia's only profile.
    pub browser_profile: String,
    /// Put under the first line of every task.
    pub instructions: String,
    /// The plugins it has, in the owner's words. Slack and OpenAI give no list.
    pub plugins: String,
    /// An off Dot is never sent to; its replies still arrive.
    pub enabled: bool,
    /// The Slack user this Dot answers. Empty: the identity of the saved user token.
    pub owner_user_id: String,
    pub route: RouteChoice,
    /// Why the last message did not go by the browser. Empty: it did, or the bot was chosen.
    pub last_problem: String,
    /// Nothing is known to have been sent: `last_problem` says why.
    pub last_failed: bool,
}

impl Default for Dot {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            user_id: String::new(),
            bot_id: String::new(),
            bot_user: String::new(),
            handle: String::new(),
            channel: String::new(),
            browser_profile: String::new(),
            instructions: String::new(),
            plugins: String::new(),
            enabled: true,
            owner_user_id: String::new(),
            route: RouteChoice::default(),
            last_problem: String::new(),
            last_failed: false,
        }
    }
}

impl Dot {
    pub fn named(name: &str) -> Self {
        Self {
            id: crate::mono::new_id(),
            name: name.to_owned(),
            ..Self::default()
        }
    }

    /// On, and with what a send needs.
    pub fn usable(&self) -> bool {
        self.enabled && self.set_up()
    }

    /// The setup got as far as a Dot and its channel.
    pub fn set_up(&self) -> bool {
        !self.user_id.is_empty() && !self.channel.is_empty()
    }

    /// Whether this Dot wrote `msg`. Its posts carry a `bot_id` (seen live). An app event can name
    /// only the bot: that counts for the bot id learned for the user this Dot is now.
    pub fn wrote(&self, msg: &Incoming) -> bool {
        if self.user_id.is_empty() {
            return false;
        }
        msg.user == self.user_id
            || (msg.user.is_empty()
                && !self.bot_id.is_empty()
                && self.bot_user == self.user_id
                && msg.bot_id.as_deref() == Some(self.bot_id.as_str()))
    }

    /// Makes it another Slack user. What was learned about the old one goes.
    fn become_user(&mut self, user: String) {
        if self.user_id != user {
            self.user_id = user;
            self.bot_id.clear();
            self.bot_user.clear();
            self.handle.clear();
        }
    }
}

/// What the watch of an asked Dot remembers until it answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Asked {
    /// The last message sent to it in this thread.
    pub ts: String,
    /// Silent after this (unix seconds). `None`: answered, or already told.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer_by: Option<i64>,
    /// It did not answer in time.
    pub silent: bool,
    /// Since when (unix seconds).
    pub silent_at: i64,
    /// Its last answer in the thread (unix seconds).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<i64>,
}

/// Something zptah itself tells the owner of a thread, in its next turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub owner: Owner,
    pub channel: String,
    pub thread_ts: String,
    pub dot: String,
    /// The bot had posted the message.
    #[serde(default)]
    pub by_bot: bool,
}

impl Notice {
    /// What happened and why, for the owner and for the Mono.
    pub fn reason(&self) -> String {
        let why = if self.by_bot { IGNORES_BOT } else { SILENT };
        format!("{} {why}.", self.dot)
    }

    pub fn text(&self) -> String {
        format!(
            "[Slack] {} No reply came in channel {} thread {}. Do not send the task again: a late reply still arrives as a [Slack] turn. Tell the user, and go on without it if you can.",
            self.reason(), self.channel, self.thread_ts
        )
    }
}

/// What `slack.send` was given to choose a Dot by.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ask<'a> {
    pub channel: Option<&'a str>,
    pub thread_ts: Option<&'a str>,
    /// The `dot` field: a name or an id.
    pub named: Option<&'a str>,
    pub mention: Option<&'a str>,
    pub user: Option<&'a str>,
    /// The Mono's own choice: absent for the default, [`NO_DOT`], or an id.
    pub mono: Option<&'a str>,
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl State {
    pub fn dot_by_id(&self, id: &str) -> Option<&Dot> {
        self.dots.iter().find(|d| d.id == id)
    }

    /// The Dot used when nothing names one: the chosen default, else the first.
    pub fn default_dot(&self) -> Option<&Dot> {
        self.dot_by_id(&self.default_dot)
            .or_else(|| self.dots.first())
    }

    /// The Dot a Mono works with, or `None` for a Mono that uses none. An id that is gone means
    /// the default.
    pub fn dot_of_mono(&self, mono: Option<&str>) -> Option<&Dot> {
        match mono {
            Some(NO_DOT) => None,
            Some(id) => self.dot_by_id(id).or_else(|| self.default_dot()),
            None => self.default_dot(),
        }
    }

    fn dot_named(&self, name: &str) -> Result<&Dot, String> {
        if let Some(dot) = self.dot_by_id(name) {
            return Ok(dot);
        }
        let found: Vec<&Dot> = self.dots.iter().filter(|d| same(&d.name, name)).collect();
        match found.as_slice() {
            [one] => Ok(one),
            [] => Err(format!(
                "There is no Dot named '{name}'. The Dots: {}.",
                self.dot_names()
            )),
            _ => Err(format!(
                "Several Dots are named '{name}': give the id from slack.config."
            )),
        }
    }

    fn dot_names(&self) -> String {
        if self.dots.is_empty() {
            return "none (Settings > Integrations > Slack)".into();
        }
        let names: Vec<&str> = self.dots.iter().map(|d| d.name.as_str()).collect();
        names.join(", ")
    }

    pub fn watch_in(&self, channel: Option<&str>, thread: &str) -> Option<&Watch> {
        self.watches
            .iter()
            .rev()
            .find(|w| w.thread_ts == thread && channel.is_none_or(|c| w.channel == c))
    }

    /// The Dot a send is for, or `None` when it is an ordinary message of the bot. In order: the
    /// thread's Dot, the `dot` field, a `mention` or `user` that is a Dot, the Mono's Dot, the
    /// default. The last two only when the send names no channel, user or mention.
    pub fn choose_dot(&self, ask: &Ask) -> Result<Option<Dot>, String> {
        let who = ask.mention.or(ask.user);
        let by_user = who.and_then(|who| self.dots.iter().find(|d| d.user_id == who));
        let named = ask.named.map(|name| self.dot_named(name)).transpose()?;
        if let (Some(named), Some(_)) = (named, who) {
            if by_user.map(|d| &d.id) != Some(&named.id) {
                return Err(format!(
                    "mention and user do not name the Dot {}. Leave them out: dot is enough.",
                    named.name
                ));
            }
        }
        // For a person, in a Dot's thread too: the bot's message.
        if who.is_some() && by_user.is_none() {
            return Ok(None);
        }
        let given = named.or(by_user);
        let in_thread = ask
            .thread_ts
            .and_then(|ts| self.watch_in(ask.channel, ts))
            .and_then(|w| w.dot.as_deref())
            .and_then(|id| self.dot_by_id(id));
        let chosen = match (in_thread, given) {
            (Some(thread), Some(given)) if thread.id != given.id => {
                return Err(format!(
                    "This thread belongs to the Dot {}. Start a new thread (no threadTs) to ask {}.",
                    thread.name, given.name
                ));
            }
            (Some(thread), _) => thread,
            // Someone else's thread, or one that is not watched any more: nothing is typed in the
            // owner's name there.
            (None, Some(given)) if ask.thread_ts.is_some() => {
                return Err(format!(
                    "This thread is not one of the Dot {}. Start a new one (no threadTs), or send without naming the Dot to post as the bot.",
                    given.name
                ));
            }
            (None, Some(given)) => given,
            // A Dot's thread that is not watched any more: the bot's post would reach nobody.
            (None, None)
                if ask
                    .thread_ts
                    .is_some_and(|ts| self.watch_in(ask.channel, ts).is_none())
                    && self
                        .dots
                        .iter()
                        .any(|d| ask.channel == Some(d.channel.as_str())) =>
            {
                return Err("This thread in a Dot's channel is not watched any more, so an answer would not reach you. Start a new one (no threadTs) for the Dot, or set mention to write to a person as the bot.".into());
            }
            (None, None) if ask.channel.is_some() => return Ok(None),
            (None, None) if ask.thread_ts.is_some() => {
                return Err("Provide channel: this thread is not watched".into());
            }
            (None, None) => match self.dot_of_mono(ask.mono) {
                Some(dot) => dot,
                None => return Ok(None),
            },
        };
        if ask.mono == Some(NO_DOT) {
            return Err(
                "This Mono is set to use no Dot. The user can change that in the Mono's settings."
                    .into(),
            );
        }
        if !chosen.enabled {
            return Err(format!(
                "The Dot {} is off. The user can turn it on in Settings > Integrations > Slack.",
                chosen.name
            ));
        }
        Ok(Some(chosen.clone()))
    }

    /// The other Dot that is on and shown under the same name in Slack: a typed mention could pick
    /// either of them.
    pub fn handle_twin(&self, dot: &Dot) -> Option<&Dot> {
        if dot.handle.is_empty() {
            return None;
        }
        self.dots
            .iter()
            .find(|d| d.id != dot.id && d.enabled && same(&d.handle, &dot.handle))
    }

    /// What `users.info` said about a Dot's user.
    pub fn learn_dot(&mut self, id: &str, user: &str, handle: &str, bot: &str) {
        if let Some(dot) = self
            .dots
            .iter_mut()
            .find(|d| d.id == id && d.user_id == user)
        {
            dot.handle = handle.to_owned();
            dot.bot_id = bot.to_owned();
            dot.bot_user = user.to_owned();
        }
    }

    /// Remembers why the last message fell back to another route, for the status line.
    pub(super) fn note_route(&mut self, id: &str, delivery: &super::route::Delivery) {
        if let Some(dot) = self.dots.iter_mut().find(|d| d.id == id) {
            dot.last_problem = super::redact(delivery.before.as_deref().unwrap_or(""));
            dot.last_failed = false;
        }
    }

    /// Remembers why the last message failed, for the status line.
    pub(super) fn note_failed_send(&mut self, id: &str, why: &str) {
        if let Some(dot) = self.dots.iter_mut().find(|d| d.id == id) {
            dot.last_problem = super::redact(why);
            dot.last_failed = true;
        }
    }

    /// Makes a Dot another Slack user. The old one's threads go with it: nothing it still writes
    /// reaches a Mono.
    pub fn replace_dot(&mut self, id: &str, user: &str) {
        let Some(dot) = self.dots.iter_mut().find(|d| d.id == id) else {
            return;
        };
        if dot.user_id == user {
            return;
        }
        let had_one = !dot.user_id.is_empty();
        dot.become_user(user.to_owned());
        if had_one {
            self.forget_dot_threads(id);
        }
    }

    /// Removes a Dot and its threads.
    pub fn remove_dot(&mut self, id: &str) {
        self.forget_dot_threads(id);
        self.dots.retain(|d| d.id != id);
        if self.default_dot == id {
            self.default_dot = self.dots.first().map(|d| d.id.clone()).unwrap_or_default();
        }
    }

    fn forget_threads(&mut self, gone: impl Fn(&Watch) -> bool) -> usize {
        let (out, kept): (Vec<Watch>, Vec<Watch>) = self.watches.drain(..).partition(|w| gone(w));
        self.watches = kept;
        let covers = |channel: &str, thread: &str| {
            out.iter()
                .any(|w| w.channel == channel && w.thread_ts == thread)
        };
        self.pending
            .retain(|p| !covers(&p.message.channel, p.message.thread()));
        self.notices.retain(|n| !covers(&n.channel, &n.thread_ts));
        out.len()
    }

    /// Stops watching one thread. Nothing is deleted in Slack.
    pub fn forget_thread(&mut self, channel: &str, thread: &str) -> usize {
        self.forget_threads(|w| w.channel == channel && w.thread_ts == thread)
    }

    pub fn forget_dot_threads(&mut self, id: &str) -> usize {
        self.forget_threads(|w| w.dot.as_deref() == Some(id))
    }

    /// Stops watching the threads whose Dot has answered the last message.
    pub fn forget_answered(&mut self) -> usize {
        self.forget_threads(Watch::answered)
    }

    /// Notes that a message went to a Dot in a watched thread and that an answer is due.
    pub fn asked(&mut self, channel: &str, thread: &str, ts: &str, now: i64, slow: bool) {
        let wait = if slow { SLOW_WAIT_SECS } else { ANSWER_SECS };
        if let Some(watch) = self.watch_mut(channel, thread) {
            watch.person = false;
            // About this message, not an earlier one of the thread.
            watch.slow_until = slow.then_some(now + wait);
            watch.asked = Some(Asked {
                ts: ts.to_owned(),
                answer_by: Some(now + wait),
                answered_at: None,
                ..Asked::default()
            });
        }
    }

    fn watch_mut(&mut self, channel: &str, thread: &str) -> Option<&mut Watch> {
        self.watches
            .iter_mut()
            .rev()
            .find(|w| w.channel == channel && w.thread_ts == thread)
    }

    /// The thread's Dot answered: it is not silent, here or in its other threads.
    pub fn dot_answered(&mut self, channel: &str, thread: &str, now: i64) {
        let Some(watch) = self.watch_mut(channel, thread) else {
            return;
        };
        let Some(dot) = watch.dot.clone() else {
            return;
        };
        let asked = watch.asked.get_or_insert_with(Asked::default);
        asked.answer_by = None;
        asked.answered_at = Some(now);
        watch.slow_until = None;
        self.dot_works(&dot);
        self.notices
            .retain(|n| !(n.channel == channel && n.thread_ts == thread));
    }

    /// The Dot answered somewhere (a thread, or the test in Settings): it is not silent.
    pub fn dot_works(&mut self, id: &str) {
        for watch in &mut self.watches {
            if watch.dot.as_deref() == Some(id) {
                if let Some(asked) = &mut watch.asked {
                    asked.silent = false;
                }
            }
        }
    }

    /// Whether `watch`'s question is still the last one of its thread.
    pub fn still_asked(&self, watch: &Watch) -> bool {
        let ts = |w: &Watch| w.asked.as_ref().map(|a| a.ts.clone());
        self.watch_in(Some(&watch.channel), &watch.thread_ts)
            .is_some_and(|now| ts(now) == ts(watch))
    }

    /// Whether a silence is old enough to be no news any more: a daily limit is over by then.
    fn is_old_silence(asked: &Asked, now: i64) -> bool {
        asked.silent && now - asked.silent_at >= SILENT_SECS
    }

    pub fn has_old_silence(&self, now: i64) -> bool {
        let mut asked = self.watches.iter().filter_map(|w| w.asked.as_ref());
        asked.any(|a| Self::is_old_silence(a, now))
    }

    pub fn forget_old_silence(&mut self, now: i64) {
        for asked in self.watches.iter_mut().filter_map(|w| w.asked.as_mut()) {
            if Self::is_old_silence(asked, now) {
                asked.silent = false;
            }
        }
    }

    /// The threads whose Dot should have answered by now.
    pub fn overdue(&self, now: i64) -> Vec<Watch> {
        self.watches
            .iter()
            .filter(|w| w.dot.is_some())
            .filter(|w| {
                w.asked
                    .as_ref()
                    .is_some_and(|a| a.answer_by.is_some_and(|by| now >= by))
            })
            .cloned()
            .collect()
    }

    /// Looks at the thread again later (Slack could not be asked whether the Dot answered).
    pub fn recheck(&mut self, channel: &str, thread: &str, at: i64) {
        if let Some(asked) = self
            .watch_mut(channel, thread)
            .and_then(|w| w.asked.as_mut())
        {
            if asked.answer_by.is_some() {
                asked.answer_by = Some(at);
            }
        }
    }

    /// The Dot did not answer: kept as a state, and told to the thread's owner once.
    pub fn went_silent(&mut self, channel: &str, thread: &str, now: i64) {
        let Some(watch) = self.watch_mut(channel, thread) else {
            return;
        };
        let Some(asked) = watch.asked.as_mut().filter(|a| a.answer_by.is_some()) else {
            return;
        };
        asked.answer_by = None;
        asked.silent = true;
        asked.silent_at = now;
        let by_bot = watch.slow_until.is_some();
        let (owner, id) = (watch.owner.clone(), watch.dot.clone().unwrap_or_default());
        let dot = self
            .dot_by_id(&id)
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Dot".into());
        self.notices.push(Notice {
            owner,
            channel: channel.to_owned(),
            thread_ts: thread.to_owned(),
            dot,
            by_bot,
        });
    }

    /// Whether the last thing known about a Dot is that it does not answer.
    pub fn dot_is_silent(&self, id: &str) -> bool {
        self.watches
            .iter()
            .any(|w| w.dot.as_deref() == Some(id) && w.asked.as_ref().is_some_and(|a| a.silent))
    }

    /// Makes one Dot of the contact an older app saved. Its threads are the ones in its channel.
    /// Its owner stays the saved user token's identity, so removing that token still ends the trust.
    pub(super) fn migrate_dot(&mut self) -> bool {
        let old = self.legacy_dot.clone();
        if !self.dots.is_empty() || old == Default::default() {
            return false;
        }
        let known = !self.legacy_bot_id.is_empty() && self.legacy_bot_user == old.user_id;
        let dot = Dot {
            user_id: old.user_id.clone(),
            bot_id: if known {
                self.legacy_bot_id.clone()
            } else {
                String::new()
            },
            bot_user: if known { old.user_id } else { String::new() },
            channel: old.channel,
            browser_profile: old.browser_profile,
            instructions: old.instructions,
            ..Dot::named("Dot")
        };
        for watch in &mut self.watches {
            if watch.dot.is_none() && !dot.channel.is_empty() && watch.channel == dot.channel {
                watch.dot = Some(dot.id.clone());
            }
        }
        self.default_dot = dot.id.clone();
        self.dots.push(dot);
        true
    }

    /// Writes the default Dot where an older app looks for the only one.
    pub(super) fn mirror_dot(&mut self) {
        let dot = self.default_dot().cloned().unwrap_or_default();
        self.legacy_bot_id = dot.bot_id;
        self.legacy_bot_user = dot.bot_user;
        self.legacy_dot = super::watch::DotConfig {
            user_id: dot.user_id,
            channel: dot.channel,
            browser_profile: dot.browser_profile,
            instructions: dot.instructions,
        };
    }
}

#[cfg(test)]
mod tests;
