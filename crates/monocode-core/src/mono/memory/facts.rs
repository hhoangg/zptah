//! The fact format of a memory line:
//! `- DAY · MARK fact · why … · how … · type … · source … · until DAY`.
//!
//! MARK is `✔` (the user confirmed it), `?` (unverified, the default for what a Mono
//! writes) or `⚠` (disputed). Older lines (`- DAY · fact[ · until DAY]`) and free text
//! still parse and are left as written; they read as unmarked. How often a fact was
//! recalled is kept apart from the text, in [`USES_FILE`], so counting a use never
//! changes the memory the Mono sees or the hash the user's editor holds.
use super::{files, redact};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, path::Path};

pub const USES_FILE: &str = files::MEMORY_USES_FILE;
/// A fact no one confirmed and no recall used for this long is proposed for cleanup.
pub const UNUSED_AFTER_DAYS: i64 = 90;
pub const MAX_FACT: usize = 1000;
pub const MAX_FIELD: usize = 500;
/// Keys kept in [`USES_FILE`]; the least recently used go first.
const MAX_USES: usize = 2000;
pub const KINDS: [&str; 3] = ["gotcha", "decision", "convention"];
/// Trailing metadata the app writes after a struck or archived line.
/// Written after an archive stamp when the line came from a topic note.
const FROM_TOPIC: &str = "from topic ";
const STAMPS: [&str; 4] = ["superseded ", "moved ", "removed ", "archived "];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Confirmed,
    Unverified,
    Disputed,
}

impl Confidence {
    pub fn mark(self) -> &'static str {
        match self {
            Self::Confirmed => "✔",
            Self::Unverified => "?",
            Self::Disputed => "⚠",
        }
    }
    fn from_mark(mark: &str) -> Option<Self> {
        match mark {
            "✔" => Some(Self::Confirmed),
            "?" => Some(Self::Unverified),
            "⚠" => Some(Self::Disputed),
            _ => None,
        }
    }
    /// What a Mono may write. Only the user confirms, in the Memory page.
    pub fn from_input(value: &str) -> Result<Self, String> {
        match value.trim() {
            "?" | "unverified" => Ok(Self::Unverified),
            "⚠" | "disputed" => Ok(Self::Disputed),
            "✔" | "confirmed" => Err(
                "Only the user confirms a fact (✔) in the Memory page; save it as unverified"
                    .into(),
            ),
            _ => Err("confidence must be \"unverified\" or \"disputed\"".into()),
        }
    }
    /// Recall order: confirmed, then unverified or unmarked, then disputed.
    pub fn rank(confidence: Option<Self>) -> u8 {
        match confidence {
            Some(Self::Confirmed) => 0,
            None | Some(Self::Unverified) => 1,
            Some(Self::Disputed) => 2,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Fact {
    pub date: Option<String>,
    pub confidence: Option<Confidence>,
    pub text: String,
    pub why: Option<String>,
    pub how: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub source: Option<String>,
    pub until: Option<String>,
    /// A superseded line (`~~…~~`), kept for history.
    pub struck: bool,
}

fn is_day(value: &str) -> bool {
    value.len() == 10 && NaiveDate::parse_from_str(value, "%Y-%m-%d").is_ok()
}

/// Reads any memory line. Text that is not a known field stays part of the fact, so an
/// older fact containing ` · ` reads back whole.
pub fn parse(line: &str) -> Fact {
    let mut rest = line.trim();
    rest = rest.strip_prefix("- ").unwrap_or(rest);
    let mut fact = Fact::default();
    if let Some(inner) = rest.strip_prefix("~~") {
        fact.struck = true;
        rest = inner
            .split_once("~~")
            .map(|(body, _)| body)
            .unwrap_or(inner);
    }
    if let Some((day, after)) = rest.split_once(" · ").filter(|(day, _)| is_day(day)) {
        fact.date = Some(day.into());
        rest = after;
    }
    let mut segments = rest.split(" · ");
    let first = segments.next().unwrap_or_default();
    let first = match first.split_once(' ') {
        Some((mark, text)) if Confidence::from_mark(mark).is_some() => {
            fact.confidence = Confidence::from_mark(mark);
            text
        }
        _ => first,
    };
    let mut text = first.to_string();
    for segment in segments {
        let field = |key: &str| segment.strip_prefix(key).map(str::to_owned);
        if let Some(value) = field("why ") {
            fact.why = Some(value);
        } else if let Some(value) = field("how ") {
            fact.how = Some(value);
        } else if let Some(value) = field("type ").filter(|v| KINDS.contains(&v.as_str())) {
            fact.kind = Some(value);
        } else if let Some(value) = field("source ") {
            fact.source = Some(value);
        } else if let Some(value) = field("until ").filter(|v| is_day(v)) {
            fact.until = Some(value);
        } else if STAMPS
            .iter()
            .any(|stamp| segment.strip_prefix(stamp).is_some_and(is_day))
            || segment.starts_with(FROM_TOPIC)
        {
        } else {
            text.push_str(" · ");
            text.push_str(segment);
        }
    }
    fact.text = text.replace("~~", "").trim().into();
    fact
}

/// The line for a fact; [`parse`] reads it back unchanged.
pub fn render(fact: &Fact) -> String {
    let mut line = String::from("- ");
    if let Some(day) = &fact.date {
        line.push_str(day);
        line.push_str(" · ");
    }
    if let Some(confidence) = fact.confidence {
        line.push_str(confidence.mark());
        line.push(' ');
    }
    line.push_str(&fact.text);
    for (key, value) in [
        ("why", &fact.why),
        ("how", &fact.how),
        ("type", &fact.kind),
        ("source", &fact.source),
        ("until", &fact.until),
    ] {
        if let Some(value) = value {
            line.push_str(&format!(" · {key} {value}"));
        }
    }
    line
}

/// One line of text, secrets masked, that cannot be read as a separator, a strike or a mark.
pub fn clean(value: &str, max: usize, what: &str) -> Result<String, String> {
    let text = redact(value)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(" · ", " - ")
        .replace("~~", "~");
    let text = match text.split_once(' ') {
        Some((mark, rest)) if Confidence::from_mark(mark).is_some() => rest.to_string(),
        _ if Confidence::from_mark(&text).is_some() => String::new(),
        _ => text,
    };
    if text.is_empty() || text.chars().count() > max {
        return Err(format!("{what} must contain 1–{max} characters"));
    }
    Ok(text)
}

fn optional(input: &Value, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) if value.trim().is_empty() => Ok(None),
        Some(Value::String(value)) => clean(value, MAX_FIELD, key).map(Some),
        Some(_) => Err(format!("{key} must be text")),
    }
}

/// The entry a Mono writes with memory.add or memory.replace: unverified unless it says
/// the fact is disputed.
pub fn from_input(input: &Value, day: &str) -> Result<String, String> {
    let text = input
        .get("fact")
        .and_then(Value::as_str)
        .ok_or("Provide fact")?;
    let kind = optional(input, "type")?;
    if kind.as_deref().is_some_and(|k| !KINDS.contains(&k)) {
        return Err("type must be gotcha, decision or convention".into());
    }
    let until = input
        .get("until")
        .map(|value| {
            value
                .as_str()
                .filter(|d| is_day(d))
                .map(str::to_owned)
                .ok_or("until must be a date like 2026-10-31")
        })
        .transpose()?;
    let confidence = input
        .get("confidence")
        .map(|value| Confidence::from_input(value.as_str().unwrap_or_default()))
        .transpose()?
        .unwrap_or(Confidence::Unverified);
    Ok(render(&Fact {
        date: Some(day.into()),
        confidence: Some(confidence),
        text: clean(text, MAX_FACT, "A memory fact")?,
        why: optional(input, "why")?,
        how: optional(input, "how")?,
        kind,
        source: optional(input, "source")?,
        until,
        struck: false,
    }))
}

/// A fact the user typed in the Memory page: confirmed.
pub fn user_entry(text: &str, day: &str) -> Result<String, String> {
    Ok(render(&Fact {
        date: Some(day.into()),
        confidence: Some(Confidence::Confirmed),
        text: clean(text, MAX_FACT, "A memory fact")?,
        ..Fact::default()
    }))
}

/// The user rewrote a fact: its why, how, type, source and until stay, and it is confirmed.
pub fn user_edit(original: &str, text: &str, day: &str) -> Result<String, String> {
    let old = parse(original);
    if old.struck {
        return Err("A superseded fact cannot be edited".into());
    }
    Ok(render(&Fact {
        date: Some(day.into()),
        confidence: Some(Confidence::Confirmed),
        text: clean(text, MAX_FACT, "A memory fact")?,
        ..old
    }))
}

/// Sets the mark of the one live line equal to `line`; the date stays.
pub fn set_confidence(text: &str, line: &str, confidence: Confidence) -> Result<String, String> {
    let mut found = None;
    for (index, row) in text.lines().enumerate() {
        if row == line {
            if found.is_some() {
                return Err("Memory changed; reload before editing this fact".into());
            }
            found = Some(index);
        }
    }
    let index = found.ok_or("Memory changed; reload before editing this fact")?;
    let mut fact = parse(line);
    if fact.struck {
        return Err("A superseded fact cannot be confirmed".into());
    }
    fact.confidence = Some(confidence);
    let rows: Vec<String> = text
        .lines()
        .enumerate()
        .map(|(i, row)| {
            if i == index {
                render(&fact)
            } else {
                row.into()
            }
        })
        .collect();
    Ok(rows.join("\n") + "\n")
}

/// Same fact, whatever its mark, fields or date.
pub fn key(line: &str) -> String {
    let text = parse(line).text.to_lowercase();
    files::content_hash(&text.split_whitespace().collect::<Vec<_>>().join(" "))[..16].into()
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Use {
    pub count: u32,
    /// The day of the last recall.
    pub last: String,
}

pub type Uses = BTreeMap<String, Use>;

/// The entry of [`USES_FILE`] that records the day recall counting began (in `last`). It is
/// not a fact key (those are 16 hex digits). Before that day nobody knows whether a fact was
/// recalled, so a fact is never called unused for time that came before it.
pub const TRACKING_SINCE: &str = "since";

/// The day counting began, `today` when it has not begun.
pub fn tracking_since<'a>(uses: &'a Uses, today: &'a str) -> &'a str {
    uses.get(TRACKING_SINCE)
        .map(|u| u.last.as_str())
        .filter(|day| !day.is_empty())
        .unwrap_or(today)
}

/// Loads the uses and records today as the day counting began when nothing has yet, so the
/// 90 days of "not recalled" run from here for facts written before counting existed.
pub fn track(root: &Path, id: &str, today: &str) -> Uses {
    let mut uses = load_uses(root, id);
    if !uses.contains_key(TRACKING_SINCE) {
        // Best effort: counting a recall writes the same entry.
        let _ = count_uses(root, id, &[], today);
        uses = load_uses(root, id);
        uses.entry(TRACKING_SINCE.into()).or_insert_with(|| Use {
            count: 0,
            last: today.into(),
        });
    }
    uses
}

pub fn load_uses(root: &Path, id: &str) -> Uses {
    files::read(root, id, None, USES_FILE)
        .ok()
        .and_then(|file| file.text)
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// Counts one recall of each line. Returns the counts after the change.
pub fn count_uses(root: &Path, id: &str, lines: &[&str], day: &str) -> Result<Uses, String> {
    let mut keys: Vec<String> = lines.iter().map(|line| key(line)).collect();
    keys.sort();
    keys.dedup();
    for _ in 0..5 {
        let file = files::read(root, id, None, USES_FILE)?;
        let mut uses: Uses = file
            .text
            .as_deref()
            .and_then(|text| serde_json::from_str(text).ok())
            .unwrap_or_default();
        uses.entry(TRACKING_SINCE.into()).or_insert_with(|| Use {
            count: 0,
            last: day.into(),
        });
        for key in &keys {
            let entry = uses.entry(key.clone()).or_default();
            entry.count = entry.count.saturating_add(1);
            entry.last = day.into();
        }
        while uses.len() > MAX_USES {
            let Some(oldest) = uses
                .iter()
                .filter(|(key, _)| !keys.contains(key) && *key != TRACKING_SINCE)
                .min_by(|a, b| a.1.last.cmp(&b.1.last))
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            uses.remove(&oldest);
        }
        let json = serde_json::to_string_pretty(&uses).map_err(|e| e.to_string())?;
        match files::save(root, id, None, USES_FILE, &json, Some(&file.hash)) {
            Ok(_) => return Ok(uses),
            Err(e) if e == files::CONFLICT => continue,
            Err(e) => return Err(e),
        }
    }
    Err("Memory uses kept changing; try again".into())
}

pub fn uses_of(uses: &Uses, line: &str) -> u32 {
    uses.get(&key(line)).map(|u| u.count).unwrap_or(0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reason {
    /// Struck out by memory.replace, still in the file.
    Superseded,
    /// Its `until` day has passed.
    Expired,
    /// Marked ⚠.
    Disputed,
    /// Not confirmed, older than [`UNUSED_AFTER_DAYS`] and not recalled in that time.
    Unused,
}

impl Reason {
    pub fn label(self) -> &'static str {
        match self {
            Self::Superseded => "Replaced by a newer fact",
            Self::Expired => "Past its until date",
            Self::Disputed => "Marked disputed",
            Self::Unused => "Unconfirmed and not recalled for 90 days",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub file: String,
    pub line: String,
    pub fact: String,
    pub reason: Reason,
    pub uses: u32,
}

fn days_between(from: &str, to: &str) -> Option<i64> {
    let from = NaiveDate::parse_from_str(from, "%Y-%m-%d").ok()?;
    let to = NaiveDate::parse_from_str(to, "%Y-%m-%d").ok()?;
    Some((to - from).num_days())
}

/// The lines of one memory file to propose for cleanup. Nothing is removed here: the
/// user archives what they agree with in the Memory page.
pub fn candidates(file: &str, text: &str, uses: &Uses, today: &str) -> Vec<Candidate> {
    let since = tracking_since(uses, today);
    text.lines()
        .filter(|line| line.trim_start().starts_with("- "))
        .filter_map(|line| {
            let fact = parse(line);
            let used = uses.get(&key(line));
            let reason = if fact.struck {
                Reason::Superseded
            } else if fact.until.as_deref().is_some_and(|day| day < today) {
                Reason::Expired
            } else if fact.confidence == Some(Confidence::Disputed) {
                Reason::Disputed
            } else if fact.confidence != Some(Confidence::Confirmed)
                && fact
                    .date
                    .as_deref()
                    // Time before counting began does not count as "not recalled".
                    .map(|day| day.max(since))
                    .and_then(|day| days_between(day, today))
                    .is_some_and(|age| age >= UNUSED_AFTER_DAYS)
                && used
                    .and_then(|u| days_between(&u.last, today))
                    .is_none_or(|unused| unused >= UNUSED_AFTER_DAYS)
            {
                Reason::Unused
            } else {
                return None;
            };
            Some(Candidate {
                file: file.into(),
                line: line.into(),
                fact: fact.text,
                reason,
                uses: used.map(|u| u.count).unwrap_or(0),
            })
        })
        .collect()
}
