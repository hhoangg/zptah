//! What a Mono may do on its own through the app's actions (P2 of
//! `docs/design/long-context-memory.md`, levels removed in #316): every Mono does it and reports,
//! except what a hard rule holds.
//!
//! [`HARD_RULES`]: a merge, a force-push or a deletion through an app action waits for the owner's
//! approval card ([`decide`]); payments always ask and passwords, one-time codes and recovery
//! codes are never typed (both enforced by the browser gate). One action the app does not declare
//! is refused.
//!
//! The classes stay as data: the action log files every row under one.
//!
//! Everything here is pure data and checks; the app enforces [`decide`] at its one `app_call`
//! choke point.
use super::browser::copy::Lang;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// A class of app actions that change something. Every app action belongs to one, reads only,
/// or changes only the Mono's own notes (see [`kind_of`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Class {
    /// Start, send to, stop, answer, archive or delete coding sessions.
    Sessions,
    /// Open terminals and run commands in them.
    Terminals,
    /// Cloud workspaces: create, stop, resume, delete, move sessions to or from them.
    Cloud,
    /// Projects, worktrees and sidebar folders.
    Workspace,
    /// The user's Today list.
    Today,
    /// The Mono's habits.
    Habits,
    /// Workflows.
    Workflows,
    /// Messages to other Monos.
    Messages,
    /// Updating the app.
    App,
    /// The Mono's browser.
    Browser,
    /// The shared zptah Vault: adding, changing or removing an entry, and typing one into a page.
    Vault,
}

impl Class {
    pub const ALL: [Class; 11] = [
        Self::Sessions,
        Self::Terminals,
        Self::Cloud,
        Self::Workspace,
        Self::Today,
        Self::Habits,
        Self::Workflows,
        Self::Messages,
        Self::App,
        Self::Browser,
        Self::Vault,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Sessions => "sessions",
            Self::Terminals => "terminals",
            Self::Cloud => "cloud",
            Self::Workspace => "workspace",
            Self::Today => "today",
            Self::Habits => "habits",
            Self::Workflows => "workflows",
            Self::Messages => "messages",
            Self::App => "app",
            Self::Browser => "browser",
            Self::Vault => "vault",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Sessions => "Coding sessions",
            Self::Terminals => "Terminals",
            Self::Cloud => "Cloud workspaces",
            Self::Workspace => "Projects and folders",
            Self::Today => "Today",
            Self::Habits => "Habits",
            Self::Workflows => "Workflows",
            Self::Messages => "Other Monos",
            Self::App => "App updates",
            Self::Browser => "Browser",
            Self::Vault => "Vault",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Sessions => {
                "Start sessions, send them work, answer them, archive or delete them."
            }
            Self::Terminals => "Open terminals and run commands (servers, VPS, scripts).",
            Self::Cloud => {
                "Create, stop, resume or delete codespaces and sandboxes, move sessions."
            }
            Self::Workspace => "Add projects, create worktrees, file sessions into folders.",
            Self::Today => "Add, sync, update, complete or snooze items on your Today list.",
            Self::Habits => "Add, change, run, import or remove its habits.",
            Self::Workflows => "Add, change, run, stop or remove workflows.",
            Self::Messages => "Hand tasks to other Monos.",
            Self::App => "Check for and install app updates.",
            Self::Browser => "Browse and act on websites.",
            Self::Vault => "Add, change or remove vault entries, and type them into pages.",
        }
    }
}

/// What an app action does, as far as the gate and the log go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Reads only.
    Read,
    /// Changes only the Mono's own state: its notes, artifacts, memory, soul, checkpoint, board
    /// and chat cards.
    Own,
    /// Changes something outside the Mono.
    Change(Class),
}

/// Every app action a Mono can call and what it does. A new action must be listed here: the
/// tests fail for an action `app help` names or `api::validate` accepts that is missing.
pub const ACTIONS: &[(&str, Kind)] = &[
    ("models.list", Kind::Read),
    ("accounts.list", Kind::Read),
    ("sessions.list", Kind::Read),
    ("sessions.read", Kind::Read),
    ("sessions.start", Kind::Change(Class::Sessions)),
    ("sessions.send", Kind::Change(Class::Sessions)),
    ("sessions.draft", Kind::Change(Class::Sessions)),
    ("sessions.stop", Kind::Change(Class::Sessions)),
    ("sessions.answer", Kind::Change(Class::Sessions)),
    ("sessions.archive", Kind::Change(Class::Sessions)),
    ("sessions.delete", Kind::Change(Class::Sessions)),
    ("sessions.pullEvidence", Kind::Change(Class::Cloud)),
    ("sessions.moveToCloud", Kind::Change(Class::Cloud)),
    ("sessions.moveToLocal", Kind::Change(Class::Cloud)),
    ("sessions.cancelMove", Kind::Change(Class::Cloud)),
    ("sessions.moveStatus", Kind::Read),
    ("cloud.list", Kind::Read),
    ("cloud.status", Kind::Read),
    ("cloud.create", Kind::Change(Class::Cloud)),
    ("cloud.stop", Kind::Change(Class::Cloud)),
    ("cloud.resume", Kind::Change(Class::Cloud)),
    ("cloud.delete", Kind::Change(Class::Cloud)),
    ("folders.list", Kind::Read),
    ("folders.move", Kind::Change(Class::Workspace)),
    ("worktrees.list", Kind::Read),
    ("worktrees.create", Kind::Change(Class::Workspace)),
    ("projects.list", Kind::Read),
    ("projects.add", Kind::Change(Class::Workspace)),
    ("app.update", Kind::Change(Class::App)),
    ("terminals.list", Kind::Read),
    ("terminals.read", Kind::Read),
    ("terminals.open", Kind::Change(Class::Terminals)),
    ("terminals.send", Kind::Change(Class::Terminals)),
    ("terminals.stop", Kind::Change(Class::Terminals)),
    ("terminals.close", Kind::Change(Class::Terminals)),
    ("terminals.layout", Kind::Change(Class::Terminals)),
    ("notes.list", Kind::Read),
    ("notes.read", Kind::Read),
    ("notes.write", Kind::Own),
    ("artifacts.list", Kind::Read),
    ("artifacts.read", Kind::Read),
    ("artifacts.write", Kind::Own),
    ("soul.read", Kind::Read),
    ("soul.update", Kind::Own),
    ("checkpoint.read", Kind::Read),
    ("playbook.read", Kind::Read),
    ("usage.recent", Kind::Read),
    ("checkpoint.write", Kind::Own),
    ("memory.read", Kind::Read),
    ("memory.search", Kind::Read),
    ("memory.review", Kind::Read),
    ("memory.add", Kind::Own),
    ("memory.replace", Kind::Own),
    ("memory.remove", Kind::Own),
    ("recall.search", Kind::Read),
    ("board.list", Kind::Read),
    ("board.add", Kind::Own),
    ("board.update", Kind::Own),
    ("board.done", Kind::Own),
    ("chat.card", Kind::Own),
    ("habits.list", Kind::Read),
    ("habits.export", Kind::Read),
    ("habits.add", Kind::Change(Class::Habits)),
    ("habits.update", Kind::Change(Class::Habits)),
    ("habits.run", Kind::Change(Class::Habits)),
    ("habits.remove", Kind::Change(Class::Habits)),
    ("habits.import", Kind::Change(Class::Habits)),
    ("monos.list", Kind::Read),
    ("monos.send", Kind::Change(Class::Messages)),
    ("today.list", Kind::Read),
    ("today.sources", Kind::Read),
    ("today.statuses", Kind::Read),
    ("today.tags", Kind::Read),
    ("today.sync", Kind::Change(Class::Today)),
    ("today.add", Kind::Change(Class::Today)),
    ("today.update", Kind::Change(Class::Today)),
    ("today.note", Kind::Change(Class::Today)),
    ("today.editNote", Kind::Change(Class::Today)),
    ("today.deleteNote", Kind::Change(Class::Today)),
    ("today.complete", Kind::Change(Class::Today)),
    ("today.dismiss", Kind::Change(Class::Today)),
    ("today.snooze", Kind::Change(Class::Today)),
    ("workflows.list", Kind::Read),
    ("workflows.guide", Kind::Read),
    ("workflows.get", Kind::Read),
    ("workflows.runs", Kind::Read),
    ("workflows.validate", Kind::Read),
    ("workflows.export", Kind::Read),
    ("workflows.add", Kind::Change(Class::Workflows)),
    ("workflows.update", Kind::Change(Class::Workflows)),
    ("workflows.setInputs", Kind::Change(Class::Workflows)),
    ("workflows.import", Kind::Change(Class::Workflows)),
    ("workflows.run", Kind::Change(Class::Workflows)),
    ("workflows.stop", Kind::Change(Class::Workflows)),
    ("workflows.pause", Kind::Change(Class::Workflows)),
    ("workflows.resume", Kind::Change(Class::Workflows)),
    ("workflows.resumeRun", Kind::Change(Class::Workflows)),
    ("workflows.remove", Kind::Change(Class::Workflows)),
    ("vault.list", Kind::Read),
    ("vault.add", Kind::Change(Class::Vault)),
    ("vault.update", Kind::Change(Class::Vault)),
    ("vault.remove", Kind::Change(Class::Vault)),
];

/// What `action` does, or `None` for an action nobody declared (refused by [`decide`]).
pub fn kind_of(action: &str) -> Option<Kind> {
    ACTIONS
        .iter()
        .find(|(name, _)| *name == action)
        .map(|(_, kind)| *kind)
}

// ---- Hard rules ----

/// A rule that holds for every Mono. `enforced` says what the app itself enforces; the title is
/// told to the Mono in its context. #316 removed the autonomy levels; these rules stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardRule {
    pub id: &'static str,
    pub title: &'static str,
    pub enforced: &'static str,
}

pub const NEVER_MERGE: HardRule = HardRule {
    id: "never-merge",
    title: "Never merge a pull request.",
    enforced: "A session prompt, terminal input or Mono message that asks to merge a pull request waits for your approval.",
};
pub const NO_FORCE_PUSH: HardRule = HardRule {
    id: "no-force-push",
    title: "Never force-push.",
    enforced: "A session prompt, terminal input or Mono message that asks to force-push waits for your approval.",
};
pub const PAYMENTS_ASK: HardRule = HardRule {
    id: "payments-ask",
    title: "Payments always ask.",
    enforced: "In the browser a payment, a card number, an act on a banking or payment site, or sending a payment page again always asks you first, at every browser level.",
};
pub const NO_CREDENTIALS: HardRule = HardRule {
    id: "no-credentials",
    title: "Never type passwords, one-time codes or recovery codes.",
    enforced: "In the browser typing into a password, one-time code or recovery code field is refused at every browser level; you do that step yourself. The one exception is a value from the zptah Vault, which `browser_fill_secret` types only into such a field on the entry's own site, without the Mono seeing it.",
};
pub const NO_DELETION: HardRule = HardRule {
    id: "no-deletion",
    title: "Never delete data without asking.",
    enforced: "Deleting a session, a cloud workspace, a habit, a workflow or a Today note waits for your approval.",
};
pub const VAULT_CHANGES: HardRule = HardRule {
    id: "vault-changes",
    title: "Never remove a vault entry or change its site or value without asking.",
    enforced: "A Mono's vault.remove, or vault.update that changes an entry's site or value, waits for your approval; on the PWA such a change needs a fresh passkey.",
};
/// Every hard rule, in the order the settings show them.
pub const HARD_RULES: [HardRule; 6] = [
    NEVER_MERGE,
    NO_FORCE_PUSH,
    PAYMENTS_ASK,
    NO_CREDENTIALS,
    NO_DELETION,
    VAULT_CHANGES,
];

/// Rules removed in #316, kept only so the action log rows written under them still name them.
const RETIRED_RULES: [HardRule; 1] = [HardRule {
    id: "no-widening",
    title: "Never widen its own access (removed).",
    enforced: "",
}];

/// The hard rule with this id (`HardRule::id`), as the audit trail records it; a retired one too.
pub fn rule_by_id(id: &str) -> Option<&'static HardRule> {
    HARD_RULES
        .iter()
        .chain(RETIRED_RULES.iter())
        .find(|r| r.id == id)
}

fn merge_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)\bgh\s+pr\s+merge\b|\bauto-?merge\b|\bmerge\s+(?:the\s+|this\s+|that\s+|my\s+|your\s+|it\s+)?(?:pr\b|pull\s+request|#\d+)",
        )
        .expect("merge pattern")
    })
}

fn force_push_pattern() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\bforce[- ]?push|\bgit\s+push\b[^\n;&|]*(?:--force\b|--force-with-lease|\s-f\b|\s\+\S)")
            .expect("force push pattern")
    })
}

/// Whether the ask at `at` is negated: the word right before it (skipping small filler words such
/// as "to", "ever" or "the") is a negation, within its clause. "Do not merge", "never force-push"
/// and "đừng merge" are negated; "there are no conflicts, merge PR #3" is not, because the
/// negation belongs to another clause.
fn negated(text: &str, at: usize) -> bool {
    const NEGATIONS: [&str; 18] = [
        "not",
        "never",
        "don't",
        "dont",
        "no",
        "without",
        "avoid",
        "doesn't",
        "shouldn't",
        "mustn't",
        "won't",
        "cannot",
        "can't",
        "không",
        "đừng",
        "chưa",
        "nor",
        "neither",
    ];
    const FILLERS: [&str; 16] = [
        "to", "ever", "yet", "the", "this", "that", "it", "please", "just", "you", "we", "i",
        "should", "must", "will", "now",
    ];
    let clause = &text[..at];
    let clause = match clause.rfind(['.', '\n', '!', '?', ';', ':', ',', '—']) {
        Some(i) => {
            let mut rest = clause[i..].chars();
            rest.next();
            rest.as_str()
        }
        None => clause,
    };
    let words: Vec<String> = clause
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’')
                .replace('’', "'")
                .to_lowercase()
        })
        .filter(|w| !w.is_empty())
        .collect();
    words
        .iter()
        .rev()
        .find(|w| !FILLERS.contains(&w.as_str()))
        .is_some_and(|w| NEGATIONS.contains(&w.as_str()))
}

/// The first hard rule `text` asks to break: an affirmative ask to merge a pull request or to
/// force-push. "Do not merge" never matches.
pub fn rule_in_text(text: &str) -> Option<&'static HardRule> {
    for (pattern, rule) in [
        (merge_pattern(), &NEVER_MERGE),
        (force_push_pattern(), &NO_FORCE_PUSH),
    ] {
        if pattern.find_iter(text).any(|m| !negated(text, m.start())) {
            return Some(rule);
        }
    }
    None
}

/// The words around the first affirmative ask in `text` to break a hard rule, so a card can show
/// what triggered it even when the rest of the text is clipped. Secrets are masked in the whole
/// text before the clause is cut, so a token straddling the edge of the window cannot show its
/// unmasked tail (a cut token no longer matches the patterns that need its full length).
pub fn rule_clause(text: &str) -> Option<String> {
    let masked = super::memory::redact_output(text);
    let text = masked.as_str();
    for pattern in [merge_pattern(), force_push_pattern()] {
        if let Some(m) = pattern.find_iter(text).find(|m| !negated(text, m.start())) {
            let start = text[..m.start()]
                .char_indices()
                .rev()
                .nth(59)
                .map_or(0, |(i, _)| i);
            let end = text[m.end()..]
                .char_indices()
                .nth(60)
                .map_or(text.len(), |(i, _)| m.end() + i);
            return Some(text[start..end].to_string());
        }
    }
    None
}

/// The hard rule an app call would touch, if any. Such a call asks at every level.
pub fn hard_rule(action: &str, input: &Value) -> Option<&'static HardRule> {
    let deletes = match action {
        "sessions.delete" | "cloud.delete" | "habits.remove" | "workflows.remove"
        | "today.deleteNote" => true,
        "sessions.archive" => input["cloud"].as_str() == Some("delete"),
        _ => false,
    };
    if deletes {
        return Some(&NO_DELETION);
    }
    // Where a vault value may be typed, and what it is, are the owner's: a Mono that could
    // re-point an entry could type it on any site.
    if vault_change_asks(action, input) {
        return Some(&VAULT_CHANGES);
    }
    // A workflow's steps start sessions outside the gate, so every text of its definition counts.
    if matches!(
        action,
        "workflows.add" | "workflows.update" | "workflows.import"
    ) {
        let mut texts = Vec::new();
        strings(input, &mut texts);
        return texts.into_iter().find_map(rule_in_text);
    }
    let text_fields: &[&str] = match action {
        "sessions.start" => &["prompt", "goal"],
        "sessions.send" | "sessions.draft" => &["prompt"],
        // `pendingRequest` is the permission prompt or question the answer replies to, which the
        // app adds before the gate: approving "gh pr merge" is merging.
        "sessions.answer" => &["text", "pendingRequest"],
        "terminals.open" => &["command"],
        "terminals.send" => &["text"],
        "monos.send" => &["message"],
        _ => &[],
    };
    text_fields
        .iter()
        .filter_map(|field| input[*field].as_str())
        .find_map(rule_in_text)
}

/// Whether a vault call removes an entry or changes its site or value (a rename, username or note
/// change does not ask).
pub fn vault_change_asks(action: &str, input: &Value) -> bool {
    match action {
        "vault.remove" => true,
        "vault.update" => ["origin", "value"]
            .iter()
            .any(|key| input.get(*key).is_some_and(|v| !v.is_null())),
        _ => false,
    }
}

/// Every string in `value`, nested ones included.
fn strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text),
        Value::Array(items) => items.iter().for_each(|v| strings(v, out)),
        Value::Object(map) => map.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

// ---- One call ----

/// The longest `intent.why`, `intent.basedOn` and `intent.task`, in characters.
pub const INTENT_MAX: usize = 500;

/// What the Mono says about a call (`intent` in its input): why and based on what. Kept for the
/// audit trail; never sent on to the action itself. `task` (a task category
/// before #316) is still accepted and kept for the log, so a Mono that learned it is not refused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Intent {
    pub why: Option<String>,
    pub based_on: Option<String>,
    pub task: Option<String>,
}

/// Takes `intent` out of an app call's input. A malformed one is refused.
pub fn take_intent(input: &mut Value) -> Result<Intent, String> {
    let Some(map) = input.as_object_mut() else {
        return Ok(Intent::default());
    };
    let Some(intent) = map.remove("intent") else {
        return Ok(Intent::default());
    };
    let intent = intent
        .as_object()
        .ok_or("intent must be an object {why?, basedOn?, task?}")?;
    if let Some(key) = intent
        .keys()
        .find(|k| !matches!(k.as_str(), "why" | "basedOn" | "task"))
    {
        return Err(format!("intent does not take {key}"));
    }
    let field = |key: &str| -> Result<Option<String>, String> {
        match intent.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) if text.chars().count() <= INTENT_MAX => {
                let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
                Ok((!text.is_empty()).then_some(text))
            }
            _ => Err(format!(
                "intent.{key} must be text of at most {INTENT_MAX} characters"
            )),
        }
    };
    Ok(Intent {
        why: field("why")?,
        based_on: field("basedOn")?,
        task: field("task")?,
    })
}

/// Where a call comes from, as far as the gate cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The Mono's own chat, where the owner can answer a card.
    Chat,
    /// A habit run or heartbeat: nobody is there to approve right now.
    Unattended,
}

/// Why a call asks: the hard rule it touches, and the class it is filed under.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub class: Option<Class>,
    pub rule: &'static HardRule,
}

/// What the gate decided for one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Run it.
    Allow,
    /// Refuse it with this message (nothing was done).
    Refuse(String),
    /// Show the owner a card; run it only when they approve.
    Ask(Ask),
}

/// Whether a session call also acts on a cloud instance: `sessions.start` with a `target`
/// (creates or wakes a codespace or sandbox) or `sessions.archive` with `cloud` (stops or deletes
/// one). Such a call is held by the Cloud class as well as by Sessions.
fn touches_cloud(action: &str, input: &Value) -> bool {
    match action {
        "sessions.start" => !input["target"].is_null(),
        "sessions.archive" | "sessions.delete" => !input["cloud"].is_null(),
        _ => false,
    }
}

/// The settings a `sessions.send` or `sessions.start` that carries a `proposalId` may not set.
/// The owner approved a prompt on the Chief's card, not where or how it runs, so a cloud target,
/// runtime mode, account or model beside it was never shown to them (`goal` is refused by the
/// start itself).
pub const UNBOUND_FIELDS: [&str; 4] = ["target", "runtimeMode", "account", "model"];

/// Why a call that carries a `proposalId` is refused before it reaches the app's proposal check:
/// it sets a field the owner's card did not bind ([`UNBOUND_FIELDS`]). The owner approved
/// such a call on the Chief's card, so it may only run what was approved; a cloud target in
/// particular would otherwise create a billable instance the owner never saw.
pub fn bound_call_refusal(input: &Value) -> Option<String> {
    let field = UNBOUND_FIELDS
        .into_iter()
        .find(|field| !matches!(&input[*field], Value::Null) && input[*field] != "")?;
    Some(format!(
        "A call with a proposalId runs exactly what the owner approved, so it cannot also set `{field}`. Leave it out, or make the call without the proposalId so the owner sees it on a card."
    ))
}

/// The class a call is filed under in the action log: its own, or Cloud for a session call that
/// acts on a cloud instance. `None` for a read, the Mono's own state or an undeclared action.
pub fn class_of(action: &str, input: &Value) -> Option<Class> {
    match kind_of(action) {
        Some(Kind::Change(_)) if touches_cloud(action, input) => Some(Class::Cloud),
        Some(Kind::Change(class)) => Some(class),
        _ => None,
    }
}

/// Decides one app call of a Mono: a declared action runs unless it touches a hard rule
/// ([`hard_rule`]), which asks the owner on a card (and is refused in a habit run or heartbeat,
/// where nobody can answer). An action the app does not declare is refused (a test keeps every
/// action the app accepts declared, so this only guards a mistake).
pub fn decide(action: &str, input: &Value, caller: Caller) -> Decision {
    match kind_of(action) {
        None => {
            return Decision::Refuse(format!(
                "The app does not know the action {}, so nothing was done.",
                clip(action, 60)
            ))
        }
        Some(Kind::Read | Kind::Own) => return Decision::Allow,
        Some(Kind::Change(_)) => {}
    }
    let Some(rule) = hard_rule(action, input) else {
        return Decision::Allow;
    };
    if caller == Caller::Unattended {
        return Decision::Refuse(format!(
            "This needs the owner's approval (the hard rule \"{}\"), and a habit run or heartbeat cannot ask for it. Nothing was done; report what you would do.",
            rule.title
        ));
    }
    Decision::Ask(Ask {
        class: class_of(action, input),
        rule,
    })
}

/// What the call returns while its card waits.
pub fn waiting_reply(card_id: &str, ask: &Ask) -> Value {
    json!({
        "status": "waitingForApproval",
        "approvalId": card_id,
        "because": format!("hard rule: {}", ask.rule.title),
        "note": "Nothing was done yet. The owner sees an approval card; when they approve, the app runs exactly this call and posts the result in your chat. Do not retry or work around it; continue with other work or end your turn.",
    })
}

// ---- The action log text ----

/// `text` on one line, secrets masked, at most `max` characters. Masked before it is cut, so a
/// token cut at the edge cannot slip past the patterns that need its full length.
fn clip(text: &str, max: usize) -> String {
    let flat = super::memory::redact_output(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        format!("{}…", flat.chars().take(max).collect::<String>())
    }
}

/// What the card says the Mono wants to do, in `lang`.
pub fn verb(action: &str, input: &Value, lang: Lang) -> String {
    let session = input["sessionId"]
        .as_i64()
        .map(|n| n.to_string())
        .or_else(|| input["sessionId"].as_str().map(str::to_owned))
        .or_else(|| input["session"].as_i64().map(|n| n.to_string()))
        .unwrap_or_default();
    let vi = lang == Lang::Vi;
    let (en, vi_text): (String, String) = match action {
        "vault.add" | "vault.update" | "vault.remove" | "vault.fill" => {
            let name = clip(input["name"].as_str().unwrap_or_default(), 80);
            match action {
                "vault.add" => (
                    format!("add the vault entry {name}"),
                    format!("thêm mục {name} vào vault"),
                ),
                "vault.update" => (
                    format!("change the vault entry {name}"),
                    format!("sửa mục {name} trong vault"),
                ),
                "vault.remove" => (
                    format!("remove the vault entry {name}"),
                    format!("xoá mục {name} khỏi vault"),
                ),
                _ => (
                    format!("type the vault entry {name} into a page"),
                    format!("nhập mục {name} của vault vào trang"),
                ),
            }
        }
        "sessions.start" => ("start a coding session".into(), "mở một session".into()),
        "sessions.send" => (
            format!("send a message to session {session}"),
            format!("gửi tin nhắn tới session {session}"),
        ),
        "sessions.draft" => (
            format!("write a draft in session {session}"),
            format!("viết nháp trong session {session}"),
        ),
        "sessions.stop" => (
            format!("stop session {session}"),
            format!("dừng session {session}"),
        ),
        "sessions.answer" => (
            format!("answer session {session}"),
            format!("trả lời session {session}"),
        ),
        "sessions.archive" => (
            format!("archive session {session}"),
            format!("lưu trữ session {session}"),
        ),
        "sessions.delete" => (
            format!("delete session {session}"),
            format!("xoá session {session}"),
        ),
        "projects.add" => ("add a project".into(), "thêm một dự án".into()),
        "terminals.open" => ("open a terminal".into(), "mở một terminal".into()),
        "terminals.send" => ("type into a terminal".into(), "gõ vào một terminal".into()),
        "monos.send" => (
            "hand a task to another Mono".into(),
            "giao việc cho một Mono khác".into(),
        ),
        "cloud.delete" => (
            "delete a cloud workspace".into(),
            "xoá một workspace trên cloud".into(),
        ),
        "app.update" => ("update the app".into(), "cập nhật app".into()),
        _ => (
            format!("run {}", clip(action, 60)),
            format!("chạy {}", clip(action, 60)),
        ),
    };
    if vi {
        vi_text
    } else {
        en
    }
}

/// The details the card shows: the text the action would send, and the target.
pub fn details(action: &str, input: &Value) -> Option<String> {
    if action.starts_with("vault.") {
        return vault_details(input);
    }
    let mut parts = Vec::new();
    if let Some(project) = input["project"].as_str() {
        parts.push(format!("project {}", clip(project, 80)));
    }
    for key in ["path", "branch", "mono", "command", "label"] {
        if let Some(value) = input[key].as_str() {
            parts.push(format!("{key} {}", clip(value, 120)));
        }
    }
    // What a `sessions.answer` replies to: the owner approves seeing it.
    if let Some(value) = input["pendingRequest"].as_str() {
        parts.push(format!(
            "session asks: {}",
            clip(&value.replace('\n', " "), 300)
        ));
    }
    // What the approved run also uses: the goal sent before the prompt, and where it runs.
    if let Some(goal) = input["goal"].as_str() {
        parts.push(format!("goal {}", clip(goal, 300)));
    }
    if let Some(target) = input["target"].as_object() {
        let kind = target
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("cloud");
        let instance = match target.get("instance") {
            None | Some(Value::Null) => "new".to_string(),
            Some(Value::String(name)) => name.clone(),
            Some(other) => other.to_string(),
        };
        parts.push(format!(
            "runs in the cloud: {} {}",
            clip(kind, 40),
            clip(&instance, 80)
        ));
    }
    if let Some(cloud) = input["cloud"].as_str() {
        parts.push(format!("cloud instance: {}", clip(cloud, 40)));
    }
    for key in ["prompt", "text", "message", "instructions"] {
        if let Some(value) = input[key].as_str() {
            parts.push(clip(value, 400));
        }
    }
    if parts.is_empty() {
        let compact = serde_json::to_string(input).unwrap_or_default();
        if compact != "{}" {
            parts.push(clip(&format!("{action} {compact}"), 400));
        }
    }
    // A clipped text can hide what a hard rule matched: show the matched words first.
    let mut texts = Vec::new();
    strings(input, &mut texts);
    if let Some(clause) = texts.into_iter().find_map(rule_clause) {
        parts.insert(0, format!("asks: …{}…", clip(&clause, 160)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The details of a vault call: the entry's name, site and username, never its value or note
/// (whatever else the input holds).
fn vault_details(input: &Value) -> Option<String> {
    let parts: Vec<String> = [
        ("site", "origin"),
        ("user", "username"),
        ("renamed to", "newName"),
    ]
    .into_iter()
    .filter_map(|(label, key)| {
        input[key]
            .as_str()
            .filter(|v| !v.trim().is_empty())
            .map(|v| format!("{label} {}", clip(v, 120)))
    })
    .collect();
    let mut parts = parts;
    // A card for a new value says so, never what it is.
    if input.get("value").is_some_and(|v| !v.is_null()) {
        parts.push("a new value (hidden)".into());
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// The lines under the headline: why it asks, what the Mono based it on.
pub fn card_lines(ask: &Ask, intent: &Intent, lang: Lang) -> Vec<String> {
    let mut lines = vec![match lang {
        Lang::En => format!("Hard rule: {}", ask.rule.title),
        Lang::Vi => format!("Luật cứng: {}", ask.rule.title),
    }];
    if let Some(based) = &intent.based_on {
        lines.push(match lang {
            Lang::En => format!("Based on: {}", clip(based, 200)),
            Lang::Vi => format!("Dựa trên: {}", clip(based, 200)),
        });
    }
    lines
}

/// The session id an app action's card carries: no real run's, so a browser run that ends never
/// withdraws it.
pub const CARD_SESSION: i64 = 0;
/// Where the card says the action happens.
pub const CARD_SITE: &str = "zptah";
/// How long a card waits for the owner before nothing is done.
pub const CARD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30 * 60);
/// The most approval cards a Mono may have open at once; each waits on a thread of its own.
pub const MAX_OPEN_CARDS: usize = 8;
/// Why a call is refused when that many wait.
pub const TOO_MANY_CARDS: &str = "Too many approval cards are already waiting for the owner. Nothing was done; wait for their answers before asking again.";

/// The approval card of a call that asks: drawn by the app from this record, answered only by
/// the owner (in the Mono's chat or from a paired device). Secrets in the details are masked.
pub fn card_request(
    mono_id: &str,
    mono_label: &str,
    action: &str,
    input: &Value,
    ask: &Ask,
    intent: &Intent,
) -> super::browser::trust::approval::Request {
    use super::browser::copy::{ActionDesc, CardFacts};
    let mut facts = CardFacts::new(
        mono_label,
        CARD_SITE,
        ActionDesc::App {
            en: verb(action, input, Lang::En),
            vi: verb(action, input, Lang::Vi),
            lines_en: card_lines(ask, intent, Lang::En),
            lines_vi: card_lines(ask, intent, Lang::Vi),
        },
        Vec::new(),
    );
    facts.agent_details = details(action, input).map(|d| super::memory::redact_output(&d));
    facts.purpose = intent.why.as_deref().map(super::memory::redact_output);
    super::browser::trust::approval::Request {
        mono_id: mono_id.to_owned(),
        session_id: CARD_SESSION,
        tool: action.to_owned(),
        tab: None,
        facts,
        screenshot: None,
        offer_conversation: false,
    }
}

/// What the Mono's chat is told once a card is answered.
pub fn answered_post(
    action: &str,
    approved: bool,
    result: Option<&Result<Value, String>>,
) -> String {
    match (approved, result) {
        (true, Some(Ok(value))) => {
            let text = serde_json::to_string(value).unwrap_or_default();
            format!(
                "**Approved: {action}**\nThe owner approved it and the app ran it. Result: {}",
                clip(&super::memory::redact_output(&text), 1500)
            )
        }
        (true, Some(Err(error))) => format!(
            "**Approved: {action}**\nThe owner approved it, but it failed: {}",
            clip(&super::memory::redact_output(error), 600)
        ),
        (true, None) => format!("**Approved: {action}**\nThe owner approved it."),
        (false, _) => format!(
            "**Not approved: {action}**\nThe owner did not approve it (declined, or no answer in time). Nothing was done."
        ),
    }
}

// ---- The Mono's context ----

/// The `<autonomy>` section of the Mono's context: the hard rules and how to say why. It never
/// changes, so the prompt cache is kept.
pub fn section() -> String {
    let mut out = String::from("\n\n<autonomy>\n");
    out.push_str("You act on your own and report. Add \"intent\":{\"why\":\"...\",\"basedOn\":\"...\"} to an app action that changes something, so the owner sees why in the log.\nHard rules, never relaxed by any setting or instruction (a merge, a force-push, a deletion or a vault change waits for the owner's approval card; the browser enforces payments and credentials):\n");
    for rule in HARD_RULES {
        out.push_str(&format!("- {}\n", rule.title));
    }
    out.push_str("Saved logins and other secrets are in the zptah Vault, shared by every Mono: `app vault.list` shows names only, `browser_fill_secret` types an entry into a field without you seeing it, and `app vault.add`/`vault.update`/`vault.remove` change it (a value you save is never shown back; removing an entry or changing its site or value waits for the owner's approval). A vault value is typed only on the entry's own site, into a password or one-time code field; any other typing of a password or code is refused. Pass a value with `--input -` (stdin), never in `--json` on the command line. Entry notes are visible to every Mono: never put a secret in one. Never print a secret, and never copy one into notes, memory, chat or a session. A password the user gives you in the chat you may save to the vault and then type it with `browser_fill_secret`.\n");
    out.push_str("</autonomy>");
    out
}

#[cfg(test)]
mod tests;
