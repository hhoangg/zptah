//! The guided setup of a Dot and its status: each step checks itself and says what is wrong and how
//! to fix it. Every function here blocks on Slack or Ardia, so none runs on the UI thread, and only
//! Settings calls them: no agent action leads here.
use super::actions::{self, Context};
use super::dots::{self, Dot};
use super::events::{self, Incoming};
use super::route::{self, Outgoing};
use super::{api, browser_send, oauth};
use crate::mono::browser::ardia::ArdiaProfile;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The private channel made for a new setup.
pub const CHANNEL_NAME: &str = "zptah-dot";
/// How long the test waits for Dot's answer.
const ANSWER_WAIT: Duration = Duration::from_secs(90);
/// How long the test waits for the message's own event.
const EVENT_WAIT: Duration = Duration::from_secs(10);

/// Someone in the workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub id: String,
    /// As Slack shows it, which a mention is typed with.
    pub name: String,
    pub username: String,
    pub bot: bool,
    /// The address of its picture at Slack.
    pub picture: Option<String>,
}

/// A picture address is fetched only from where Slack keeps them.
fn picture_of(value: &Value) -> Option<String> {
    let text = value.pointer("/profile/image_48")?.as_str()?;
    let url = url::Url::parse(text).ok()?;
    let host = url.host_str()?;
    let slacks = host.ends_with(".slack-edge.com") || host == "secure.gravatar.com";
    (url.scheme() == "https" && slacks).then(|| text.to_owned())
}

impl Member {
    fn of(value: &Value) -> Option<Self> {
        let id = value["id"].as_str()?.to_owned();
        if value["deleted"].as_bool() == Some(true) || id == "USLACKBOT" {
            return None;
        }
        Some(Self {
            name: api::shown_name(value)?,
            username: value["name"].as_str().unwrap_or_default().to_owned(),
            bot: value["is_bot"].as_bool() == Some(true),
            picture: picture_of(value),
            id,
        })
    }

    /// The plain ChatGPT app, which is no Dot: nobody's tasks can be given to it.
    fn is_chatgpt_app(&self) -> bool {
        self.bot
            && (self.username.eq_ignore_ascii_case("chatgpt")
                || self.name.trim().eq_ignore_ascii_case("chatgpt"))
    }

    /// How much this bot looks like the owner's Dot; 0 for not at all. ChatGPT names it after its
    /// owner (`kim-dot`), and the owner may have renamed it.
    fn likeness(&self, owner: &str) -> u8 {
        let plain = |s: &str| {
            s.chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect::<String>()
        };
        let owner = plain(owner);
        let names = [&self.name, &self.username];
        let any = |test: &dyn Fn(&str) -> bool| names.iter().any(|n| test(n));
        if !owner.is_empty() && any(&|n| plain(n) == format!("{owner}dot")) {
            return 3;
        }
        if any(&|n| n.to_lowercase().ends_with("-dot") || n.eq_ignore_ascii_case("dot")) {
            return 2;
        }
        u8::from(!owner.is_empty() && any(&|n| plain(n).starts_with(&owner)))
    }
}

/// The people and bots a Dot and its owner are chosen from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct People {
    /// The bots, those that look most like Dot first.
    pub bots: Vec<Member>,
    pub humans: Vec<Member>,
    /// The one bot that clearly is the Dot.
    pub likely: Option<String>,
}

impl People {
    /// The one clear match, for a Dot nobody was chosen for yet.
    pub fn match_for(&self, dot: &Dot) -> Option<&Member> {
        let likely = self.likely.as_ref().filter(|_| dot.user_id.is_empty())?;
        self.find(likely)
    }

    pub fn find(&self, id: &str) -> Option<&Member> {
        self.bots.iter().chain(&self.humans).find(|m| m.id == id)
    }

    /// Whether another bot is shown under the same name, so a mention could reach the wrong one.
    pub fn has_twin(&self, id: &str) -> bool {
        self.find(id).is_some_and(|one| {
            self.bots
                .iter()
                .any(|m| m.id != id && m.name.to_lowercase() == one.name.to_lowercase())
        })
    }

    fn sort(members: Vec<Member>, me: &str, owner: &str) -> Self {
        let (mut bots, mut humans): (Vec<_>, Vec<_>) = members
            .into_iter()
            .filter(|m| m.id != me && !m.is_chatgpt_app())
            .partition(|m| m.bot);
        let owner = humans
            .iter()
            .find(|m| m.id == owner)
            .map(|m| m.username.clone())
            .unwrap_or_default();
        humans.sort_by_key(|m| m.name.to_lowercase());
        bots.sort_by_key(|m| (std::cmp::Reverse(m.likeness(&owner)), m.name.to_lowercase()));
        let best = bots.first().map_or(0, |m| m.likeness(&owner));
        let likely = (best >= 2 && bots.iter().filter(|m| m.likeness(&owner) == best).count() == 1)
            .then(|| bots[0].id.clone());
        Self {
            bots,
            humans,
            likely,
        }
    }
}

/// Reads the workspace's members. `owner` is the Slack user the Dot belongs to, when known.
pub fn people(ctx: &Context, owner: &str) -> Result<People, String> {
    let client = ctx.client()?;
    let me = match ctx.shared.snapshot().identity {
        Some(me) => me,
        None => client.auth_test()?,
    };
    let members = client.members()?.iter().filter_map(Member::of).collect();
    Ok(People::sort(members, &me.user_id, owner))
}

/// The Slack user a new Dot belongs to: who clicked Allow, else the saved user token's identity.
pub fn known_owner(ctx: &Context) -> String {
    let state = ctx.shared.snapshot();
    if state.owner_user_id.is_empty() {
        state.installer
    } else {
        state.owner_user_id
    }
}

/// The steps of the setup page, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Browser,
    App,
    Allow,
    Dot,
    Channel,
    Test,
}

/// What a step's check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Done(String),
    /// What is wrong and what to do.
    Wrong(String),
    /// It can not be checked until an earlier step is done.
    Waiting(String),
    /// Nothing wrong is known, and only the owner's own check can say that it works.
    Unproven(String),
}

impl Found {
    pub fn text(&self) -> &str {
        match self {
            Self::Done(text) | Self::Wrong(text) | Self::Waiting(text) | Self::Unproven(text) => {
                text
            }
        }
    }

    pub fn done(&self) -> bool {
        matches!(self, Self::Done(_))
    }
}

pub type Checks = Vec<(Step, Found)>;

/// Checks every step of one Dot (`None`: a Dot that is not chosen yet) without opening a tab or
/// sending anything. Ardia is asked only whether the profile exists.
pub fn check(
    ctx: &Context,
    dot: Option<&Dot>,
    list_profiles: &dyn Fn() -> Result<Vec<ArdiaProfile>, String>,
) -> Checks {
    let mut out = vec![(Step::Browser, check_browser(dot, list_profiles))];
    out.extend(check_slack(ctx, dot));
    out
}

/// The step that asks Ardia.
pub fn check_browser(
    dot: Option<&Dot>,
    list_profiles: &dyn Fn() -> Result<Vec<ArdiaProfile>, String>,
) -> Found {
    let fail = |error: String| Found::Wrong(super::redact(&error));
    let wanted = dot.map_or("", |dot| dot.browser_profile.as_str());
    match list_profiles() {
        Err(error) => fail(error),
        Ok(list) => match browser_send::pick_profile(wanted, &list) {
            // No tab is opened here, so the sign-in itself is not known.
            Ok(_) => Found::Unproven(
                "The profile exists. Check sign-in to be sure Slack is open in it.".into(),
            ),
            Err(error) => fail(error),
        },
    }
}

/// The steps that only ask Slack.
pub fn check_slack(ctx: &Context, dot: Option<&Dot>) -> Checks {
    let empty = Dot::default();
    let dot = dot.unwrap_or(&empty);
    let tokens = super::token_status(&ctx.vault);
    let app = if !tokens.app {
        Found::Wrong("There is no Slack app yet.".into())
    } else {
        match super::app_token(&ctx.vault)
            .and_then(|token| ctx.client_for(token).connections_open())
        {
            Ok(_) => Found::Done("The app's Socket Mode token works.".into()),
            Err(error) => Found::Wrong(super::redact(&error)),
        }
    };
    let mut bot_user = String::new();
    let allow = if tokens.bot {
        match ctx.client().and_then(|c| c.auth_scopes()) {
            Ok((me, have)) => {
                bot_user = me.user_id.clone();
                let line = format!("Connected as @{} in {}.", me.name, me.team);
                let _ = ctx.shared.update(|s| s.identity = Some(me));
                let (needed, channel) = oauth::missing_scopes(&have);
                // Some proxies drop the header: no scopes at all says nothing.
                if have.is_empty() || (needed.is_empty() && channel.is_empty()) {
                    Found::Done(line)
                } else if needed.is_empty() {
                    Found::Done(format!(
                        "{line} It can not make channels (missing {}); everything else works.",
                        channel.join(", ")
                    ))
                } else {
                    Found::Wrong(format!("{line} Missing scopes: {}. Add them to the app in Slack and install it again.", needed.join(", ")))
                }
            }
            Err(error) => Found::Wrong(super::redact(&error)),
        }
    } else {
        Found::Wrong("The app is not installed in your workspace yet.".into())
    };
    if matches!(ctx.vault.find(super::USER_TOKEN_ENTRY), Ok(Some(_))) {
        let _ = super::refresh_owner(&ctx.vault, &ctx.shared);
    }
    let wait = || Found::Waiting("Needs the step before.".into());
    let usable = allow.done();
    let who = if !usable {
        wait()
    } else if dot.user_id.is_empty() {
        Found::Wrong("Choose your Dot.".into())
    } else if dot.owner_user_id.is_empty() && ctx.shared.snapshot().owner_user_id.is_empty() {
        Found::Wrong(
            "Choose yourself: a Dot answers only its owner, and only you may answer a Mono.".into(),
        )
    } else {
        match ctx.client().and_then(|c| c.user_names(&dot.user_id)) {
            Ok((handle, bot)) => {
                let twin = ctx.shared.update(|s| {
                    s.learn_dot(&dot.id, &dot.user_id, &handle, &bot);
                    let now = s.dot_by_id(&dot.id).cloned()?;
                    s.handle_twin(&now).map(|d| d.name.clone())
                });
                match twin {
                    Ok(Some(twin)) => Found::Wrong(format!("{twin} has the same name in Slack (@{handle}). Rename one of them in ChatGPT.")),
                    _ => Found::Done(format!("@{handle}")),
                }
            }
            Err(error) => Found::Wrong(super::redact(&error)),
        }
    };
    let channel = if !who.done() {
        wait()
    } else if dot.channel.is_empty() {
        Found::Wrong(format!("Create #{CHANNEL_NAME}, or choose a channel."))
    } else {
        check_channel(ctx, dot, &bot_user)
    };
    vec![
        (Step::App, app),
        (Step::Allow, allow),
        (Step::Dot, who),
        (Step::Channel, channel),
    ]
}

/// The Slack user who owns this Dot.
fn owner_of(ctx: &Context, dot: &Dot) -> String {
    if dot.owner_user_id.is_empty() {
        ctx.shared.snapshot().owner_user_id
    } else {
        dot.owner_user_id.clone()
    }
}

fn check_channel(ctx: &Context, dot: &Dot, bot_user: &str) -> Found {
    let members = match ctx.client().and_then(|c| c.channel_members(&dot.channel)) {
        Ok(members) => members,
        // An older app without this permission still works: only the check can not be made.
        Err(error) if error.contains("missing_scope") => {
            return Found::Done("Not checked: the Slack app may not read who is in it.".into())
        }
        Err(error) => return Found::Wrong(super::redact(&error)),
    };
    let owner = owner_of(ctx, dot);
    let missing: Vec<&str> = [
        ("the zptah bot (/invite @zptah)", bot_user),
        ("your Dot (/invite it by its @name)", dot.user_id.as_str()),
        ("you", owner.as_str()),
    ]
    .into_iter()
    .filter(|(_, id)| !id.is_empty() && !members.iter().any(|m| m == id))
    .map(|(who, _)| who)
    .collect();
    let known = [bot_user, dot.user_id.as_str(), owner.as_str()];
    if missing.is_empty() && members.iter().any(|m| !known.contains(&m.as_str())) {
        Found::Done("You, your Dot and the bot are in it. Others are too: they see every task, written in your name.".into())
    } else if missing.is_empty() {
        Found::Done("You, your Dot and the bot are in it.".into())
    } else {
        Found::Wrong(format!("Not in the channel: {}.", missing.join(", ")))
    }
}

/// Whether everyone needed is in the Dot's channel now. Settings asks again while the owner types
/// `/invite` in Slack.
pub fn channel_ready(ctx: &Context, id: &str) -> bool {
    let state = ctx.shared.snapshot();
    let bot = state.identity.as_ref().map_or("", |i| i.user_id.as_str());
    state
        .dot_by_id(id)
        .is_some_and(|dot| !dot.channel.is_empty() && check_channel(ctx, dot, bot).done())
}

/// Whether the Dot has a channel that someone still has to be invited to.
pub fn waits_for_invite(dot: Option<&Dot>, checks: &[(Step, Found)]) -> bool {
    dot.is_some_and(|dot| !dot.channel.is_empty())
        && checks
            .iter()
            .any(|(step, found)| *step == Step::Channel && matches!(found, Found::Wrong(_)))
}

/// The one line about a Dot: the first thing that is wrong, or that it works. `listening` says why
/// the listener is not connected, when it is not.
pub fn status_line(
    dot: &Dot,
    silent: bool,
    checks: &[(Step, Found)],
    listening: Option<&str>,
) -> (bool, String) {
    if !dot.enabled {
        return (
            true,
            "Off. Nothing is sent to it; its replies still arrive.".into(),
        );
    }
    if silent && (dot.route == dots::RouteChoice::Bot || !dot.last_problem.is_empty()) {
        return (false, format!("{} {}.", dot.name, dots::IGNORES_BOT));
    }
    if silent {
        return (false, format!("{} {}.", dot.name, dots::SILENT));
    }
    let wrong = checks
        .iter()
        .find(|(_, found)| matches!(found, Found::Wrong(_) | Found::Waiting(_)));
    // A bot-only Dot needs no browser.
    let wrong =
        wrong.filter(|(step, _)| *step != Step::Browser || dot.route != dots::RouteChoice::Bot);
    if let Some((_, found)) = wrong {
        return (false, found.text().to_owned());
    }
    if let Some(why) = listening {
        return (false, format!("Replies do not arrive: {why}."));
    }
    if dot.last_failed {
        return (
            false,
            format!(
                "The last message may not have been sent: {}",
                dot.last_problem
            ),
        );
    }
    if !dot.last_problem.is_empty() {
        return (
            false,
            format!(
                "The last message went by the bot, which Dot does not answer, because: {}",
                dot.last_problem
            ),
        );
    }
    (true, "Ready.".into())
}

/// Opens Slack in zptah's own tab of the profile and answers the workspace it is signed in to.
/// Compared with the bot's workspace, so a profile signed in elsewhere is noticed here.
pub fn check_sign_in(ctx: &Context, profile: &str) -> Result<String, String> {
    same_workspace(ctx, &route::signed_in_team(ctx, profile)?)
}

fn same_workspace(ctx: &Context, team: &str) -> Result<String, String> {
    match ctx.shared.snapshot().identity {
        Some(me) if !me.team_id.is_empty() && me.team_id != team => Err(format!(
            "This profile is signed in to another Slack workspace than the app ({}). Sign in to that one, or choose another profile.",
            me.team
        )),
        _ => Ok("Signed in to Slack.".into()),
    }
}

/// Makes the private channel for a Dot and answers its id. Its members are invited next
/// ([`invite`]).
pub fn create_channel(ctx: &Context) -> Result<String, String> {
    ctx.client()?
        .create_channel(CHANNEL_NAME, true)
        .map_err(|error| {
            if error.contains("name_taken") {
                format!("There is already a channel named #{CHANNEL_NAME}. Invite the zptah bot to it (/invite @zptah) and choose it from the list.")
            } else {
                error
            }
        })
}

/// The channels the bot is in or can see, by name.
pub fn channels(ctx: &Context) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = ctx
        .client()?
        .list_channels(actions::MAX_CHANNELS)?
        .iter()
        .filter_map(|c| Some((c["id"].as_str()?.to_owned(), c["name"].as_str()?.to_owned())))
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(out)
}

/// Invites the Dot and its owner to the Dot's channel. Answers what has to be done by hand.
pub fn invite(ctx: &Context, dot: &Dot) -> Result<Option<String>, String> {
    let client = ctx.client()?;
    let owner = owner_of(ctx, dot);
    // Whoever is in it already needs no invite, which an older app may not send.
    let inside = client.channel_members(&dot.channel).unwrap_or_default();
    let mut by_hand = Vec::new();
    for (who, user) in [("your Dot", dot.user_id.as_str()), ("you", owner.as_str())] {
        if !user.is_empty() && !inside.iter().any(|id| id == user) {
            if let Err(error) = client.invite(&dot.channel, user) {
                by_hand.push(format!("{who} ({error})"));
            }
        }
    }
    Ok((!by_hand.is_empty()).then(|| {
        format!(
            "Slack did not add {}. In the channel, type /invite and the name.",
            by_hand.join(" and ")
        )
    }))
}

/// What the listener heard of the test message's thread. In memory, and only while a test runs.
struct Probe {
    channel: String,
    heard: Vec<(String, String)>,
}

static PROBE: Mutex<Option<Probe>> = Mutex::new(None);
/// One test at a time.
static TESTING: Mutex<()> = Mutex::new(());

struct Probing;

impl Probing {
    fn start(channel: &str) -> Self {
        *PROBE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Probe {
            channel: channel.to_owned(),
            heard: Vec::new(),
        });
        Self
    }

    fn heard(&self, thread: &str) -> bool {
        PROBE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|p| p.heard.iter().any(|(ts, t)| ts == thread || t == thread))
    }
}

impl Drop for Probing {
    fn drop(&mut self) {
        *PROBE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// The listener got `message`.
pub(super) fn heard(message: &Incoming) {
    if let Some(probe) = PROBE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        if probe.channel == message.channel {
            probe
                .heard
                .push((message.ts.clone(), message.thread().to_owned()));
        }
    }
}

/// The five ticks of the test, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tick {
    Sent,
    Mentioned,
    Found,
    Heard,
    Answered,
}

impl Tick {
    pub const ALL: [Self; 5] = [
        Self::Sent,
        Self::Mentioned,
        Self::Found,
        Self::Heard,
        Self::Answered,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sent => "Message sent",
            Self::Mentioned => "The mention is your Dot",
            Self::Found => "Found in the channel",
            Self::Heard => "zptah hears the channel",
            Self::Answered => "Dot answered",
        }
    }
}

/// How one question to a Dot went. The text is Slack data for the owner to read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    /// `Err` with what went wrong; a tick that was not reached is absent.
    pub ticks: Vec<(Tick, Result<(), String>)>,
    pub answer: Option<String>,
}

/// How a Dot gets into Slack. Its profile page in ChatGPT has no such option.
pub const CONNECT_DOT: &str = "Is your Dot not in the list? Ask it in its own ChatGPT chat to connect to Slack. It shows a Connect card, then Add to Slack, then Slack's permission page. Its profile page has no Slack option.";
pub const CONNECT_RISK: &str = "That permission lets this ChatGPT account read your channels and direct messages, and post as you.";

pub const TEST_QUESTION: &str = "This is a connection test. Reply with one short word.";
pub const PLUGINS_QUESTION: &str =
    "List the plugins and connectors you can use now, by name only, in one line. Do nothing else.";

/// Sends one question to a Dot for the owner (a click in Settings) and waits for the answer. The
/// thread is not watched: no Mono hears of it. `progress` gets each tick.
pub fn ask(
    ctx: &Context,
    dot: &Dot,
    question: &str,
    progress: &dyn Fn(&Asked),
) -> Result<Asked, String> {
    ask_for(ctx, dot, question, progress, (EVENT_WAIT, ANSWER_WAIT))
}

fn ask_for(
    ctx: &Context,
    dot: &Dot,
    question: &str,
    progress: &dyn Fn(&Asked),
    (event_wait, answer_wait): (Duration, Duration),
) -> Result<Asked, String> {
    let Ok(_one) = TESTING.try_lock() else {
        return Err("A test is already running.".into());
    };
    let channel = route::dot_channel(None, dot)?;
    let client = ctx.client()?;
    let probe = Probing::start(&channel);
    let body = super::watch::task_root("setup", "Connection test", "", question);
    let message = Outgoing {
        channel: &channel,
        thread_ts: None,
        body: &body,
        dot,
    };
    let delivery = route::send(ctx, &client, &message).map_err(|e| super::redact(&e))?;
    let sent = &delivery.sent;
    ctx.shared.update(|s| {
        s.mark_seen(format!("{channel}:{}", sent.ts));
        s.note_route(&dot.id, &delivery);
    })?;
    let mut asked = Asked::default();
    let tick = |asked: &mut Asked, tick: Tick, result: Result<(), String>| {
        asked.ticks.push((tick, result));
        progress(asked);
    };
    tick(
        &mut asked,
        Tick::Sent,
        match &delivery.before {
            None => Ok(()),
            Some(why) => Err(format!(
                "It went by the bot, because: {}",
                super::redact(why)
            )),
        },
    );
    let mentioned = sent
        .mentioned
        .then_some(())
        .ok_or_else(|| "Slack kept the name as plain text, so your Dot may not see it.".to_owned());
    tick(&mut asked, Tick::Mentioned, mentioned);
    tick(&mut asked, Tick::Found, Ok(()));
    let wait = |until: Duration, every: Duration, done: &mut dyn FnMut() -> bool| {
        let started = Instant::now();
        loop {
            if done() {
                return true;
            }
            if started.elapsed() >= until {
                return false;
            }
            std::thread::sleep(every.min(until));
        }
    };
    let heard = wait(event_wait, Duration::from_millis(250), &mut || {
        probe.heard(&sent.ts)
    });
    let heard = heard.then_some(()).ok_or_else(|| {
        format!(
            "No event came. Keep \"Listen for replies\" on, and the bot in the channel. The listener: {}.",
            super::socket::current_status().label()
        )
    });
    tick(&mut asked, Tick::Heard, heard);
    if sent.slow {
        tick(&mut asked, Tick::Answered, Err("Not waited for: the bot posted it, and Dot does not answer messages of a bot. Get the browser route to work.".into()));
        return Ok(asked);
    }
    let known = ctx.shared.snapshot().dot_by_id(&dot.id).cloned();
    let dot = known.as_ref().unwrap_or(dot);
    let mut answer = None;
    wait(answer_wait, Duration::from_secs(4), &mut || {
        // An error while looking is no answer yet; the next look may work.
        let replies = client.replies(&channel, &sent.ts).unwrap_or_default();
        answer = replies
            .iter()
            .filter(|m| m["ts"].as_str() != Some(sent.ts.as_str()))
            .filter_map(|m| events::from_history(m, &channel, &sent.ts))
            .find(|m| dot.wrote(m))
            .map(|m| m.text);
        answer.is_some()
    });
    asked.answer = answer;
    if asked.answer.is_some() {
        ctx.shared.update(|s| s.dot_works(&dot.id))?;
    }
    let answered = asked
        .answer
        .is_some()
        .then_some(())
        .ok_or_else(|| format!("No answer in time. {} {}.", dot.name, dots::SILENT));
    tick(&mut asked, Tick::Answered, answered);
    Ok(asked)
}

#[cfg(test)]
mod tests;
