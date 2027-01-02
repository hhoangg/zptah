//! What Settings saves about the Dots. Never reachable by an agent: `slack.config` only reads
//! ([`read`]).
use super::browser_send;
use super::dots::{Dot, RouteChoice};
use super::watch::{Shared, State};
use crate::mono::browser::ardia::ArdiaProfile;
use serde_json::{json, Value};

/// What a new Dot starts with; the owner can change it.
pub const DEFAULT_INSTRUCTIONS: &str = "Do only what this task asks. For code, work in a new branch and open a pull request; never merge. Answer in this thread when you are done, or when you need a decision.";
/// The longest instructions, and the longest list of plugins, of a Dot.
pub const MAX_INSTRUCTIONS: usize = 2000;
const MAX_NAME: usize = 60;
/// The most Dots kept.
pub const MAX_DOTS: usize = 10;

/// What an agent sees: who each Dot is, which one it gets when it names none, and whether one does
/// not answer.
pub fn read(state: &State, mono: Option<&str>) -> Value {
    let show = |dot: &Dot| {
        let silent = state.dot_is_silent(&dot.id);
        let mut out = json!({
            "id": dot.id, "name": dot.name, "userId": dot.user_id, "channel": dot.channel,
            "browserProfile": dot.browser_profile, "instructions": dot.instructions,
            "plugins": dot.plugins, "enabled": dot.enabled, "route": dot.route,
            "answering": !silent,
        });
        if silent {
            out["problem"] = json!(format!("{} {}", dot.name, super::dots::SILENT));
        }
        out
    };
    json!({
        "dot": state.dot_of_mono(mono).map(show),
        "dots": state.dots.iter().map(show).collect::<Vec<_>>(),
    })
}

/// A text field of `input`: absent or null keeps the saved value.
fn field(input: &Value, key: &str, max: usize) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if text.chars().count() <= max => Ok(Some(text.trim().into())),
        Some(Value::String(_)) => Err(format!("{key} is longer than {max} characters")),
        Some(_) => Err(format!("{key} must be text")),
    }
}

fn flag(input: &Value, key: &str) -> Result<Option<bool>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_bool()
            .map(Some)
            .ok_or_else(|| format!("{key} must be true or false")),
    }
}

/// A Slack id; empty clears the saved one.
fn slack_id(input: &Value, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        Some(Value::String(s)) if s.trim().is_empty() => Ok(Some(String::new())),
        _ => super::actions::id(input, key),
    }
}

/// Saves the fields given for one Dot and answers it. `dot` is its id; without it the default Dot is
/// changed, or one is made when there is none (`"new": true` always makes one). An empty text
/// clears a field.
pub fn configure(shared: &Shared, input: &Value) -> Result<Value, String> {
    configure_with(shared, input, &browser_send::profiles)
}

/// [`configure`] with the way Ardia's profiles are listed given, so the profile check can be tested.
/// A profile that is not an id or name of a listed profile, or names two, is refused and nothing is
/// saved. When Ardia cannot be asked (not running) the text is saved and the answer says it was not
/// checked.
pub fn configure_with(
    shared: &Shared,
    input: &Value,
    list_profiles: &dyn Fn() -> Result<Vec<ArdiaProfile>, String>,
) -> Result<Value, String> {
    let id = field(input, "dot", 64)?;
    let new = flag(input, "new")?.unwrap_or(false);
    let name = field(input, "name", MAX_NAME)?.filter(|n| !n.is_empty());
    let user = slack_id(input, "dotUserId")?;
    let channel = slack_id(input, "dotChannel")?;
    let owner = slack_id(input, "ownerUserId")?;
    let handle = field(input, "handle", 120)?;
    let instructions = field(input, "instructions", MAX_INSTRUCTIONS)?;
    let plugins = field(input, "plugins", MAX_INSTRUCTIONS)?;
    let profile = field(input, "browserProfile", 120)?;
    let enabled = flag(input, "enabled")?;
    let default = flag(input, "default")?.unwrap_or(false);
    let route = field(input, "route", 20)?
        .map(|key| RouteChoice::from_key(&key).ok_or("route is automatic, browser or bot"))
        .transpose()?;
    let mut note = None;
    if let Some(wanted) = profile.as_deref().filter(|p| !p.is_empty()) {
        match list_profiles() {
            Ok(list) => {
                browser_send::pick_profile(wanted, &list)?;
            }
            Err(_) => {
                note = Some("Ardia is not running, so the profile was not checked.".to_owned());
            }
        }
    }
    let dot = shared.update_or_undo(|s| -> Result<Dot, String> {
        // On a copy: a refusal leaves everything as it was.
        let mut next = s.clone();
        let id = match id {
            Some(id) if next.dot_by_id(&id).is_some() => id,
            Some(_) => return Err("That Dot is gone. Open the page again.".into()),
            None => match next.default_dot().filter(|_| !new) {
                Some(dot) => dot.id.clone(),
                None if next.dots.len() >= MAX_DOTS => {
                    return Err(format!("There are already {MAX_DOTS} Dots. Remove one first."))
                }
                None => {
                    let dot = Dot {
                        instructions: DEFAULT_INSTRUCTIONS.to_owned(),
                        ..Dot::named(&free_name(&next))
                    };
                    let id = dot.id.clone();
                    if next.dots.is_empty() {
                        next.default_dot = id.clone();
                    }
                    next.dots.push(dot);
                    id
                }
            },
        };
        let others = |s: &State| -> Vec<Dot> {
            s.dots.iter().filter(|d| d.id != id).cloned().collect()
        };
        let others = others(&next);
        if let Some(name) = &name {
            if others.iter().any(|d| d.name.to_lowercase() == name.to_lowercase()) {
                return Err(format!("Another Dot is already called {name}."));
            }
        }
        if let Some(user) = user.filter(|u| !u.is_empty() || next.dot_by_id(&id).is_some()) {
            if let Some(same) = others.iter().find(|d| !user.is_empty() && d.user_id == user) {
                return Err(format!("{} is already that Dot.", same.name));
            }
            next.replace_dot(&id, &user);
        }
        if let Some(dot) = next.dots.iter_mut().find(|d| d.id == id) {
            let set = |to: &mut String, value: Option<String>| {
                if let Some(value) = value {
                    *to = value;
                }
            };
            // What went wrong before says nothing about the new settings.
            let moved = |to: &str, value: &Option<String>| value.as_deref().is_some_and(|v| v != to);
            if moved(&dot.channel, &channel)
                || moved(&dot.browser_profile, &profile)
                || route.is_some_and(|r| r != dot.route)
            {
                dot.last_problem.clear();
                dot.last_failed = false;
            }
            set(&mut dot.name, name);
            set(&mut dot.channel, channel);
            set(&mut dot.owner_user_id, owner);
            set(&mut dot.handle, handle);
            set(&mut dot.instructions, instructions);
            set(&mut dot.plugins, plugins);
            set(&mut dot.browser_profile, profile);
            dot.enabled = enabled.unwrap_or(dot.enabled);
            dot.route = route.unwrap_or(dot.route);
        }
        if default {
            next.default_dot = id.clone();
        }
        let dot = next.dot_by_id(&id).cloned().unwrap_or_default();
        if dot.enabled {
            if let Some(twin) = next.handle_twin(&dot) {
                return Err(format!(
                    "{} and this Dot have the same name in Slack (@{}), so a mention could reach the wrong one. Rename one of them in ChatGPT (Dot settings), then choose it again.",
                    twin.name, dot.handle
                ));
            }
        }
        *s = next;
        Ok(dot)
    })??;
    Ok(json!({"dot": dot, "profileNote": note}))
}

/// "Dot", or "Dot 2" and so on when that is taken.
fn free_name(state: &State) -> String {
    let taken = |name: &str| state.dots.iter().any(|d| d.name.eq_ignore_ascii_case(name));
    if !taken("Dot") {
        return "Dot".into();
    }
    (2..)
        .map(|n| format!("Dot {n}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| "Dot".into())
}

/// Saves `only` as the profile of every Dot set to "Only profile", which a second profile would
/// break. A profile the owner chose stays.
pub fn pin_dot_profile(shared: &Shared, only: &ArdiaProfile) -> Result<(), String> {
    let unset = |s: &State| s.dots.iter().any(|d| d.browser_profile.is_empty());
    if !unset(&shared.snapshot()) {
        return Ok(());
    }
    shared.update(|s| {
        for dot in s.dots.iter_mut().filter(|d| d.browser_profile.is_empty()) {
            dot.browser_profile = only.id.clone();
        }
    })
}

#[cfg(test)]
mod tests;
