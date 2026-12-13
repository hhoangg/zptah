//! CHECKPOINT.md: what a Mono must not forget when its conversation is compacted.
//!
//! It lives next to MEMORY.md and SOUL.md in the Mono's folder but is not memory: it holds
//! working state (open work, PRs, what waits on the user, decisions, ids), is rewritten whole
//! every time, has its own cap, and never touches MEMORY.md or its 200-line cap. The Mono
//! writes it through `checkpoint.write` when the app asks (the conversation is near the size
//! where Claude Code compacts it), and the app puts it back into the Mono's context after the
//! compaction, so it is read again once the summary has replaced the details.
use super::{files, memory};
use crate::{
    context::Meter,
    tool::{ToolCall, ToolState},
    transcript::Row,
};
use serde_json::Value;
use std::path::Path;

/// The most bytes CHECKPOINT.md holds.
pub const MAX_BYTES: usize = 8 * 1024;
/// How full the conversation is, against its compact threshold, when the Mono is asked to
/// write a checkpoint.
pub const TRIGGER_RATIO: f32 = 0.90;
/// Below this the next crossing asks again: the conversation was compacted or reset.
pub const REARM_RATIO: f32 = 0.5;
/// The sections the Mono writes, in order.
pub const SECTIONS: [&str; 6] = [
    "Open work",
    "PRs / branches",
    "Waiting on the user",
    "Key decisions",
    "IDs / paths / state",
    "Next step",
];

/// The hidden message that asks the Mono for a checkpoint.
pub fn request() -> String {
    let sections = SECTIONS
        .iter()
        .map(|name| format!("## {name}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "[Checkpoint] This conversation is close to the size where it is compacted, and details will be lost. Call checkpoint.read, then checkpoint.write {{text}} with the whole updated file (it replaces the old one) under these headings, in this order: {sections}. Be concrete: current tasks, open PRs and branches, what waits on the user or on something else (and how to check it), decisions made (dated, with the user's words where they matter), ids, paths and state you would need to carry on, and the next step. Drop what is done. Stay under {} KiB and never include credentials. Then reply with one short sentence; do not start new work.",
        MAX_BYTES / 1024
    )
}

pub fn read(root: &Path, mono: &str) -> Result<files::AgentFile, String> {
    files::read(root, mono, None, files::CHECKPOINT_FILE)
}

/// Replaces the file with `text`, masking secrets first. Too long a text is refused, not
/// cut: the end (`Next step`) is the part a cut would lose. Returns the new hash.
pub fn write(root: &Path, mono: &str, text: &str) -> Result<String, String> {
    let text = prepare(text)?;
    files::save(root, mono, None, files::CHECKPOINT_FILE, &text, None)
}

/// What is saved for `text`: secrets masked, one trailing newline, and within the cap.
pub fn prepare(text: &str) -> Result<String, String> {
    let too_long = |bytes: usize| {
        format!(
            "CHECKPOINT.md holds at most {} KiB and this text is {bytes} bytes. Shorten it (drop what is done, keep ids and the next step) and write the whole file again.",
            MAX_BYTES / 1024
        )
    };
    // Far past the cap whatever masking does: refused before the masking reads it all.
    if text.len() > MAX_BYTES * 4 {
        return Err(too_long(text.len()));
    }
    let text = memory::redact(text);
    let text = text.trim();
    if text.is_empty() {
        return Ok(String::new());
    }
    let text = format!("{text}\n");
    if text.len() > MAX_BYTES {
        return Err(too_long(text.len()));
    }
    Ok(text)
}

/// The `<checkpoint>` part of a Mono's context block, led by a blank line; empty when the
/// file is empty. A file edited by hand past the cap is cut at a character boundary.
pub fn section(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    let mut end = text.len().min(MAX_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "\n\n<checkpoint>\nYour working state, saved before this conversation was compacted. It may be out of date: the user's latest message outranks it. Update it with checkpoint.write.\n{}\n</checkpoint>",
        &text[..end]
    )
}

/// What the app saw of the conversation's size since the last look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Nothing to do.
    Idle,
    /// It climbed to [`TRIGGER_RATIO`]: ask the Mono for a checkpoint.
    Ask,
    /// It fell below [`REARM_RATIO`] after a checkpoint was asked for: it was compacted (or
    /// reset), so the app checks that the checkpoint was written.
    Fell,
}

/// When to ask for a checkpoint: once each time the conversation climbs to
/// [`TRIGGER_RATIO`] of its compact threshold, and again only after it fell back below
/// [`REARM_RATIO`] (a compaction, a reset or a new provider session).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trigger {
    asked: bool,
}
impl Trigger {
    /// Sees the current meter. An unknown meter (no window yet) changes nothing.
    pub fn step(&mut self, meter: Option<Meter>) -> Step {
        let Some(meter) = meter.filter(|m| m.threshold > 0) else {
            return Step::Idle;
        };
        let ratio = meter.ratio();
        if ratio < REARM_RATIO {
            return if std::mem::take(&mut self.asked) {
                Step::Fell
            } else {
                Step::Idle
            };
        }
        if ratio >= TRIGGER_RATIO && !self.asked {
            self.asked = true;
            return Step::Ask;
        }
        Step::Idle
    }
    /// True once per crossing, see [`Trigger::step`].
    pub fn observe(&mut self, meter: Option<Meter>) -> bool {
        self.step(meter) == Step::Ask
    }
    /// A checkpoint was asked for another way (a manual compaction), so the climb to the
    /// threshold must not ask again.
    pub fn mark_asked(&mut self) {
        self.asked = true;
    }
}

/// The heading of the part of the file the app wrote itself, not the Mono.
pub const AUTO_HEADING: &str = "## Auto-generated by zptah (unverified)";
/// What the first version of the app called that part; it is replaced like the current one.
const LEGACY_AUTO_HEADING: &str = "## Auto (unverified)";

/// A session the Mono started, as the fallback lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoSession {
    pub id: i64,
    pub title: String,
    /// "working", "idle", "waiting for input" or "archived".
    pub status: String,
    /// "met", "not met (reason)", "running" or "unconfirmed"; `None` without a goal.
    pub goal: Option<String>,
}

/// What the app knows about a Mono's work without asking the model: the sessions it started,
/// what waits for input and today's open items.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoData {
    /// Running first, then the most recent ones.
    pub sessions: Vec<AutoSession>,
    /// "Session title: what it asks".
    pub waiting: Vec<String>,
    pub today: Vec<String>,
}

const AUTO_SESSIONS: usize = 15;
const AUTO_ITEMS: usize = 10;
const AUTO_LINE: usize = 140;

fn cut(text: &str, max: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max {
        return line;
    }
    let kept: String = line.chars().take(max.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// The text kept under [`AUTO_HEADING`] when the Mono wrote no checkpoint before its chat was
/// compacted: facts from the app's own data, one line each. Never empty, so the Mono can tell
/// the part exists and that nothing was running.
pub fn auto_brief(data: &AutoData) -> String {
    let mut out = String::from(
        "Auto-generated by zptah from app data, not written by the Mono. Check it before relying on it.\n",
    );
    if data.sessions.is_empty() && data.waiting.is_empty() && data.today.is_empty() {
        out.push_str("\nNo sessions started by this Mono, nothing waiting for input and no open items today.\n");
        return out;
    }
    if !data.sessions.is_empty() {
        out.push_str("\n### Sessions I started\n");
        for session in data.sessions.iter().take(AUTO_SESSIONS) {
            let goal = session
                .goal
                .as_deref()
                .map(|goal| format!(" · goal {}", cut(goal, 60)))
                .unwrap_or_default();
            out.push_str(&format!(
                "- #{} {} · {}{goal}\n",
                session.id,
                cut(&session.title, 80),
                session.status
            ));
        }
        if data.sessions.len() > AUTO_SESSIONS {
            out.push_str(&format!(
                "- … {} more\n",
                data.sessions.len() - AUTO_SESSIONS
            ));
        }
    }
    if !data.waiting.is_empty() {
        out.push_str("\n### Waiting for input\n");
        for line in data.waiting.iter().take(AUTO_ITEMS) {
            out.push_str(&format!("- {}\n", cut(line, AUTO_LINE)));
        }
    }
    if !data.today.is_empty() {
        out.push_str("\n### Open items today\n");
        for line in data.today.iter().take(AUTO_ITEMS) {
            out.push_str(&format!("- {}\n", cut(line, AUTO_LINE)));
        }
        if data.today.len() > AUTO_ITEMS {
            out.push_str(&format!("- … {} more\n", data.today.len() - AUTO_ITEMS));
        }
    }
    out
}

/// Whether the file needs the app's own checkpoint when the chat was compacted: it is missing
/// or empty, or it is the file the Mono was asked to update and it did not (`asked` is the hash
/// from then; `None` when nobody asked, so only a missing file counts).
pub fn needs_fallback(current: &files::AgentFile, asked: Option<&str>) -> bool {
    let empty = current.text.as_deref().is_none_or(|t| t.trim().is_empty());
    empty || asked == Some(current.hash.as_str())
}

/// The file's text with `brief` (see [`auto_brief`]) kept under [`AUTO_HEADING`], for a compaction that
/// came before the Mono wrote its checkpoint. An earlier auto part is replaced. The Mono's own
/// part is kept whole and the brief is cut to what fits. None when there is no brief.
pub fn with_fallback(existing: &str, brief: &str) -> Option<String> {
    let brief = brief.trim();
    if brief.is_empty() {
        return None;
    }
    let at = [AUTO_HEADING, LEGACY_AUTO_HEADING]
        .iter()
        .filter_map(|heading| existing.find(heading))
        .min();
    let own = match at {
        Some(at) => &existing[..at],
        None => existing,
    }
    .trim();
    let lead = if own.is_empty() {
        String::new()
    } else {
        format!("{own}\n\n")
    };
    // Room for the heading, the newlines and masking that lengthens a line.
    let room = MAX_BYTES
        .saturating_sub(lead.len() + AUTO_HEADING.len() + 64)
        .min(brief.len());
    if room == 0 {
        return None;
    }
    let mut end = room;
    while !brief.is_char_boundary(end) {
        end -= 1;
    }
    prepare(&format!("{lead}{AUTO_HEADING}\n{}", &brief[..end]))
        .ok()
        .filter(|text| !text.is_empty())
}

/// How many compactions the transcript shows as finished. A turn that sees more than the
/// turn before it did has been compacted since, so its context block is sent again.
pub fn compactions(rows: &[Row]) -> usize {
    rows.iter()
        .filter(|row| row.role == "tool" && row.text.contains("contextCompaction"))
        .filter_map(|row| serde_json::from_str::<ToolCall>(&row.text).ok())
        .filter(|tool| tool.is_compaction() && tool.state == ToolState::Completed)
        .count()
}

/// What a turn remembers of the context block it sent, compared with the next turn's. The
/// compaction count is left out while it is zero, so a session that was never compacted keeps
/// the receipt it already has.
pub fn receipt(provider: Option<&str>, hash: &str, rules: &str, compactions: usize) -> String {
    let mut receipt = serde_json::json!({"provider":provider,"hash":hash,"rules":rules});
    if compactions > 0 {
        receipt["compactions"] = Value::from(compactions);
    }
    receipt.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{CompactWindow, Usage};
    use crate::provider::Kind;

    fn root() -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("checkpoint-{}", crate::mono::new_id()));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn meter(used: u64) -> Option<Meter> {
        Usage {
            used,
            window: Some(1_000_000),
        }
        .meter(Kind::Claude, CompactWindow::Standard)
    }

    fn tool_row(name: &str, state: ToolState) -> Row {
        let mut tool = ToolCall::new("t", name);
        tool.state = state;
        Row {
            role: "tool".into(),
            text: serde_json::to_string(&tool).unwrap(),
            first: true,
            sent_at: None,
        }
    }

    #[test]
    fn a_checkpoint_is_replaced_whole_and_never_touches_memory() {
        let root = root();
        assert_eq!(read(&root, "mono-a").unwrap().text, None);
        files::save(&root, "mono-a", None, "MEMORY.md", "- kept\n", None).unwrap();
        let first = write(&root, "mono-a", "## Open work\n- fix login").unwrap();
        let hash = write(&root, "mono-a", "## Next step\nmerge #12\n").unwrap();
        assert_ne!(first, hash);
        let file = read(&root, "mono-a").unwrap();
        assert_eq!(file.text.as_deref(), Some("## Next step\nmerge #12\n"));
        assert_eq!(file.hash, hash);
        assert_eq!(
            files::read(&root, "mono-a", None, "MEMORY.md")
                .unwrap()
                .text
                .as_deref(),
            Some("- kept\n")
        );
        assert_eq!(
            files::load(&root, "mono-a", None).unwrap().checkpoint,
            "## Next step\nmerge #12\n"
        );
        assert_eq!(files::load(&root, "mono-b", None).unwrap().checkpoint, "");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_empty_text_clears_the_checkpoint() {
        let root = root();
        write(&root, "m", "## Open work\n- x").unwrap();
        write(&root, "m", "  \n").unwrap();
        assert_eq!(read(&root, "m").unwrap().text.as_deref(), Some(""));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_checkpoint_over_the_cap_is_refused_and_the_old_one_stays() {
        let root = root();
        write(&root, "m", "## Open work\n- small").unwrap();
        let error = write(&root, "m", &"x".repeat(MAX_BYTES)).unwrap_err();
        assert!(error.contains("at most 8 KiB"), "{error}");
        assert!(error.contains("Shorten"), "{error}");
        assert_eq!(
            read(&root, "m").unwrap().text.as_deref(),
            Some("## Open work\n- small\n")
        );
        // Exactly at the cap, with its newline, is accepted.
        write(&root, "m", &"y".repeat(MAX_BYTES - 1)).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn secrets_are_masked_before_the_file_is_written() {
        let root = root();
        let fake = format!("sk-{}", "a1b2".repeat(6));
        write(
            &root,
            "m",
            &format!("## IDs / paths / state\nkey {fake}\npassword: hunter2"),
        )
        .unwrap();
        let text = read(&root, "m").unwrap().text.unwrap();
        assert!(!text.contains(&fake) && !text.contains("hunter2"), "{text}");
        assert!(text.contains("«redacted"), "{text}");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_context_section_appears_only_for_a_file_with_text() {
        assert_eq!(section(""), "");
        assert_eq!(section(" \n"), "");
        let block = section("## Next step\nmerge #12\n");
        assert!(block.starts_with("\n\n<checkpoint>\n"), "{block}");
        assert!(block.contains("merge #12"));
        assert!(block.ends_with("\n</checkpoint>"));
        // A file grown past the cap by hand is cut, on a character boundary.
        let long = section(&"é".repeat(MAX_BYTES));
        assert!(long.len() < MAX_BYTES + 400);
    }

    #[test]
    fn the_request_names_every_section_and_the_tool() {
        let text = request();
        assert!(text.starts_with("[Checkpoint]"));
        assert!(text.contains("checkpoint.write"));
        for name in SECTIONS {
            assert!(text.contains(&format!("## {name}")), "{name}");
        }
    }

    #[test]
    fn asks_once_when_the_conversation_reaches_ninety_percent() {
        let mut trigger = Trigger::default();
        // 360K of 400K is exactly 0.90.
        assert!(!trigger.observe(meter(100_000)));
        assert!(!trigger.observe(meter(359_000)));
        assert!(trigger.observe(meter(360_000)));
        // Climbing further, or checking again, asks nothing more.
        assert!(!trigger.observe(meter(360_000)));
        assert!(!trigger.observe(meter(399_000)));
    }

    #[test]
    fn asks_again_only_after_the_conversation_fell_back() {
        let mut trigger = Trigger::default();
        assert!(trigger.observe(meter(380_000)));
        // Still high, or only a little lower: not a new crossing.
        assert!(!trigger.observe(meter(250_000)));
        assert!(!trigger.observe(meter(380_000)));
        // Compacted: usage drops under half, the trigger is armed, the next crossing asks.
        assert!(!trigger.observe(meter(60_000)));
        assert!(trigger.observe(meter(372_000)));
    }

    #[test]
    fn an_unknown_window_asks_for_nothing_and_keeps_the_state() {
        let mut trigger = Trigger::default();
        assert!(!trigger.observe(None));
        assert!(!trigger.observe(Usage::default().meter(Kind::Claude, CompactWindow::Standard)));
        assert!(trigger.observe(meter(390_000)));
        assert!(!trigger.observe(None));
        assert!(!trigger.observe(meter(395_000)));
    }

    #[test]
    fn the_threshold_follows_the_chosen_window() {
        let usage = Usage {
            used: 390_000,
            window: Some(1_000_000),
        };
        let mut standard = Trigger::default();
        assert!(standard.observe(usage.meter(Kind::Claude, CompactWindow::Standard)));
        // 390K of 1M is far from compacting when the whole window is the threshold.
        let mut full = Trigger::default();
        assert!(!full.observe(usage.meter(Kind::Claude, CompactWindow::Full)));
    }

    #[test]
    fn only_finished_compactions_count() {
        let rows = vec![
            Row {
                role: "user".into(),
                text: "contextCompaction".into(),
                first: true,
                sent_at: None,
            },
            tool_row("contextCompaction", ToolState::Completed),
            tool_row("contextCompaction", ToolState::Running),
            tool_row("contextCompaction", ToolState::Failed),
            tool_row("Bash", ToolState::Completed),
            tool_row("contextCompaction", ToolState::Completed),
        ];
        assert_eq!(compactions(&rows), 2);
        assert_eq!(compactions(&rows[..2]), 1);
        assert_eq!(compactions(&[]), 0);
    }

    #[test]
    fn the_receipt_changes_only_after_a_compaction() {
        let plain = receipt(Some("p1"), "h", "r", 0);
        // The same turn, and a normal turn after it, leave the receipt alone.
        assert_eq!(plain, receipt(Some("p1"), "h", "r", 0));
        assert_eq!(
            plain,
            serde_json::json!({"provider":"p1","hash":"h","rules":"r"}).to_string()
        );
        // A compaction changes it once, and it then holds until the next one.
        let compacted = receipt(Some("p1"), "h", "r", 1);
        assert_ne!(plain, compacted);
        assert_eq!(compacted, receipt(Some("p1"), "h", "r", 1));
        assert_ne!(compacted, receipt(Some("p1"), "h", "r", 2));
        // A changed file (a new hash) still changes it, as before.
        assert_ne!(plain, receipt(Some("p1"), "h2", "r", 0));
        assert_eq!(
            receipt(None, "h", "r", 0),
            serde_json::json!({"provider":null,"hash":"h","rules":"r"}).to_string()
        );
    }

    #[test]
    fn falling_back_after_an_ask_is_reported_once() {
        let mut trigger = Trigger::default();
        assert_eq!(trigger.step(meter(100_000)), Step::Idle);
        assert_eq!(trigger.step(meter(380_000)), Step::Ask);
        assert_eq!(trigger.step(meter(390_000)), Step::Idle);
        assert_eq!(trigger.step(meter(30_000)), Step::Fell);
        assert_eq!(trigger.step(meter(30_000)), Step::Idle);
        assert_eq!(trigger.step(None), Step::Idle);
    }

    #[test]
    fn a_manual_ask_stops_the_climb_from_asking_again() {
        let mut trigger = Trigger::default();
        trigger.mark_asked();
        assert_eq!(trigger.step(meter(380_000)), Step::Idle);
        assert_eq!(trigger.step(meter(30_000)), Step::Fell);
    }

    #[test]
    fn the_fallback_keeps_the_monos_part_and_replaces_an_earlier_auto_part() {
        let first = with_fallback("## Open work\n- fix login\n", "User: first brief").unwrap();
        assert_eq!(
            first,
            "## Open work\n- fix login\n\n## Auto-generated by zptah (unverified)\nUser: first brief\n"
        );
        let second = with_fallback(&first, "User: second brief").unwrap();
        assert_eq!(
            second,
            "## Open work\n- fix login\n\n## Auto-generated by zptah (unverified)\nUser: second brief\n"
        );
        assert_eq!(
            with_fallback("", "User: only brief").unwrap(),
            "## Auto-generated by zptah (unverified)\nUser: only brief\n"
        );
        assert_eq!(with_fallback("## Open work\n- x\n", "  \n"), None);
    }

    #[test]
    fn the_fallback_is_cut_to_fit_and_masks_secrets() {
        let own = "x".repeat(MAX_BYTES - 200);
        let fitted = with_fallback(&own, &"y".repeat(5_000)).unwrap();
        assert!(fitted.len() <= MAX_BYTES);
        assert!(fitted.starts_with(&own));
        let no_room = with_fallback(&"x".repeat(MAX_BYTES - 10), "User: brief");
        assert_eq!(no_room, None);
        let fake = format!("sk-{}", "a1b2".repeat(6));
        let masked = with_fallback("", &format!("User: key {fake} password: hunter2")).unwrap();
        assert!(
            !masked.contains(&fake) && !masked.contains("hunter2"),
            "{masked}"
        );
    }

    fn data() -> AutoData {
        AutoData {
            sessions: vec![
                AutoSession {
                    id: 7,
                    title: "Fix login".into(),
                    status: "working".into(),
                    goal: Some("running".into()),
                },
                AutoSession {
                    id: 3,
                    title: "Review #12".into(),
                    status: "waiting for input".into(),
                    goal: None,
                },
            ],
            waiting: vec!["Review #12: Approve the plan?".into()],
            today: vec!["Reply to the release thread".into()],
        }
    }

    #[test]
    fn the_auto_brief_lists_sessions_waiting_items_and_today_and_says_who_wrote_it() {
        let brief = auto_brief(&data());
        assert!(brief.starts_with("Auto-generated by zptah"), "{brief}");
        assert!(
            brief.contains("- #7 Fix login · working · goal running"),
            "{brief}"
        );
        assert!(
            brief.contains("- #3 Review #12 · waiting for input\n"),
            "{brief}"
        );
        assert!(brief.contains("### Waiting for input\n- Review #12: Approve the plan?"));
        assert!(brief.contains("### Open items today\n- Reply to the release thread"));
    }

    #[test]
    fn the_auto_brief_is_never_empty_and_is_capped() {
        let empty = auto_brief(&AutoData::default());
        assert!(empty.contains("nothing waiting for input"), "{empty}");
        let many = AutoData {
            sessions: (0..40)
                .map(|id| AutoSession {
                    id,
                    title: "t ".repeat(200),
                    status: "idle".into(),
                    goal: None,
                })
                .collect(),
            waiting: (0..40).map(|n| format!("w{n}")).collect(),
            today: (0..40).map(|n| format!("d{n}")).collect(),
        };
        let brief = auto_brief(&many);
        assert!(brief.contains("… 25 more"), "{brief}");
        assert!(
            !brief.contains("w10\n") && !brief.contains("d10\n"),
            "{brief}"
        );
        assert!(with_fallback("", &brief).unwrap().len() <= MAX_BYTES);
    }

    #[test]
    fn the_fallback_replaces_an_auto_part_written_by_the_first_version() {
        let old = "## Open work\n- x\n\n## Auto (unverified)\nUser: old\n";
        let text = with_fallback(old, &auto_brief(&data())).unwrap();
        assert!(text.starts_with("## Open work\n- x\n\n## Auto-generated by zptah"));
        assert!(!text.contains("User: old"), "{text}");
    }

    #[test]
    fn a_checkpoint_needs_the_fallback_when_missing_empty_or_not_written_since_the_ask() {
        let file = |text: Option<&str>, hash: &str| files::AgentFile {
            text: text.map(Into::into),
            hash: hash.into(),
        };
        assert!(needs_fallback(&file(None, "h0"), None));
        assert!(needs_fallback(&file(Some(" \n"), "h0"), None));
        // Nobody asked and a file exists: it is the Mono's, leave it.
        assert!(!needs_fallback(
            &file(Some("## Next step\nx\n"), "h1"),
            None
        ));
        // Asked while the file had hash h1; still h1 means the Mono did not write.
        assert!(needs_fallback(
            &file(Some("## Next step\nx\n"), "h1"),
            Some("h1")
        ));
        assert!(!needs_fallback(
            &file(Some("## Next step\ny\n"), "h2"),
            Some("h1")
        ));
    }
}
