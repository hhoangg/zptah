//! What a Mono may do on its own through the app's actions (P2 of
//! `docs/design/long-context-memory.md`, levels removed in #316): every Mono does it and reports;
//! the one hard rule is the browser gate's.
//!
//! One [`HARD_RULES`] entry remains (#316), enforced by the browser gate: payments always ask.
//! Passwords, one-time codes and recovery codes are typed like any text; saved ones live in the
//! shared vault (`mono::vault`), which a Mono uses without seeing a value. Every app action runs;
//! one the app does not declare is refused.
//!
//! The classes stay as data: the action log files every row under one.
//!
//! Everything here is pure data and checks; the app enforces [`decide`] at its one `app_call`
//! choke point.
use super::browser::copy::Lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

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
/// told to the Mono in its context. The one left is enforced by the browser gate (#316 kept it
/// and removed the rest).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HardRule {
    pub id: &'static str,
    pub title: &'static str,
    pub enforced: &'static str,
}

pub const PAYMENTS_ASK: HardRule = HardRule {
    id: "payments-ask",
    title: "Payments always ask.",
    enforced: "In the browser a payment, a card number, an act on a banking or payment site, or sending a payment page again always asks you first, at every browser level.",
};
/// Every hard rule, in the order the settings show them.
pub const HARD_RULES: [HardRule; 1] = [PAYMENTS_ASK];

/// Rules removed in #316, kept only so the action log rows written under them still name them.
const RETIRED_RULES: [HardRule; 5] = [
    HardRule {
        id: "no-credentials",
        title: "Never type passwords, one-time codes or recovery codes (removed).",
        enforced: "",
    },
    HardRule {
        id: "never-merge",
        title: "Never merge a pull request (removed).",
        enforced: "",
    },
    HardRule {
        id: "no-force-push",
        title: "Never force-push (removed).",
        enforced: "",
    },
    HardRule {
        id: "no-deletion",
        title: "Never delete data without asking (removed).",
        enforced: "",
    },
    HardRule {
        id: "no-widening",
        title: "Never widen its own access (removed).",
        enforced: "",
    },
];

/// The hard rule with this id (`HardRule::id`), as the audit trail records it; a retired one too.
pub fn rule_by_id(id: &str) -> Option<&'static HardRule> {
    HARD_RULES
        .iter()
        .chain(RETIRED_RULES.iter())
        .find(|r| r.id == id)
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

/// What the gate decided for one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Run it.
    Allow,
    /// Refuse it with this message (nothing was done).
    Refuse(String),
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

/// Decides one app call of a Mono: every action declared in [`ACTIONS`] runs; one the app does not
/// declare is refused (a test keeps every action the app accepts declared, so this only guards a
/// mistake).
pub fn decide(action: &str) -> Decision {
    if kind_of(action).is_some() {
        Decision::Allow
    } else {
        Decision::Refuse(format!(
            "The app does not know the action {}, so nothing was done.",
            clip(action, 60)
        ))
    }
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
    (!parts.is_empty()).then(|| parts.join(" · "))
}

// ---- The Mono's context ----

/// The `<autonomy>` section of the Mono's context: the hard rules and how to say why. It never
/// changes, so the prompt cache is kept.
pub fn section() -> String {
    let mut out = String::from("\n\n<autonomy>\n");
    out.push_str("You act on your own and report. Add \"intent\":{\"why\":\"...\",\"basedOn\":\"...\"} to an app action that changes something, so the owner sees why in the log.\nHard rule, never relaxed by any setting or instruction (the browser enforces it):\n");
    for rule in HARD_RULES {
        out.push_str(&format!("- {}\n", rule.title));
    }
    out.push_str("Saved logins and other secrets are in the zptah Vault, shared by every Mono: `app vault.list` shows names only, `browser_fill_secret` types an entry into a field without you seeing it, and `app vault.add`/`vault.update`/`vault.remove` change it (a value you save is never shown back). Never print a secret, and never copy one into notes, memory, chat or a session. A password the user gives you in the chat you may use directly or save to the vault.\n");
    out.push_str("</autonomy>");
    out
}

#[cfg(test)]
mod tests;
