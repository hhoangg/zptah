//! Mono actions: one-click buttons for operations the user repeats with a Mono ("review open
//! PRs", "summarize today"). Each has a name and a prompt template. Running one sends the
//! expanded prompt into the Mono's chat as the user's message. The hard rules hold as always.
//! A `category` saved before #316 (when actions could cap a turn's autonomy level) is ignored on
//! load and dropped on the next save.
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
}

/// Why an action does not run while the Mono's chat is busy: a message sent into a running turn
/// would join that turn instead of starting its own.
pub const BUSY: &str =
    "The Mono is busy. Run the action when its chat is idle (nothing running or waiting to be sent).";

/// A checked action: a one-line name and a non-empty prompt.
pub fn check(name: &str, prompt: &str) -> Result<(String, String), String> {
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
    Ok((name, prompt.to_owned()))
}

/// The template with its placeholders filled in.
pub fn expand(template: &str, mono: &str, date: &str, time: &str) -> String {
    template
        .replace("{{date}}", date)
        .replace("{{time}}", time)
        .replace("{{mono}}", mono)
}

/// What goes into the chat: the action's name, then the prompt.
pub fn message(action: &QuickAction, prompt: &str) -> String {
    format!("[Action: {}]\n\n{prompt}", action.name)
}

/// A new action with a fresh id.
pub fn new(name: String, prompt: String) -> QuickAction {
    QuickAction {
        id: format!("qa{:012x}", rand::random::<u64>() & 0xffff_ffff_ffff),
        name,
        prompt,
    }
}

/// The actions as a paired device sees them.
pub fn to_remote(actions: &[QuickAction]) -> Value {
    Value::Array(
        actions
            .iter()
            .map(|a| json!({"id": a.id, "name": a.name, "prompt": a.prompt}))
            .collect(),
    )
}

#[cfg(test)]
mod tests;
