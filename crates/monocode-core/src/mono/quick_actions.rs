//! Mono actions: one-click buttons for operations the user repeats with a Mono ("review open
//! PRs", "summarize today"). Each has a name, a prompt template and, optionally, one of the Mono's
//! task categories (`autonomy::TaskCategory`). Running one sends the expanded prompt into the
//! Mono's chat as the user's message; while that turn runs, the app caps every class at the
//! category's level, so an action can only lower how far the Mono goes on its own, never raise
//! it. The hard rules hold as always.
use super::autonomy::{self, Autonomy, Level};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// At most this many actions per Mono.
pub const MAX: usize = 12;
/// A name fits on a button.
pub const NAME_MAX: usize = 40;
/// A prompt template, in characters.
pub const PROMPT_MAX: usize = 4_000;
/// The placeholders a template may use.
pub const PLACEHOLDERS: [&str; 3] = ["{{date}}", "{{time}}", "{{mono}}"];

/// One button.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickAction {
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// The task category whose level caps the turn, by name. `None`: the Mono's own levels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

/// A Mono action's message, queued or in flight in the Mono's chat: the level that caps its turn.
/// Saved with the Mono, so the cap holds after a restart and when a failed message is sent again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    /// The id of the chat message (`Message::id`).
    pub message: String,
    pub category: String,
    pub level: Level,
}

/// The most turns a Mono keeps; older ones are of messages long gone.
pub const MAX_TURNS: usize = 32;

/// Why an action does not run while the Mono's chat is busy: a message sent into a running turn
/// would join that turn, which runs at the Mono's own levels.
pub const BUSY: &str =
    "The Mono is busy. Run the action when its chat is idle (nothing running or waiting to be sent).";

/// A checked action: a one-line name, a non-empty prompt, and a category the Mono has.
pub fn check(
    name: &str,
    prompt: &str,
    category: Option<&str>,
    autonomy: &Autonomy,
) -> Result<(String, String, Option<String>), String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty()
        || name.chars().count() > NAME_MAX
        || name.chars().any(super::api::is_format_char)
    {
        return Err(format!(
            "An action name has 1 to {NAME_MAX} visible characters"
        ));
    }
    let prompt = prompt.trim();
    if prompt.is_empty() || prompt.chars().count() > PROMPT_MAX {
        return Err(format!("An action prompt has 1 to {PROMPT_MAX} characters"));
    }
    let category = match category.map(str::trim).filter(|c| !c.is_empty()) {
        None => None,
        Some(name) => Some(
            autonomy
                .task(name)
                .ok_or_else(|| format!("This Mono has no task category \"{name}\""))?
                .name
                .clone(),
        ),
    };
    Ok((name, prompt.to_owned(), category))
}

/// The level that caps a run of `action`: its category's, `None` without one. A category the
/// Mono no longer has refuses the run rather than letting it run uncapped.
pub fn cap(action: &QuickAction, autonomy: &Autonomy) -> Result<Option<Level>, String> {
    match &action.category {
        None => Ok(None),
        Some(name) => autonomy.task(name).map(|t| Some(t.level)).ok_or_else(|| {
            format!(
                "The task category \"{name}\" of \"{}\" was removed. Pick another category for it in the Mono's settings.",
                action.name
            )
        }),
    }
}

/// The template with its placeholders filled in.
pub fn expand(template: &str, mono: &str, date: &str, time: &str) -> String {
    template
        .replace("{{date}}", date)
        .replace("{{time}}", time)
        .replace("{{mono}}", mono)
}

/// What goes into the chat: the action's name, the cap the app applies, then the prompt.
pub fn message(action: &QuickAction, prompt: &str, cap: Option<Level>) -> String {
    let mut head = format!("[Action: {}]", action.name);
    if let (Some(category), Some(level)) = (&action.category, cap) {
        head.push_str(&format!(
            " Autonomy for this turn: {} ({category}). The app holds every app action at that level or lower (the browser keeps the Mono\'s own level); name \"{category}\" as intent.task.",
            level.label()
        ));
    }
    format!("{head}\n\n{prompt}")
}

/// A new action with a fresh id.
pub fn new(name: String, prompt: String, category: Option<String>) -> QuickAction {
    QuickAction {
        id: format!("qa{:012x}", rand::random::<u64>() & 0xffff_ffff_ffff),
        name,
        prompt,
        category,
    }
}

/// The actions as a paired device sees them: what each one is, and the level it runs at.
pub fn to_remote(actions: &[QuickAction], autonomy: &Autonomy) -> Value {
    Value::Array(
        actions
            .iter()
            .map(|a| {
                let cap = cap(a, autonomy);
                json!({
                    "id": a.id,
                    "name": a.name,
                    "prompt": a.prompt,
                    "category": a.category,
                    "level": cap.as_ref().ok().copied().flatten().map(Level::id),
                    "levelLabel": cap.as_ref().ok().copied().flatten().map(Level::label),
                    "unavailable": cap.err(),
                })
            })
            .collect(),
    )
}

/// Every class at most `cap`; the task categories stay and can lower further.
pub fn capped(autonomy: &Autonomy, cap: Level) -> Autonomy {
    let mut out = autonomy.clone();
    for class in autonomy::Class::ALL {
        out.classes
            .insert(class, autonomy.class_level(class).min(cap));
    }
    out.level = autonomy.level.min(cap);
    out
}

#[cfg(test)]
mod tests;
