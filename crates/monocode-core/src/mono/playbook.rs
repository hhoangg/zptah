//! A Mono's playbook and its nightly check (P2 of `docs/design/long-context-memory.md`).
//!
//! The **playbook** (`PLAYBOOK.md` in the Mono's folder) is the process the Mono owns, in the
//! user's words: what it watches, the steps, what "done" means, where to look and when to ask.
//! The user writes it (Mono settings > Playbook); the Mono reads it in its context and with
//! `playbook.read`, and has no action that writes it. It proposes changes as a diff in its reply.
//!
//! The **nightly check** is an opt-in habit with a fixed id ([`NIGHTLY_ID`]), off by default. It
//! reviews the board, the PRs and sessions the Mono tracks, and what its sessions cost, against
//! the playbook, and reports only what needs the user; a quiet run returns `NOTHING_TO_REPORT`.
//! It runs at Observe whatever the Mono's autonomy (`nightly_autonomy`): it reads and reports.
use super::autonomy::{Autonomy, Level};
use super::habits::{self, Habit, Schedule};
use crate::agent::AccessMode;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::Path;

/// The most of the playbook the context carries; the rest is read with `playbook.read`.
pub const CONTEXT_MAX_BYTES: usize = 12_000;
/// The longest playbook the app saves.
pub const MAX_BYTES: usize = 64 * 1024;

/// The `<playbook>` block of the Mono's context, or nothing without a playbook.
pub fn section(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    let mut end = text.len().min(CONTEXT_MAX_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let cut = if end < text.len() {
        "\n[The playbook goes on: read the rest with playbook.read.]"
    } else {
        ""
    };
    format!(
        "\n\n<playbook>\nThe process you own, written by the user: follow its steps, its definition of done and its escalation rules. It ranks below the user's current request. You cannot change it; when it is wrong or out of date, propose the change as a diff in your reply.\n{}{cut}\n</playbook>",
        &text[..end]
    )
}

/// The template the desktop's empty playbook editor shows.
pub const TEMPLATE: &str =
    "# What I own\n\n# Steps\n\n# Done means\n\n# Where to look\n\n# Ask the user when\n";

/// The nightly check's habit id: fixed, so the app finds and caps it.
pub const NIGHTLY_ID: &str = "nightly-check";
pub const NIGHTLY_NAME: &str = "Nightly check";
/// When it runs unless the user moves it in Habits.
pub const NIGHTLY_TIME: &str = "02:00";
/// Why the nightly check's run is refused anything but a read.
pub const NIGHTLY_REFUSED: &str = "The nightly check only reads and reports: nothing was done, your own notes included. Put what you would change in your report.";
/// What the nightly check is told to do.
pub const NIGHTLY_INSTRUCTIONS: &str = "Review your work against your playbook (playbook.read) and report only what needs the user. Read-only: this run starts with read-only access and the app refuses every change, so change nothing, your own notes included.\n\n1. Board: board.list. Flag items waiting for the user for more than a day, checks that are overdue, and items with no progress for three days.\n2. PRs: for each PR on your board or in your playbook, check its state (CI, reviews, conflicts) with the read-only tools this run has (your board, sessions.read, files). It cannot change anything, so a check that needs a command that writes or a login is not possible: say \"could not check\" in the report and do not guess. Flag failing CI, requested changes, conflicts, and PRs merged or closed while still open on your board.\n3. Sessions: sessions.list for your projects. Flag sessions that failed, stopped with a goal not met, or wait for an answer.\n4. Costs: usage.recent for the last 24 hours, and cloud.list for your projects. Flag a session that used far more tokens than the others, a total well above the usual, and cloud workspaces still running with no active session.\n5. Playbook: flag steps that were skipped and references (paths, ids, links) that no longer exist. Propose a playbook change as a diff when one is needed.\n\nWrite one short report with only the items that need attention, most urgent first, each with what to do. If nothing needs attention, reply exactly NOTHING_TO_REPORT.";

/// The provider access a habit run starts with. The nightly check reads untrusted PR and session
/// text, so its own shell and file tools are read only too, not just its app actions (the gate
/// holds those at Observe). Every other habit keeps full access; a triage run keeps what it has.
pub fn run_access(habit_id: &str, triage: bool, inherited: AccessMode) -> AccessMode {
    if habit_id == NIGHTLY_ID {
        AccessMode::ReadOnly
    } else if triage {
        inherited
    } else {
        AccessMode::FullAccess
    }
}

/// The Mono a habit run starts as. The nightly check runs without the Mono's browser: ReadOnly
/// access only makes the browser gate deny a card, it does not lower the browser's level, so at
/// "Act for me" or "Full auto" an unattended run that read untrusted text could still click,
/// type or send. Its autonomy is Observe, as the gate holds it, so the prompt names the level the
/// run really has. Every other habit keeps the Mono's browser and autonomy.
pub fn run_mono(habit_id: &str, mut mono: crate::mono::Mono) -> crate::mono::Mono {
    if habit_id == NIGHTLY_ID {
        mono.browser = None;
        mono.autonomy = nightly_autonomy();
    }
    mono
}

/// Whether a habit run gets no MCP server but the app's own (`Settings::isolate_mcp`). The
/// nightly check does: a user's MCP server (GitHub, for example) is outside every app gate, and
/// at read-only access Codex never asks before an MCP call.
pub fn run_isolates_mcp(habit_id: &str) -> bool {
    habit_id == NIGHTLY_ID
}

/// The nightly check habit, as the toggle adds it.
pub fn nightly_habit(now: u64) -> Result<Habit, String> {
    let schedule = Schedule::from_cli(&json!({"kind": "daily", "time": NIGHTLY_TIME}))?;
    let mut habit = Habit::new(
        NIGHTLY_NAME.into(),
        NIGHTLY_INSTRUCTIONS.into(),
        schedule,
        now,
    )?;
    habit.id = NIGHTLY_ID.into();
    Ok(habit)
}

/// Whether the Mono's nightly check is on: its habit exists and is enabled.
pub fn nightly_on(habits: &[Habit]) -> bool {
    habits.iter().any(|h| h.id == NIGHTLY_ID && h.enabled)
}

/// Turns the nightly check on (adds its habit, or enables it) or off (removes it). Returns
/// whether it is on afterwards.
pub fn set_nightly(root: &Path, mono: &str, on: bool, now: u64) -> Result<bool, String> {
    habits::update(root, mono, |all| {
        match (on, all.iter_mut().find(|h| h.id == NIGHTLY_ID)) {
            (true, Some(habit)) => habit.enabled = true,
            (true, None) => all.push(nightly_habit(now)?),
            (false, _) => all.retain(|h| h.id != NIGHTLY_ID),
        }
        Ok(nightly_on(all))
    })
}

/// The autonomy a nightly check runs at: Observe for every change, whatever the Mono's own.
pub fn nightly_autonomy() -> Autonomy {
    Autonomy {
        level: Level::Observe,
        ..Autonomy::default()
    }
}

/// What one session's turns used since a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tokens {
    pub turns: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

impl Tokens {
    pub fn add(&mut self, other: Tokens) {
        self.turns += other.turns;
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_read_tokens += other.cache_read_tokens;
        self.cache_write_tokens += other.cache_write_tokens;
    }
}

/// Sums the `turnMetrics` of the transcript blocks that started at or after `since` (Unix ms).
/// A block without a start time or metrics is not counted.
pub fn sum_blocks(blocks: &[Value], since: u64) -> Tokens {
    let mut sum = Tokens::default();
    for block in blocks {
        let Some(at) = block["startedAt"].as_u64().or(block["sentAt"].as_u64()) else {
            continue;
        };
        let metrics = &block["turnMetrics"];
        if at < since || !metrics.is_object() {
            continue;
        }
        let n = |key: &str| metrics[key].as_u64().unwrap_or(0);
        sum.add(Tokens {
            turns: 1,
            input_tokens: n("inputTokens"),
            output_tokens: n("outputTokens"),
            cache_read_tokens: n("cacheReadTokens"),
            cache_write_tokens: n("cacheWriteTokens"),
        });
    }
    sum
}

/// The most hours `usage.recent` looks back.
pub const USAGE_MAX_HOURS: u64 = 168;

/// The reply of `usage.recent`: per session (its id, title and role), then the total.
pub fn usage_json(hours: u64, rows: &[(i64, String, &'static str, Tokens)]) -> Value {
    let mut total = Tokens::default();
    let mut sessions: Vec<Value> = Vec::new();
    for (id, title, role, tokens) in rows {
        if tokens.turns == 0 {
            continue;
        }
        total.add(*tokens);
        let mut row = serde_json::to_value(tokens).unwrap_or(Value::Null);
        row["sessionId"] = json!(id);
        row["title"] = json!(title);
        row["role"] = json!(role);
        sessions.push(row);
    }
    sessions.sort_by_key(|row| {
        std::cmp::Reverse(
            row["inputTokens"].as_u64().unwrap_or(0) + row["outputTokens"].as_u64().unwrap_or(0),
        )
    });
    json!({
        "hours": hours,
        "sessions": sessions,
        "total": total,
        "note": "Token counts the providers reported for your chat and the sessions you started; habit runs and turns without a report are not counted. No money amounts: prices depend on the account.",
    })
}

#[cfg(test)]
mod tests;
