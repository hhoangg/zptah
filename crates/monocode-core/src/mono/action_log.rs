//! The audit trail of a Mono's actions (P2 of `docs/design/long-context-memory.md`): every app
//! action of a Mono that changes something logs what it did, why, based on what, the hard rule
//! that made it ask, and who approved it and when. The store never updates a row (a trigger
//! on `mono_actions_log`), prunes rows after 180 days or 5000 per Mono, and deletes them with the
//! Mono. The user reads and filters it on the desktop and the PWA (`mono.actionLog`).
//!
//! Every text is clipped and masked with the terminal-output redaction, which is pattern based: it
//! catches known token and key shapes, not an arbitrary password. So text a person types into a
//! terminal is never copied into a row (only its length), and rows are kept for a limited time
//! ([`MAX_AGE_MS`], [`MAX_ROWS`] per Mono) and deleted with their Mono.
use super::autonomy::{self, Intent, Kind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The most rows one read returns.
pub const PAGE_MAX: usize = 200;
/// The default page.
pub const PAGE_DEFAULT: usize = 50;
/// Rows older than this are deleted when the Mono writes its next row.
pub const MAX_AGE_MS: u64 = 180 * 24 * 60 * 60 * 1000;
/// The newest rows kept per Mono.
pub const MAX_ROWS: i64 = 5_000;
const WHAT_MAX: usize = 600;
const NOTE_MAX: usize = 500;
const RESULT_MAX: usize = 300;

/// The autonomy level a row was written at. The levels were removed (#316) and every new row is
/// `act`; rows written before keep the level they ran at, so the column stays as data.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Observe,
    Propose,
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
}

/// What became of the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// It ran and succeeded.
    Done,
    /// It ran and failed.
    Failed,
    /// The gate refused it (Observe, or an approval nobody could give).
    Refused,
    /// A card asks the owner.
    Waiting,
    /// The owner declined the card.
    Declined,
    /// Nobody answered the card in time, or it was withdrawn.
    Expired,
}

impl Outcome {
    pub const ALL: [Outcome; 6] = [
        Self::Done,
        Self::Failed,
        Self::Refused,
        Self::Waiting,
        Self::Declined,
        Self::Expired,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Refused => "refused",
            Self::Waiting => "waiting",
            Self::Declined => "declined",
            Self::Expired => "expired",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|o| o.id() == id)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Done => "Done",
            Self::Failed => "Failed",
            Self::Refused => "Refused",
            Self::Waiting => "Waiting for you",
            Self::Declined => "Declined",
            Self::Expired => "No answer",
        }
    }
}

/// Who let the action run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Approver {
    /// Nobody needed to: no hard rule asked.
    Autonomy,
    /// The owner, on the approval card on the computer.
    Computer,
    /// The owner, on the approval card from a paired device.
    Device,
    /// The owner, on a Chief command card.
    Chief,
    /// The owner's list of development sites where the Mono may type a password
    /// (`browser::dev_passwords`).
    DevPasswords,
}

impl Approver {
    pub fn label(self) -> &'static str {
        match self {
            Self::Autonomy => "No approval needed",
            Self::Computer => "You, on the computer",
            Self::Device => "You, on a paired device",
            Self::Chief => "You, on a Chief card",
            Self::DevPasswords => "Your development sites list",
        }
    }
}

/// One row of the trail.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    /// Set by the store; 0 before the row is written.
    #[serde(default)]
    pub seq: i64,
    pub at: u64,
    pub mono_id: String,
    pub session_id: i64,
    pub action: String,
    /// The class id (`autonomy::Class::id`), `own` for the Mono's own state, `none` for an
    /// undeclared action.
    pub class: String,
    /// The autonomy level it ran at: `act` for every row since #316 (see [`Level`]).
    pub level: Level,
    pub outcome: Outcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approver: Option<Approver>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_at: Option<u64>,
    /// What it did: the action in words and its target, masked.
    pub what: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    /// The hard rule that made it ask.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// The approval card's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    /// A short result or error, masked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
}

fn clip(text: &str, max: usize) -> String {
    let masked = super::memory::redact_output(text);
    let flat = masked.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        format!("{}…", flat.chars().take(max).collect::<String>())
    }
}

/// Whether `action` is logged: everything but reads.
pub fn logged(action: &str) -> bool {
    !matches!(autonomy::kind_of(action), Some(Kind::Read))
}

/// The class id an entry records for `action`.
pub fn class_of(action: &str) -> &'static str {
    match autonomy::kind_of(action) {
        Some(Kind::Change(class)) => class.id(),
        Some(Kind::Own) => "own",
        Some(Kind::Read) => "read",
        None => "none",
    }
}

impl Entry {
    /// Records the class the gate filed the call under (`autonomy::class_of`), so a session call
    /// on a cloud instance is filed under Cloud.
    pub fn held_by(mut self, class: Option<autonomy::Class>) -> Self {
        if let Some(class) = class {
            self.class = class.id().to_owned();
        }
        self
    }

    /// A new row for a call of `action` with `input` (masked here), before its outcome is known.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        at: u64,
        mono_id: &str,
        session_id: i64,
        action: &str,
        input: &Value,
        intent: &Intent,
        rule: Option<&str>,
    ) -> Self {
        let verb = autonomy::verb(action, input, super::browser::copy::Lang::En);
        let what = if action == "terminals.send" {
            // What was typed may be a password at a prompt, which no pattern recognises.
            let typed = input["text"].as_str().map_or(0, |t| t.chars().count());
            format!("{verb} ({typed} characters, not kept)")
        } else {
            match autonomy::details(action, input) {
                Some(details) => format!("{verb}: {details}"),
                None => verb,
            }
        };
        Self {
            seq: 0,
            at,
            mono_id: mono_id.to_owned(),
            session_id,
            action: action.to_owned(),
            class: class_of(action).to_owned(),
            level: Level::Act,
            outcome: Outcome::Waiting,
            approver: None,
            approved_at: None,
            what: clip(&what, WHAT_MAX),
            why: intent.why.as_deref().map(|t| clip(t, NOTE_MAX)),
            based_on: intent.based_on.as_deref().map(|t| clip(t, NOTE_MAX)),
            task: intent.task.as_deref().map(|t| clip(t, NOTE_MAX)),
            rule: rule.map(str::to_owned),
            card: None,
            result: None,
        }
    }

    /// The same row with an outcome, stamped `at`.
    pub fn with(mut self, at: u64, outcome: Outcome) -> Self {
        self.at = at;
        self.outcome = outcome;
        self
    }

    /// The same row, refused with `reason` (an app string, clipped and masked like any text).
    pub fn refused(self, at: u64, reason: &str) -> Self {
        let mut entry = self.with(at, Outcome::Refused);
        entry.result = Some(clip(reason, RESULT_MAX)).filter(|t| !t.is_empty());
        entry
    }

    /// Records the result of a run: done or failed, with a short masked summary.
    pub fn finished(self, at: u64, result: &Result<Value, String>) -> Self {
        let (outcome, text) = match result {
            Ok(value) => (
                Outcome::Done,
                serde_json::to_string(value).unwrap_or_default(),
            ),
            Err(error) => (Outcome::Failed, error.clone()),
        };
        let mut entry = self.with(at, outcome);
        entry.result = Some(clip(&text, RESULT_MAX)).filter(|t| !t.is_empty());
        entry
    }

    /// The row as a device and the desktop panel read it.
    pub fn to_json(&self) -> Value {
        let mut value = serde_json::to_value(self).unwrap_or(Value::Null);
        value["outcomeLabel"] = json!(self.outcome.label());
        value["levelLabel"] = json!(self.level.label());
        value["classLabel"] = json!(class_label(&self.class));
        if let Some(approver) = self.approver {
            value["approverLabel"] = json!(approver.label());
        }
        if let Some(rule) = self.rule.as_deref().and_then(autonomy::rule_by_id) {
            value["ruleTitle"] = json!(rule.title);
        }
        value
    }
}

/// The rows a reader shows after the newest page was read again: `newest` replaces what it
/// covers and the older rows already loaded stay. When more rows arrived than one page holds
/// (`old` ends above `newest`'s oldest row would leave a gap), the gap is not guessed at and only
/// `newest` is kept.
pub fn merge_newest(old: Vec<Entry>, newest: Vec<Entry>) -> Vec<Entry> {
    let (Some(oldest_new), Some(top_old)) =
        (newest.last().map(|e| e.seq), old.first().map(|e| e.seq))
    else {
        return newest;
    };
    if top_old < oldest_new {
        return newest;
    }
    let mut merged = newest;
    merged.extend(old.into_iter().filter(|e| e.seq < oldest_new));
    merged
}

/// The label of a recorded class id.
pub fn class_label(id: &str) -> &'static str {
    match id {
        "own" => "Its own notes",
        "none" => "Undeclared",
        other => autonomy::Class::from_id(other).map_or("Other", autonomy::Class::label),
    }
}

/// What a reader asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub class: Option<String>,
    pub outcome: Option<Outcome>,
    /// Only rows older than this sequence number (the next page).
    pub before: Option<i64>,
    pub limit: usize,
}

impl Filter {
    /// Reads `{class?, outcome?, before?, limit?}`; unknown values are refused.
    pub fn from_params(params: &Value) -> Result<Self, String> {
        let class = match params.get("class").and_then(Value::as_str) {
            None => None,
            Some(id) if matches!(id, "own" | "none") || autonomy::Class::from_id(id).is_some() => {
                Some(id.to_owned())
            }
            Some(_) => return Err("Unknown class".into()),
        };
        let outcome = match params.get("outcome").and_then(Value::as_str) {
            None => None,
            Some(id) => Some(Outcome::from_id(id).ok_or("Unknown outcome")?),
        };
        let before = match params.get("before") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                value
                    .as_i64()
                    .filter(|n| *n > 0)
                    .ok_or("before must be a row number")?,
            ),
        };
        let limit = match params.get("limit") {
            None | Some(Value::Null) => PAGE_DEFAULT,
            Some(value) => value
                .as_u64()
                .filter(|n| *n > 0)
                .ok_or("limit must be a positive number")? as usize,
        }
        .min(PAGE_MAX);
        Ok(Self {
            class,
            outcome,
            before,
            limit,
        })
    }
}

/// The reply of a read: the rows, newest first, and the filters a reader may pick.
pub fn page_json(entries: &[Entry], limit: usize) -> Value {
    json!({
        "entries": entries.iter().map(Entry::to_json).collect::<Vec<_>>(),
        "more": entries.len() >= limit,
        "classes": autonomy::Class::ALL.iter().map(|c| json!({"id": c.id(), "label": c.label()}))
            .chain(std::iter::once(json!({"id": "own", "label": class_label("own")})))
            .collect::<Vec<_>>(),
        "outcomes": Outcome::ALL.iter().map(|o| json!({"id": o.id(), "label": o.label()})).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests;
