//! Compact thread (spec 6.1) and threads whose provider session is gone (spec 6.2).
//!
//! Both end the same way: the thread's transcript gets a `mono-card` row (kind `compacted` or
//! `continued`) holding a summary, the provider id is retired, and the next turn's intro carries
//! that summary in place of the deterministic `rotation_brief` of the whole chat. The summary
//! comes from a one-shot, text-only provider call over the app's own transcript, so it works
//! whether or not the provider still has the session.
use super::rotation_brief;
use crate::{provider::Kind, transcript::Row};
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, Arc};

/// What the summary call is asked (spec 6.1, step 2).
pub const PROMPT: &str = "Summarize this thread for yourself so you can continue it in a fresh context: goal, decisions, open items, files and sessions involved. Reply with the summary only.";
/// The card kind of a Compact: "Thread compacted".
pub const COMPACTED: &str = "compacted";
/// The card kind of a gone provider session: "Continued in a new context".
pub const CONTINUED: &str = "continued";
/// The transcript the summary call reads is clipped to this many characters, oldest first.
pub const TRANSCRIPT_BUDGET: usize = 48_000;
/// One message of that transcript is clipped to this many characters.
const MESSAGE_BUDGET: usize = 4_000;
/// What a summary is clipped to, so a runaway reply never fills the next intro.
const SUMMARY_BUDGET: usize = 12_000;

pub fn title(kind: &str) -> &'static str {
    if kind == COMPACTED {
        "Thread compacted"
    } else {
        "Continued in a new context"
    }
}

/// The text of the `mono-card` row that marks the point: `upto` is the number of rows the
/// summary covers.
pub fn card(kind: &str, summary: &str, upto: usize) -> String {
    json!({"type": kind, "title": title(kind), "summary": summary, "upto": upto}).to_string()
}

/// The latest compaction marker of a transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub summary: String,
    /// The rows from here on are not in the summary.
    pub upto: usize,
}

/// The latest marker in `rows`, if any.
pub fn last_marker(rows: &[Row]) -> Option<Marker> {
    rows.iter()
        .rev()
        .filter(|r| r.role == "mono-card")
        .find_map(|row| {
            let value: Value = serde_json::from_str(&row.text).ok()?;
            matches!(value["type"].as_str()?, COMPACTED | CONTINUED).then_some(())?;
            Some(Marker {
                summary: value["summary"].as_str()?.to_owned(),
                upto: value["upto"].as_u64()? as usize,
            })
        })
}

/// Whether `row` is a compaction marker card (see [`card`]).
pub fn is_marker(row: &Row) -> bool {
    row.role == "mono-card"
        && serde_json::from_str::<Value>(&row.text)
            .ok()
            .is_some_and(|v| matches!(v["type"].as_str(), Some(COMPACTED | CONTINUED)))
}

/// One message of the transcript: who spoke, and what.
fn messages(rows: &[Row]) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for row in rows {
        let who = match row.role.as_str() {
            "user" => "User",
            "mono-system" => "Event",
            "assistant" => "You",
            _ => continue,
        };
        match out.last_mut() {
            Some((last, text)) if !row.first && *last == who => text.push_str(&row.text),
            _ => out.push((who, row.text.clone())),
        }
    }
    out
}

fn clip(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// The saved chat as plain text for the summary call, within `budget` characters: the root post
/// (the first message) is always kept and the oldest of the others are dropped first. A summary
/// from an earlier compaction opens it, and the rows it covers are skipped.
pub fn transcript_text(rows: &[Row], budget: usize) -> String {
    let marker = last_marker(rows);
    let live = marker
        .as_ref()
        .map_or(rows, |m| &rows[m.upto.min(rows.len())..]);
    let lines: Vec<String> = messages(live)
        .into_iter()
        .map(|(who, text)| format!("{who}: {}", clip(text.trim(), MESSAGE_BUDGET)))
        .collect();
    let mut kept: Vec<&String> = Vec::new();
    let mut used = 0;
    // The root first (unless a summary stands in for it), then the newest that fit.
    let root = if marker.is_none() {
        lines.first()
    } else {
        None
    };
    if let Some(root) = root {
        used += root.chars().count();
    }
    for line in lines.iter().skip(usize::from(root.is_some())).rev() {
        let size = line.chars().count();
        if used + size > budget {
            break;
        }
        used += size;
        kept.push(line);
    }
    kept.reverse();
    let mut out = String::new();
    if let Some(marker) = &marker {
        out.push_str(&format!(
            "Summary of the earlier part:\n{}\n\n",
            marker.summary
        ));
    }
    for line in root.into_iter().chain(kept) {
        out.push_str(line);
        out.push_str("\n\n");
    }
    out.trim_end().to_owned()
}

/// What the one-shot summary call reads: the transcript, then the Compact prompt.
pub fn summary_prompt(rows: &[Row]) -> String {
    format!(
        "<thread>\n{}\n</thread>\n\n{PROMPT}",
        transcript_text(rows, TRANSCRIPT_BUDGET)
    )
}

/// The summary of `rows` from `run` (the provider call, given the prompt). When the call fails
/// or answers nothing, the deterministic `rotation_brief` stands in, so the reply never fails for
/// this reason (spec 6.2, step 3). The `bool` says whether the summary came from the provider.
pub fn summary_with(
    rows: &[Row],
    run: impl FnOnce(String) -> Result<String, String>,
) -> (String, bool) {
    match run(summary_prompt(rows)) {
        Ok(text) if !text.trim().is_empty() => (clip(text.trim(), SUMMARY_BUDGET), true),
        _ => (rotation_brief(rows), false),
    }
}

/// [`summary_with`] over the real provider: a separate, read-only, text-only conversation that
/// never resumes the thread's own provider session.
pub fn summarize(
    kind: Kind,
    cwd: &std::path::Path,
    model: Option<String>,
    account: &crate::accounts::Profile,
    rows: &[Row],
    cancel: Arc<AtomicBool>,
) -> (String, bool) {
    summary_with(rows, |prompt| {
        let binary = crate::provider::resolve(kind).ok_or_else(|| kind.unavailable_hint())?;
        crate::provider::run_text(
            crate::provider::Request {
                kind,
                binary,
                cwd: cwd.into(),
                prompt,
                provider_id: None,
                model,
                settings: crate::agent::Settings {
                    account: account.clone(),
                    ..Default::default()
                },
            },
            cancel,
        )
    })
}

/// Whether a failed turn says the provider no longer has the session it tried to resume: Claude
/// Code's own "No conversation found with session ID" or the Codex error of the app. Other
/// "not found" errors (a tool, a browser session) say nothing about the thread's session.
pub fn resume_lost(error: &str) -> bool {
    error == crate::provider::MONO_CODEX_RESUME_LOST
        || error.contains("No conversation found with session ID")
}

/// What a fresh provider session is told about the chat so far: the latest summary, then the
/// recent exchanges after it; without a summary, the usual rotation brief.
pub fn brief(rows: &[Row]) -> String {
    let Some(marker) = last_marker(rows) else {
        return rotation_brief(rows);
    };
    let after = &rows[marker.upto.min(rows.len())..];
    let head = format!(
        "Your provider context was reset while preserving the full chat. Summary of this thread so far:\n{}",
        marker.summary
    );
    if after.iter().any(Row::is_prompt) {
        format!(
            "{head}\n\nWhat happened after that summary:\n{}",
            rotation_brief(after)
        )
    } else {
        head
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(role: &str, text: &str) -> Row {
        Row {
            role: role.into(),
            text: text.into(),
            first: true,
            sent_at: None,
        }
    }

    fn chat(n: usize) -> Vec<Row> {
        (0..n)
            .flat_map(|i| {
                [
                    row("user", &format!("question {i}")),
                    row("assistant", &format!("answer {i}")),
                ]
            })
            .collect()
    }

    #[test]
    fn the_card_round_trips_and_the_latest_marker_wins() {
        let mut rows = chat(2);
        rows.push(row("mono-card", &card(COMPACTED, "first", 4)));
        rows.extend(chat(1));
        rows.push(row("mono-card", &card(CONTINUED, "second", 6)));
        assert_eq!(
            last_marker(&rows),
            Some(Marker {
                summary: "second".into(),
                upto: 6
            })
        );
        assert_eq!(last_marker(&chat(3)), None);
        // Another card is no marker.
        assert_eq!(
            last_marker(&[row("mono-card", r#"{"type":"choices","title":"x"}"#)]),
            None
        );
    }

    #[test]
    fn the_transcript_keeps_the_root_and_drops_the_oldest_first() {
        let text = transcript_text(&chat(5), 60);
        assert!(text.starts_with("User: question 0"), "{text}");
        assert!(
            text.contains("question 4") && text.contains("answer 4"),
            "{text}"
        );
        assert!(!text.contains("question 1"), "{text}");
        let all = transcript_text(&chat(2), 10_000);
        assert_eq!(
            all,
            "User: question 0\n\nYou: answer 0\n\nUser: question 1\n\nYou: answer 1"
        );
    }

    #[test]
    fn a_marker_stands_in_for_the_rows_it_covers() {
        let mut rows = chat(3);
        rows.push(row("mono-card", &card(COMPACTED, "the gist", rows.len())));
        rows.extend([row("user", "next"), row("assistant", "ok")]);
        let text = transcript_text(&rows, 10_000);
        assert!(
            text.starts_with("Summary of the earlier part:\nthe gist"),
            "{text}"
        );
        assert!(
            text.contains("User: next") && !text.contains("question 0"),
            "{text}"
        );
    }

    #[test]
    fn a_failed_or_empty_summary_falls_back_to_the_rotation_brief() {
        let rows = chat(2);
        assert_eq!(
            summary_with(&rows, |_| Err("no network".into())),
            (rotation_brief(&rows), false)
        );
        assert_eq!(
            summary_with(&rows, |_| Ok("   ".into())),
            (rotation_brief(&rows), false)
        );
        let (summary, ok) = summary_with(&rows, |prompt| {
            assert!(prompt.contains("question 1") && prompt.ends_with(PROMPT));
            Ok(" the summary \n".into())
        });
        assert_eq!((summary.as_str(), ok), ("the summary", true));
    }

    #[test]
    fn a_resume_that_cannot_find_the_session_is_recognised() {
        assert!(resume_lost("No conversation found with session ID: 1234"));
        assert!(resume_lost(
            "Claude exited: No conversation found with session ID: 1234"
        ));
        assert!(resume_lost(crate::provider::MONO_CODEX_RESUME_LOST));
        assert!(!resume_lost("rate limit reached"));
        assert!(!resume_lost("File not found: a.rs"));
        for tool_error in [
            "browser session not found",
            "thread not found",
            "conversation not found in the inbox",
            "no conversation",
        ] {
            assert!(!resume_lost(tool_error), "{tool_error}");
        }
    }

    #[test]
    fn the_brief_carries_the_summary_and_what_came_after() {
        let plain = chat(2);
        assert_eq!(brief(&plain), rotation_brief(&plain));
        let mut rows = chat(2);
        rows.push(row("mono-card", &card(COMPACTED, "the gist", rows.len())));
        assert_eq!(
            brief(&rows),
            "Your provider context was reset while preserving the full chat. Summary of this thread so far:\nthe gist"
        );
        rows.extend([row("user", "and then"), row("assistant", "done")]);
        let text = brief(&rows);
        assert!(
            text.contains("the gist") && text.contains("User: and then"),
            "{text}"
        );
        assert!(!text.contains("question 0"), "{text}");
    }
}
