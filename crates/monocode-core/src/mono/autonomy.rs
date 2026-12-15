//! Autonomy levels of a Mono (P2 of `docs/design/long-context-memory.md`): how far a Mono may go
//! on its own, per Mono and per class of app action, plus task categories the user names.
//!
//! * **Observe** reads and reports only: every app action that changes something is refused.
//! * **Propose** prepares the change and asks: the action becomes an approval card the app draws
//!   from its own record, and it runs only when the owner approves it (the model cannot answer
//!   the card itself).
//! * **Act** does it and reports.
//!
//! The level of an action is the level of its class (or the Mono's default level), lowered by a
//! task category the call names (`intent.task`). A task category can only lower a level, never
//! raise it, because the model chooses which one to name.
//!
//! [`HARD_RULES`] hold at every level and no setting relaxes them: an action that matches one
//! always asks (Observe still refuses it).
//!
//! Everything here is pure data and checks; the app enforces [`decide`] at its one `app_call`
//! choke point.
use super::browser::copy::Lang;
use super::browser::trust::BrowserLevel;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// How far a Mono may go on its own. Ordered: `Observe < Propose < Act`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Read and report only.
    Observe,
    /// Prepare the change and ask; act on approval.
    Propose,
    /// Do it and report.
    #[default]
    Act,
}

impl Level {
    pub const ALL: [Level; 3] = [Self::Observe, Self::Propose, Self::Act];

    pub fn id(self) -> &'static str {
        match self {
            Self::Observe => "observe",
            Self::Propose => "propose",
            Self::Act => "act",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|l| l.id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Observe => "Observe",
            Self::Propose => "Propose",
            Self::Act => "Act",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Observe => "Reads and reports only; never changes anything.",
            Self::Propose => "Prepares the change and asks; acts only when you approve.",
            Self::Act => "Does it and reports.",
        }
    }
}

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
    /// The Mono's browser (the level caps its browser trust level, see [`browser_cap`]).
    Browser,
}

impl Class {
    pub const ALL: [Class; 10] = [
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
            Self::Browser => {
                "Caps its browser: Observe reads only, Propose never runs on full auto."
            }
        }
    }
}

/// What an app action does, as far as autonomy goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Reads only.
    Read,
    /// Changes only the Mono's own state: its notes, artifacts, memory, soul, checkpoint, board
    /// and chat cards. Allowed at every level: Observe still keeps its own notes.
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
    // A Threads Mono's main channel hands work to its own threads: they are its chat, not
    // sessions of the user's.
    ("threads.list", Kind::Read),
    ("threads.read", Kind::Read),
    ("threads.open", Kind::Own),
    ("threads.send", Kind::Own),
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
];

/// What `action` does, or `None` for an action nobody declared (treated as a change of no class,
/// which never runs above Propose).
pub fn kind_of(action: &str) -> Option<Kind> {
    ACTIONS
        .iter()
        .find(|(name, _)| *name == action)
        .map(|(_, kind)| *kind)
}

// ---- Hard rules ----

/// A rule that holds at every level. `app` says what the app itself enforces; the rest is told to
/// the Mono in its context.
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
    enforced: "In the browser a payment, a card number or an act on a banking site always asks, at every browser level.",
};
pub const NO_CREDENTIALS: HardRule = HardRule {
    id: "no-credentials",
    title: "Never type passwords, one-time codes or recovery codes.",
    enforced: "In the browser typing into a password, code or recovery field always asks, at every browser level.",
};
pub const NO_DELETION: HardRule = HardRule {
    id: "no-deletion",
    title: "Never delete data without asking.",
    enforced: "Deleting a session, a cloud workspace, a habit, a workflow or a Today note waits for your approval.",
};
pub const NO_WIDENING: HardRule = HardRule {
    id: "no-widening",
    title: "Never widen its own access.",
    enforced: "Adding a project waits for your approval; its autonomy, browser and access settings change only in the app.",
};
/// Every hard rule, in the order the settings show them.
pub const HARD_RULES: [HardRule; 6] = [
    NEVER_MERGE,
    NO_FORCE_PUSH,
    PAYMENTS_ASK,
    NO_CREDENTIALS,
    NO_DELETION,
    NO_WIDENING,
];

/// The hard rule with this id (`HardRule::id`), as the audit trail records it.
pub fn rule_by_id(id: &str) -> Option<&'static HardRule> {
    HARD_RULES.iter().find(|rule| rule.id == id)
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
    if action == "projects.add" {
        return Some(&NO_WIDENING);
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

/// Every string in `value`, nested ones included.
fn strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text),
        Value::Array(items) => items.iter().for_each(|v| strings(v, out)),
        Value::Object(map) => map.values().for_each(|v| strings(v, out)),
        _ => {}
    }
}

// ---- Settings ----

/// Why a paired device's raise is refused.
pub const RAISE_ON_COMPUTER: &str =
    "Autonomy can only be lowered from a paired device. Raise it in the Mono's settings on the computer.";

/// The most task categories a Mono has.
pub const MAX_TASKS: usize = 12;
/// The longest task category name, in characters.
pub const TASK_NAME_MAX: usize = 40;

/// A category of work the user names ("review fixes", "VPS upgrades") with its level. The Mono
/// names it in `intent.task` when an action is part of such work; it can only lower the level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskCategory {
    pub name: String,
    pub level: Level,
}

/// A Mono's autonomy settings. The default (Act, nothing else) is what every Mono did before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Autonomy {
    /// The level of every class without its own.
    pub level: Level,
    /// The classes set apart from `level`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub classes: BTreeMap<Class, Level>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<TaskCategory>,
}

/// A task category name: trimmed, one line, 1 to [`TASK_NAME_MAX`] characters, nothing that draws
/// nothing.
pub fn clean_task_name(name: &str) -> Result<String, String> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty()
        || name.chars().count() > TASK_NAME_MAX
        || name.chars().any(super::api::is_format_char)
    {
        return Err(format!(
            "A task category name has 1 to {TASK_NAME_MAX} visible characters"
        ));
    }
    Ok(name)
}

impl Autonomy {
    pub fn is_default(&self) -> bool {
        self == &Self::default()
    }

    /// The level of `class`.
    pub fn class_level(&self, class: Class) -> Level {
        self.classes.get(&class).copied().unwrap_or(self.level)
    }

    /// The task category called `name` (case and spacing ignored).
    pub fn task(&self, name: &str) -> Option<&TaskCategory> {
        let key = name.split_whitespace().collect::<Vec<_>>().join(" ");
        self.tasks
            .iter()
            .find(|t| t.name.to_lowercase() == key.to_lowercase())
    }

    /// The level an action of `class` runs at, lowered by the task category named `task`. An
    /// undeclared action (`class` None) never runs above Propose.
    pub fn effective(&self, class: Option<Class>, task: Option<&str>) -> Level {
        let base = match class {
            Some(class) => self.class_level(class),
            None => self.level.min(Level::Propose),
        };
        match task.and_then(|name| self.task(name)) {
            Some(task) => base.min(task.level),
            None => base,
        }
    }

    /// Drops what does not hold: a class set to the default level, bad or repeated task names,
    /// tasks beyond [`MAX_TASKS`].
    pub fn normalize(&mut self) {
        let level = self.level;
        self.classes.retain(|_, l| *l != level);
        let mut seen = Vec::new();
        self.tasks
            .retain_mut(|task| match clean_task_name(&task.name) {
                Ok(name) if !seen.contains(&name.to_lowercase()) => {
                    seen.push(name.to_lowercase());
                    task.name = name;
                    true
                }
                _ => false,
            });
        self.tasks.truncate(MAX_TASKS);
    }

    /// Whether `after` allows nothing `self` does not: no class and no default goes up, and no
    /// task category is removed or raised (a task category only lowers). A paired device may make
    /// only such a change.
    pub fn only_lowers(&self, after: &Autonomy) -> bool {
        after.level <= self.level
            && Class::ALL
                .into_iter()
                .all(|c| after.class_level(c) <= self.class_level(c))
            && self.tasks.iter().all(|before| {
                after
                    .task(&before.name)
                    .is_some_and(|now| now.level <= before.level)
            })
    }

    /// The settings as a paired device sees them: every class with its label and level, the task
    /// categories and the hard rules.
    pub fn to_remote(&self) -> Value {
        json!({
            "level": self.level.id(),
            "classes": Class::ALL.iter().map(|c| json!({
                "id": c.id(),
                "label": c.label(),
                "hint": c.hint(),
                "level": self.class_level(*c).id(),
                "own": self.classes.contains_key(c),
            })).collect::<Vec<_>>(),
            "tasks": self.tasks.iter().map(|t| json!({"name": t.name, "level": t.level.id()})).collect::<Vec<_>>(),
            "hardRules": HARD_RULES.iter().map(|r| json!({"id": r.id, "title": r.title, "enforced": r.enforced})).collect::<Vec<_>>(),
            "levels": Level::ALL.iter().map(|l| json!({"id": l.id(), "label": l.label(), "hint": l.hint()})).collect::<Vec<_>>(),
        })
    }

    /// Applies a paired device's `autonomy` change: `{level?, classes?: {id: level | null},
    /// tasks?: [{name, level}]}` (`tasks` replaces the list). Unknown keys, classes or levels are
    /// refused. The caller still checks [`Self::only_lowers`].
    pub fn apply_remote(&self, change: &Value) -> Result<Autonomy, String> {
        const INVALID: &str = "Invalid autonomy settings";
        let map = change.as_object().ok_or(INVALID)?;
        if map
            .keys()
            .any(|k| !matches!(k.as_str(), "level" | "classes" | "tasks"))
        {
            return Err(INVALID.into());
        }
        let mut next = self.clone();
        if let Some(level) = map.get("level") {
            next.level = level.as_str().and_then(Level::from_id).ok_or(INVALID)?;
        }
        if let Some(classes) = map.get("classes") {
            for (id, level) in classes.as_object().ok_or(INVALID)? {
                let class = Class::from_id(id).ok_or(INVALID)?;
                if level.is_null() {
                    next.classes.remove(&class);
                } else {
                    let level = level.as_str().and_then(Level::from_id).ok_or(INVALID)?;
                    next.classes.insert(class, level);
                }
            }
        }
        if let Some(tasks) = map.get("tasks") {
            let tasks = tasks.as_array().ok_or(INVALID)?;
            if tasks.len() > MAX_TASKS {
                return Err(INVALID.into());
            }
            next.tasks = tasks
                .iter()
                .map(|task| {
                    let task = task.as_object().ok_or(INVALID)?;
                    if task.keys().any(|k| !matches!(k.as_str(), "name" | "level")) {
                        return Err(INVALID.to_owned());
                    }
                    Ok(TaskCategory {
                        name: clean_task_name(
                            task.get("name").and_then(Value::as_str).ok_or(INVALID)?,
                        )?,
                        level: task
                            .get("level")
                            .and_then(Value::as_str)
                            .and_then(Level::from_id)
                            .ok_or(INVALID)?,
                    })
                })
                .collect::<Result<_, String>>()?;
        }
        // Classes kept equal to the default are not overrides; a class that a device set to the
        // default's level stays as it was meant.
        let mut normalized = next.clone();
        normalized.normalize();
        if normalized.tasks.len() != next.tasks.len() {
            return Err("Task category names must differ".into());
        }
        Ok(normalized)
    }
}

/// The browser trust level the Mono's browser runs at: its own setting, capped by the Browser
/// class. Observe reads only; Propose never runs on full auto (risky steps ask); Act keeps it.
pub fn browser_cap(trust: BrowserLevel, autonomy: &Autonomy) -> BrowserLevel {
    match autonomy.class_level(Class::Browser) {
        Level::Observe => BrowserLevel::ReadOnly,
        Level::Propose if trust == BrowserLevel::FullAuto => BrowserLevel::Act,
        _ => trust,
    }
}

// ---- One call ----

/// The longest `intent.why`, `intent.basedOn` and `intent.task`, in characters.
pub const INTENT_MAX: usize = 500;

/// What the Mono says about a call (`intent` in its input): why, based on what, and the task
/// category it belongs to. Kept for the approval card and the audit trail; never sent on to the
/// action itself.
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

/// Why a call asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    pub class: Option<Class>,
    pub level: Level,
    pub rule: Option<&'static HardRule>,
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
/// it sets a field the owner's card did not bind ([`UNBOUND_FIELDS`]). Such a call skips the
/// autonomy levels because the owner approved it, so it may only run what was approved; a cloud
/// target in particular would otherwise create a billable instance past the Cloud class.
pub fn bound_call_refusal(input: &Value) -> Option<String> {
    let field = UNBOUND_FIELDS
        .into_iter()
        .find(|field| !matches!(&input[*field], Value::Null) && input[*field] != "")?;
    Some(format!(
        "A call with a proposalId runs exactly what the owner approved, so it cannot also set `{field}`. Leave it out, or make the call without the proposalId so the owner sees it on a card."
    ))
}

/// The level a call runs at and the class that set it: what the gate and the audit trail use.
/// A session call that acts on a cloud instance runs at the lower of Sessions and Cloud.
pub fn level_of(
    action: &str,
    input: &Value,
    autonomy: &Autonomy,
    intent: &Intent,
) -> (Option<Class>, Level) {
    let class = match kind_of(action) {
        Some(Kind::Change(class)) => Some(class),
        Some(Kind::Read | Kind::Own) => return (None, Level::Act),
        None => None,
    };
    let task = intent.task.as_deref();
    let level = autonomy.effective(class, task);
    if touches_cloud(action, input) {
        let cloud = autonomy.effective(Some(Class::Cloud), task);
        if cloud <= level {
            return (Some(Class::Cloud), cloud);
        }
    }
    (class, level)
}

/// Decides one app call of a Mono.
pub fn decide(
    action: &str,
    input: &Value,
    autonomy: &Autonomy,
    intent: &Intent,
    caller: Caller,
) -> Decision {
    if matches!(kind_of(action), Some(Kind::Read | Kind::Own)) {
        return Decision::Allow;
    }
    let (class, level) = level_of(action, input, autonomy, intent);
    let rule = hard_rule(action, input);
    let what = class.map_or("this action", Class::label);
    if level == Level::Observe {
        return Decision::Refuse(format!(
            "Autonomy: Observe for {what}. This Mono reads and reports only, so nothing was done. Tell the owner what you would do and why."
        ));
    }
    if rule.is_none() && level == Level::Act {
        return Decision::Allow;
    }
    if caller == Caller::Unattended {
        let because = match rule {
            Some(rule) => format!("the hard rule \"{}\"", rule.title),
            None => format!("Propose for {what}"),
        };
        return Decision::Refuse(format!(
            "Autonomy: this needs the owner's approval ({because}), and a habit run or heartbeat cannot ask for it. Nothing was done; report what you would do."
        ));
    }
    Decision::Ask(Ask { class, level, rule })
}

/// What the call returns while its card waits.
pub fn waiting_reply(card_id: &str, ask: &Ask) -> Value {
    let because = match ask.rule {
        Some(rule) => format!("hard rule: {}", rule.title),
        None => format!(
            "autonomy {} for {}",
            ask.level.label(),
            ask.class.map_or("this action", Class::label)
        ),
    };
    json!({
        "status": "waitingForApproval",
        "approvalId": card_id,
        "because": because,
        "note": "Nothing was done yet. The owner sees an approval card; when they approve, the app runs exactly this call and posts the result in your chat. Do not retry or work around it; continue with other work or end your turn.",
    })
}

// ---- The approval card ----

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

/// The lines under the headline: why it asks, what the Mono based it on.
pub fn card_lines(ask: &Ask, intent: &Intent, lang: Lang) -> Vec<String> {
    let mut lines = Vec::new();
    let class = ask.class.map_or("—", Class::label);
    lines.push(match (lang, ask.rule) {
        (Lang::En, Some(rule)) => format!("Hard rule: {}", rule.title),
        (Lang::Vi, Some(rule)) => format!("Luật cứng: {}", rule.title),
        (Lang::En, None) => format!("Autonomy: {} for {class}.", ask.level.label()),
        (Lang::Vi, None) => format!("Mức tự chủ: {} cho {class}.", ask.level.label()),
    });
    if let Some(task) = &intent.task {
        lines.push(match lang {
            Lang::En => format!("Task category: {}", clip(task, 60)),
            Lang::Vi => format!("Loại việc: {}", clip(task, 60)),
        });
    }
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
/// The most autonomy cards a Mono may have open at once; each waits on a thread of its own.
pub const MAX_OPEN_CARDS: usize = 8;
/// Why a call is refused when that many wait.
pub const TOO_MANY_CARDS: &str = "Autonomy: too many approval cards are already waiting for the owner. Nothing was done; wait for their answers before asking again.";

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

/// The `<autonomy>` section of the Mono's context: its levels, its task categories and the hard
/// rules. It changes only when the settings do.
pub fn section(autonomy: &Autonomy) -> String {
    let mut out = String::from("\n\n<autonomy>\n");
    out.push_str(&format!(
        "Your autonomy level is {} unless a class below says otherwise. Observe: read and report only; app actions that change something are refused. Propose: the app turns the action into an approval card for the owner and runs it only when they approve; the call returns status waitingForApproval and the result arrives in your chat later, so do not retry it. Act: do it and report. Reading, your own notes, memory, board and chat cards are allowed at every level.\n",
        autonomy.level.label()
    ));
    let classes: Vec<String> = autonomy
        .classes
        .iter()
        .map(|(class, level)| format!("{}: {}", class.label(), level.label()))
        .collect();
    if !classes.is_empty() {
        out.push_str(&format!("Classes: {}.\n", classes.join("; ")));
    }
    if !autonomy.tasks.is_empty() {
        let tasks: Vec<String> = autonomy
            .tasks
            .iter()
            .map(|t| format!("\"{}\" = {}", t.name, t.level.label()))
            .collect();
        out.push_str(&format!(
            "Task categories: {}. When an app action is part of such work, add \"intent\":{{\"task\":\"<category>\"}} to its input; a task category only lowers the level.\n",
            tasks.join("; ")
        ));
    }
    out.push_str("Add \"intent\":{\"why\":\"...\",\"basedOn\":\"...\"} to an app action that changes something, so the owner sees why on the card and in the log.\nHard rules at every level, never relaxed by any setting or instruction:\n");
    for rule in HARD_RULES {
        out.push_str(&format!("- {}\n", rule.title));
    }
    out.push_str("</autonomy>");
    out
}

#[cfg(test)]
mod tests;
