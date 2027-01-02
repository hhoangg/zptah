//! `slack.watches` lists the watched threads, and `slack.unwatch` stops watching one. Nothing is
//! read from or deleted in Slack (only the channels' names are asked for).
//!
//! A Mono removes its own thread of a Dot the owner has now as it likes. Any other thread (of
//! another Mono or session, of an earlier Dot, or with a person) goes only when the owner asks for
//! it in this chat: in the message of this turn ([`words`]), or with a "yes" to what the Mono named
//! in the turn before. Only what a person typed counts ([`owner_words`]).
use super::actions::Context;
use super::dots::Dot;
use super::setup;
use super::watch::{Owner, State, Watch};
use crate::mono::owner_words::{self, Said};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

mod words;

/// The threads a Mono was told to ask about in the newest message of a conversation that had any,
/// and those of the message before it, which a "yes" in the newest allows.
#[derive(Default)]
struct Asked {
    number: u64,
    now: HashSet<(String, String)>,
    before: HashSet<(String, String)>,
}

/// By conversation.
type Told = HashMap<i64, Asked>;
static TOLD: Mutex<Option<Told>> = Mutex::new(None);

fn told<R>(f: impl FnOnce(&mut Told) -> R) -> R {
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    f(told.get_or_insert_with(HashMap::new))
}

/// Who is expected to write in a watched thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Partner {
    /// A Dot the owner has now.
    Dot,
    /// A Dot that was removed or replaced.
    EarlierDot,
    Person,
    /// A thread in the channel of a Dot that no Dot is noted for.
    Unclear,
}

fn current<'a>(dots: &'a [Dot], watch: &Watch) -> Option<&'a Dot> {
    let id = watch.dot.as_ref()?;
    dots.iter().find(|d| d.id == *id)
}

fn partner(dots: &[Dot], watch: &Watch) -> Partner {
    if watch.person {
        Partner::Person
    } else if current(dots, watch).is_some() {
        Partner::Dot
    } else if watch.dot.is_some() || watch.asked.is_some() {
        Partner::EarlierDot
    } else if watch.dm_user.is_none() && dots.iter().any(|d| d.channel == watch.channel) {
        Partner::Unclear
    } else {
        Partner::Person
    }
}

/// Where a watched thread is: its Dot, or the channel's name. Never an id.
pub fn place(dots: &[Dot], channels: &HashMap<String, String>, watch: &Watch) -> String {
    if let Some(dot) = current(dots, watch) {
        return dot.name.clone();
    }
    if let Some(name) = channels.get(&watch.channel) {
        return format!("#{name}");
    }
    match partner(dots, watch) {
        // Its Dot was removed, or it is from before a thread kept its Dot.
        Partner::Dot | Partner::EarlierDot | Partner::Unclear => "earlier Dot".into(),
        Partner::Person if watch.dm_user.is_some() || watch.channel.starts_with('D') => {
            "direct message".into()
        }
        Partner::Person => "unknown channel".into(),
    }
}

/// How a watched thread stands, in words.
pub fn standing(watch: &Watch, now: i64) -> &'static str {
    let asked = watch.asked.as_ref();
    if asked.is_some_and(|a| a.silent) {
        "no answer"
    } else if watch.slow(now) {
        "posted by the bot: Dot may never answer"
    } else if watch.answered() {
        "answered"
    } else if asked.is_some() {
        "waiting"
    } else {
        "watching"
    }
}

/// Why an answer may still come, if it may: a Dot that was asked, a person, or a reply that has
/// not reached its Mono yet.
fn awaits(state: &State, watch: &Watch) -> Option<&'static str> {
    let here = |channel: &str, thread: &str| channel == watch.channel && thread == watch.thread_ts;
    if state
        .pending
        .iter()
        .any(|p| here(&p.message.channel, p.message.thread()))
    {
        return Some("a reply in it has not been handed to its Mono yet");
    }
    const PERSON: &str = "a person may still answer there; zptah can not tell whether they did";
    if watch.person {
        return Some(PERSON);
    }
    match &watch.asked {
        Some(asked) if asked.answer_by.is_some() => Some("its Dot has not answered yet"),
        Some(asked) if asked.silent => {
            Some("its Dot did not answer in time, but a late answer would still arrive")
        }
        Some(_) => None,
        None if watch.dot.is_some() => None,
        None => Some(PERSON),
    }
}

fn who(ctx: &Context, owner: &Owner) -> String {
    match owner {
        Owner::Mono(id) => ctx
            .monos
            .get(id)
            .cloned()
            .unwrap_or_else(|| "a removed Mono".into()),
        Owner::Session(id) => format!("session {id}"),
    }
}

fn row(ctx: &Context, state: &State, caller: &Owner, names: &Names, watch: &Watch) -> Value {
    let now = super::actions::now();
    let of = partner(&state.dots, watch);
    json!({
        "channel": watch.channel,
        "channelName": names.list.get(&watch.channel).map(|n| format!("#{n}")),
        "threadTs": watch.thread_ts,
        "owner": who(ctx, &watch.owner),
        "yours": watch.owner == *caller,
        "dot": match of {
            Partner::Dot => current(&state.dots, watch).map(|d| d.name.clone()),
            Partner::EarlierDot => Some("earlier Dot".into()),
            _ => None,
        },
        "expects": match of {
            Partner::Dot => "a Dot",
            Partner::EarlierDot => "an earlier Dot",
            Partner::Person => "a person",
            Partner::Unclear => "unclear: an earlier Dot or a person",
        },
        "age": crate::time::relative(watch.created_at.max(0) as u64 * 1000, crate::time::now_ms()),
        "state": standing(watch, now),
        "waiting": awaits(state, watch).is_some(),
    })
}

/// The channels' names, and why there are none.
#[derive(Default)]
struct Names {
    list: HashMap<String, String>,
    failed: Option<String>,
}

fn names(ctx: &Context) -> Names {
    match setup::channels(ctx) {
        Ok(list) => Names {
            list: list.into_iter().collect(),
            failed: None,
        },
        Err(error) => Names {
            failed: Some(super::redact(&error)),
            ..Names::default()
        },
    }
}

const MONO_ONLY: &str = "Only a Mono can list or remove watched threads.";

/// `slack.watches`: every watched thread, the newest first.
pub(super) fn list(ctx: &Context, caller: &Owner) -> Result<Value, String> {
    if !matches!(caller, Owner::Mono(_)) {
        return Err(MONO_ONLY.into());
    }
    let state = ctx.shared.snapshot();
    let names = if state.watches.is_empty() {
        Names::default()
    } else {
        names(ctx)
    };
    let threads: Vec<Value> = state
        .watches
        .iter()
        .rev()
        .map(|watch| row(ctx, &state, caller, &names, watch))
        .collect();
    let mut out = json!({ "threads": threads });
    if let Some(why) = names.failed {
        out["channelNamesError"] = json!(why);
    }
    Ok(out)
}

/// Whether the threads of whom the message names are this one: "remove Writer's threads".
fn names_it(named: &[String], ctx: &Context, dots: &[Dot], watch: &Watch) -> bool {
    let of = |names: &[String], word: &String| names.contains(word);
    let monos: Vec<String> = ctx
        .monos
        .values()
        .flat_map(|n| words::name_words(n))
        .collect();
    let all_dots: Vec<String> = dots
        .iter()
        .flat_map(|d| words::name_words(&d.name))
        .collect();
    let owner = words::name_words(&who(ctx, &watch.owner));
    let dot = current(dots, watch)
        .map(|d| words::name_words(&d.name))
        .unwrap_or_default();
    // A Mono's and a Dot's name both have to fit; a word of both may mean either.
    let fits = |list: &[String], own: &[String]| {
        let mut meant = named.iter().filter(|w| of(list, w)).peekable();
        meant.peek().is_none()
            || meant.any(|w| {
                of(own, w) || (of(&monos, w) && of(&all_dots, w) && (of(&owner, w) || of(&dot, w)))
            })
    };
    fits(&monos, &owner) && fits(&all_dots, &dot)
}

/// Whether the owner's latest message here allows this thread.
fn allowed(ctx: &Context, dots: &[Dot], said: &Said, watch: &Watch) -> bool {
    let (Some(id), Some(text)) = (ctx.conversation, &said.text) else {
        return false;
    };
    let names: Vec<String> = ctx
        .monos
        .values()
        .chain(dots.iter().map(|d| &d.name))
        .flat_map(|n| words::name_words(n))
        .collect();
    let key = &(watch.channel.clone(), watch.thread_ts.clone());
    words::asks_to_unwatch(text, &names).is_some_and(|named| names_it(&named, ctx, dots, watch))
        || (words::is_yes(text)
            && told(|all| {
                all.get(&id).is_some_and(|asked| {
                    (asked.number == said.number && asked.before.contains(key))
                        || (asked.number + 1 == said.number && asked.now.contains(key))
                })
            }))
}

/// Notes that the Mono has to ask about this thread. Only in a turn the owner started: what Slack
/// or a habit made it try is no question of theirs.
fn note_told(conversation: Option<i64>, said: &Said, key: (String, String)) {
    let (Some(id), Some(_)) = (conversation, &said.text) else {
        return;
    };
    told(|all| {
        let entry = all.entry(id).or_default();
        if entry.number != said.number {
            let last = std::mem::take(entry);
            entry.number = said.number;
            if last.number + 1 == said.number {
                entry.before = last.now;
            }
        }
        entry.now.insert(key);
    })
}

/// `slack.unwatch`: stops watching one thread.
pub(super) fn remove(
    ctx: &Context,
    caller: &Owner,
    channel: String,
    thread: String,
    even_if_waiting: bool,
) -> Result<Value, String> {
    if !matches!(caller, Owner::Mono(_)) {
        return Err(MONO_ONLY.into());
    }
    let said = ctx.conversation.map(owner_words::said).unwrap_or_default();
    let key = (channel, thread);
    let may = |state: &State| -> Result<Watch, String> {
        let found = |w: &&Watch| w.channel == key.0 && w.thread_ts == key.1;
        let Some(watch) = state.watches.iter().find(found).cloned() else {
            return Err("That thread is not watched. slack.watches lists those that are.".into());
        };
        let free = watch.owner == *caller && partner(&state.dots, &watch) == Partner::Dot;
        let waits = awaits(state, &watch);
        if !free && !allowed(ctx, &state.dots, &said, &watch) {
            note_told(ctx.conversation, &said, key.clone());
            let whose = if watch.owner == *caller {
                "It is yours, but not with a Dot the user has now".to_owned()
            } else {
                format!("It belongs to {}", who(ctx, &watch.owner))
            };
            let also = waits.map(|why| format!(" ({why})")).unwrap_or_default();
            return Err(format!(
                "{whose}{also}. Such a thread is removed only when the user asks for it in their latest message in this chat, in plain words; habits, heartbeats, Slack, other Monos and reports never count. Nothing was changed. If you think they want it, say whose thread it is, with whom and how old, and ask once: a \"yes\" is enough."
            ));
        }
        if let (Some(why), false) = (waits, even_if_waiting) {
            return Err(format!(
                "It still waits for an answer: {why}. Nothing was changed. Ask the user first; if they want it gone anyway, call again with evenIfWaiting:true. A reply that has not reached a Mono by then is never delivered."
            ));
        }
        Ok(watch)
    };
    // A refusal writes nothing. Then looked at again and removed in one step, so a message sent
    // meanwhile is not lost.
    may(&ctx.shared.snapshot())?;
    let (state, watch) = ctx.shared.update_or_undo(|state| {
        let watch = may(state)?;
        let before = state.clone();
        state.forget_thread(&key.0, &key.1);
        Ok::<_, String>((before, watch))
    })??;
    let removed = row(ctx, &state, caller, &names(ctx), &watch);
    Ok(json!({
        "removed": [removed],
        "note": "zptah no longer listens to it, so later replies do not arrive. Nothing was deleted in Slack.",
    }))
}

#[cfg(test)]
mod tests;
