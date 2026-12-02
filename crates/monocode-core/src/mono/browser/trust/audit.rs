//! The decision audit log (spec 8.5): one row per gate decision, with the columns the extension
//! backend adds, and the retention rule (90 days or 20,000 rows per Mono).
//!
//! Typed values are never stored: a row keeps the field kind and the length only
//! ([`typed_summary`]).

use super::super::{MonoBrowserStore, UNAVAILABLE};
use rusqlite::{params, Connection};

/// Rows older than this are deleted (90 days).
pub const AUDIT_MAX_AGE_MS: u64 = 90 * 24 * 60 * 60 * 1000;
/// Rows kept per Mono, newest first.
pub const AUDIT_MAX_ROWS: i64 = 20_000;

/// The columns spec 8.5 adds to `mono_browser_audit`. All nullable.
const NEW_COLUMNS: [(&str, &str); 11] = [
    ("tab_id", "INTEGER"),
    ("tab_owner", "TEXT"),
    ("tier", "TEXT"),
    ("categories", "TEXT"),
    ("decision", "TEXT"),
    ("reason", "TEXT"),
    ("approval_id", "TEXT"),
    ("screenshot", "TEXT"),
    ("actor", "TEXT"),
    ("input", "TEXT"),
    ("profile", "TEXT"),
];

/// Adds the spec 8.5 columns to an existing audit table. Idempotent.
pub(crate) fn migrate_audit_columns(conn: &Connection) -> rusqlite::Result<()> {
    let mut have = std::collections::HashSet::new();
    {
        let mut query = conn.prepare("PRAGMA table_info(mono_browser_audit)")?;
        let names = query.query_map([], |row| row.get::<_, String>(1))?;
        for name in names.flatten() {
            have.insert(name);
        }
    }
    if have.is_empty() {
        return Ok(());
    }
    // Retention scans by age.
    conn.execute(
        "CREATE INDEX IF NOT EXISTS mono_browser_audit_mono_ts ON mono_browser_audit(mono_id, ts)",
        [],
    )?;
    for (name, ty) in NEW_COLUMNS {
        if have.contains(name) {
            continue;
        }
        match conn.execute(
            &format!("ALTER TABLE mono_browser_audit ADD COLUMN {name} {ty}"),
            [],
        ) {
            Ok(_) => {}
            // Another process added it first.
            Err(e) if e.to_string().contains("duplicate column") => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// How the gate decided (spec 8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditDecision {
    Auto,
    /// A risky step that would have asked, approved by the Full auto level with no one asked.
    FullAuto,
    AskedAllowedOnce,
    AskedAllowedTask,
    /// The user ticked "Always allow in this session" on the card (spec 5.1).
    AskedAllowedSession,
    /// A live session grant answered the call, no card shown (tier letter `K`). Never
    /// `FullAuto`.
    SessionGrant,
    AskedDenied,
    AskedTimeout,
    Blocked,
    Invariant,
    Stopped,
}

impl AuditDecision {
    /// How an answered card is recorded: `granted` is whether "Allow in this conversation"
    /// recorded a grant.
    pub fn for_answer(answer: super::Answer, granted: bool) -> Self {
        match answer {
            super::Answer::AutoAllowed => Self::FullAuto,
            super::Answer::AllowedTask if granted => Self::AskedAllowedTask,
            super::Answer::AllowedSession => Self::AskedAllowedSession,
            super::Answer::Denied => Self::AskedDenied,
            super::Answer::Timeout => Self::AskedTimeout,
            _ => Self::AskedAllowedOnce,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::FullAuto => "full_auto",
            Self::AskedAllowedOnce => "asked_allowed_once",
            Self::AskedAllowedTask => "asked_allowed_task",
            Self::AskedAllowedSession => "asked_allowed_session",
            Self::SessionGrant => "session_grant",
            Self::AskedDenied => "asked_denied",
            Self::AskedTimeout => "asked_timeout",
            Self::Blocked => "blocked",
            Self::Invariant => "invariant",
            Self::Stopped => "stopped",
        }
    }
}

/// One audit row of the extension backend. `url` is origin plus path (`gate::audit_url`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionAudit {
    pub ts_ms: u64,
    pub session_id: i64,
    pub tool: String,
    pub url: String,
    pub summary: String,
    pub tab_id: Option<i64>,
    pub tab_owner: Option<String>,
    /// `R`, `A` or `K`.
    pub tier: String,
    /// Category ids, comma separated in the table.
    pub categories: Vec<String>,
    pub decision: AuditDecision,
    pub reason: String,
    pub approval_id: Option<String>,
    pub screenshot: Option<String>,
    /// `mono`, `auto_consent` or `user_stop` (rows of the recipe era may say `recipe`).
    pub actor: String,
    /// How the action was made (rows of the extension era say `content` or `debugger`).
    pub input: Option<String>,
    pub profile: Option<String>,
    /// For a pointer action: the element the point hit and the point in CSS px, for example
    /// `link "Pricing" at (412, 318)`. Kept as a suffix of the stored `summary` (see
    /// [`DecisionAudit::stored_summary`]): the table has no column for it and this change adds no
    /// migration.
    pub resolved: Option<String>,
    /// The tool or command word of the call (`mouse`, `drag`, an unknown command), when it is
    /// worth recording apart from `tool`. Stored like `resolved`.
    pub command: Option<String>,
    /// The class of `command` (`pointer`, `unknown`, ...).
    pub command_class: Option<String>,
}

/// The marker of the `resolved` suffix of a stored summary.
const RESOLVED_MARK: &str = " [resolved: ";
/// The marker of the `command` suffix of a stored summary.
const COMMAND_MARK: &str = " [command: ";
const SUFFIX_MAX: usize = 240;
const SUMMARY_MAX: usize = 1200;

/// Text safe to put between the markers: no brackets or line breaks, clipped.
fn suffix_text(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| match c {
            '[' => '(',
            ']' => ')',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    flat.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(SUFFIX_MAX)
        .collect()
}

/// A stored summary split back into its parts (the Activity view).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSummary {
    pub body: String,
    pub resolved: Option<String>,
    /// `class/command` as written by [`DecisionAudit::stored_summary`].
    pub command: Option<String>,
}

impl StoredSummary {
    /// Reads a stored summary. A row written before the suffix existed has neither part.
    pub fn parse(stored: &str) -> Self {
        let mut body = stored;
        let mut command = None;
        let mut resolved = None;
        if let Some(rest) = body.strip_suffix(']') {
            if let Some(at) = rest.rfind(COMMAND_MARK) {
                command = Some(rest[at + COMMAND_MARK.len()..].to_owned());
                body = &rest[..at];
            }
        }
        if let Some(rest) = body.strip_suffix(']') {
            if let Some(at) = rest.rfind(RESOLVED_MARK) {
                resolved = Some(rest[at + RESOLVED_MARK.len()..].to_owned());
                body = &rest[..at];
            }
        }
        Self {
            body: body.to_owned(),
            resolved,
            command,
        }
    }
}

impl DecisionAudit {
    /// Sets `resolved` (what a pointer action hit, and the point in CSS px).
    pub fn with_resolved(mut self, resolved: impl Into<String>) -> Self {
        self.resolved = Some(resolved.into());
        self
    }

    /// Sets `command` and its class.
    pub fn with_command(mut self, command: impl Into<String>, class: impl Into<String>) -> Self {
        self.command = Some(command.into());
        self.command_class = Some(class.into());
        self
    }

    /// The summary as the table keeps it: the free text (cut first, never the suffix) followed by
    /// ` [resolved: ...]` and ` [command: class/word]` when set. [`StoredSummary::parse`] reads it.
    pub fn stored_summary(&self) -> String {
        let mut suffix = String::new();
        if let Some(resolved) = self.resolved.as_deref().map(suffix_text) {
            suffix.push_str(&format!("{RESOLVED_MARK}{resolved}]"));
        }
        if let Some(command) = self.command.as_deref().map(suffix_text) {
            let class = self
                .command_class
                .as_deref()
                .map(suffix_text)
                .filter(|c| !c.is_empty());
            match class {
                Some(class) => suffix.push_str(&format!("{COMMAND_MARK}{class}/{command}]")),
                None => suffix.push_str(&format!("{COMMAND_MARK}{command}]")),
            }
        }
        let room = SUMMARY_MAX.saturating_sub(suffix.chars().count());
        let mut out: String = self.summary.chars().take(room).collect();
        out.push_str(&suffix);
        out
    }
}

/// "typed 14 chars into Email": the only record of a typed value.
pub fn typed_summary(field_label: &str, value: &str) -> String {
    let label: String = field_label.trim().chars().take(60).collect();
    format!("typed {} chars into {label}", value.chars().count())
}

/// Deletes the rows past retention for one Mono: older than [`AUDIT_MAX_AGE_MS`], then everything
/// beyond the newest [`AUDIT_MAX_ROWS`]. Returns the screenshot file names of the deleted rows, so
/// the caller can remove them from the output dir.
pub(crate) fn prune_audit(
    conn: &Connection,
    mono_id: &str,
    now_ms: u64,
) -> rusqlite::Result<Vec<String>> {
    prune_audit_with(conn, mono_id, now_ms, AUDIT_MAX_AGE_MS, AUDIT_MAX_ROWS)
}

pub(crate) fn prune_audit_with(
    conn: &Connection,
    mono_id: &str,
    now_ms: u64,
    max_age_ms: u64,
    max_rows: i64,
) -> rusqlite::Result<Vec<String>> {
    let cutoff = now_ms.saturating_sub(max_age_ms) as i64;
    // The id past which rows are too many: the (max_rows + 1)th newest.
    let overflow: Option<i64> = conn
        .query_row(
            "SELECT id FROM mono_browser_audit WHERE mono_id=?1 ORDER BY id DESC LIMIT 1 OFFSET ?2",
            params![mono_id, max_rows],
            |row| row.get(0),
        )
        .ok();
    let overflow = overflow.unwrap_or(0);
    let mut shots = Vec::new();
    {
        let mut query = conn.prepare(
            "SELECT screenshot FROM mono_browser_audit
             WHERE mono_id=?1 AND (ts<?2 OR id<=?3) AND screenshot IS NOT NULL",
        )?;
        let rows = query.query_map(params![mono_id, cutoff, overflow], |row| {
            row.get::<_, String>(0)
        })?;
        shots.extend(rows.flatten());
    }
    conn.execute(
        "DELETE FROM mono_browser_audit WHERE mono_id=?1 AND (ts<?2 OR id<=?3)",
        params![mono_id, cutoff, overflow],
    )?;
    Ok(shots)
}

/// A decision row read back (the Activity view and the tests).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecisionRow {
    pub ts_ms: u64,
    pub tool: String,
    pub tier: Option<String>,
    pub categories: Vec<String>,
    pub decision: Option<String>,
    pub reason: Option<String>,
    pub actor: Option<String>,
}

impl MonoBrowserStore {
    /// Writes one decision row and applies retention. Returns the screenshot files of pruned rows.
    pub fn record_decision(
        &self,
        mono_id: &str,
        row: &DecisionAudit,
    ) -> Result<Vec<String>, String> {
        Self::valid_id(mono_id)?;
        let conn = self.open()?.ok_or(UNAVAILABLE)?;
        conn.execute_batch(super::super::BROWSER_TABLES)
            .map_err(|_| UNAVAILABLE)?;
        migrate_audit_columns(&conn).map_err(|_| UNAVAILABLE)?;
        conn.execute(
            "INSERT INTO mono_browser_audit(mono_id,session_id,ts,tool,url,summary,tab_id,tab_owner,tier,categories,decision,reason,approval_id,screenshot,actor,input,profile)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
            params![
                mono_id,
                row.session_id,
                row.ts_ms as i64,
                row.tool,
                row.url,
                // Long enough for the list of requests an action caused (the free text is cut
                // before it, never the list, nor the `resolved` and `command` suffix).
                row.stored_summary(),
                row.tab_id,
                row.tab_owner,
                row.tier,
                row.categories.join(","),
                row.decision.as_str(),
                row.reason.chars().take(200).collect::<String>(),
                row.approval_id,
                row.screenshot,
                row.actor,
                row.input,
                row.profile,
            ],
        )
        .map_err(|_| UNAVAILABLE)?;
        prune_audit(&conn, mono_id, row.ts_ms).map_err(|_| UNAVAILABLE.to_owned())
    }

    /// The screenshot file names that audit rows of the Mono still point to. A sweep of the output
    /// folder keeps them (the sweep ignores the database otherwise).
    pub fn audit_screenshots(&self, mono_id: &str) -> std::collections::HashSet<String> {
        let Ok(Some(conn)) = self.open() else {
            return Default::default();
        };
        if migrate_audit_columns(&conn).is_err() {
            return Default::default();
        }
        let Ok(mut query) = conn.prepare(
            "SELECT screenshot FROM mono_browser_audit WHERE mono_id=?1 AND screenshot IS NOT NULL",
        ) else {
            return Default::default();
        };
        query
            .query_map([mono_id], |row| row.get::<_, String>(0))
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }

    /// Applies retention now (the Settings view can call it when it opens).
    pub fn prune_audit(&self, mono_id: &str, now_ms: u64) -> Result<Vec<String>, String> {
        Self::valid_id(mono_id)?;
        let Some(conn) = self.open()? else {
            return Ok(Vec::new());
        };
        prune_audit(&conn, mono_id, now_ms).map_err(|_| UNAVAILABLE.to_owned())
    }

    /// The newest `limit` decision rows, newest first.
    pub fn recent_decisions(&self, mono_id: &str, limit: usize) -> Vec<DecisionRow> {
        let Ok(Some(conn)) = self.open() else {
            return Vec::new();
        };
        if migrate_audit_columns(&conn).is_err() {
            return Vec::new();
        }
        let Ok(mut query) = conn.prepare(
            "SELECT ts,tool,tier,categories,decision,reason,actor FROM mono_browser_audit WHERE mono_id=?1 ORDER BY id DESC LIMIT ?2",
        ) else {
            return Vec::new();
        };
        query
            .query_map(params![mono_id, limit as i64], |row| {
                let categories: Option<String> = row.get(3)?;
                Ok(DecisionRow {
                    ts_ms: row.get::<_, i64>(0)?.max(0) as u64,
                    tool: row.get(1)?,
                    tier: row.get(2)?,
                    categories: categories
                        .unwrap_or_default()
                        .split(',')
                        .filter(|c| !c.is_empty())
                        .map(str::to_owned)
                        .collect(),
                    decision: row.get(4)?,
                    reason: row.get(5)?,
                    actor: row.get(6)?,
                })
            })
            .map(|rows| rows.flatten().collect())
            .unwrap_or_default()
    }
}
