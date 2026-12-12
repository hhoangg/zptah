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

/// When to ask for a checkpoint: once each time the conversation climbs to
/// [`TRIGGER_RATIO`] of its compact threshold, and again only after it fell back below
/// [`REARM_RATIO`] (a compaction, a reset or a new provider session).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trigger {
    asked: bool,
}
impl Trigger {
    /// Sees the current meter; true once per crossing. An unknown meter (no window yet)
    /// asks for nothing and changes nothing.
    pub fn observe(&mut self, meter: Option<Meter>) -> bool {
        let Some(meter) = meter.filter(|m| m.threshold > 0) else {
            return false;
        };
        let ratio = meter.ratio();
        if ratio < REARM_RATIO {
            self.asked = false;
        } else if ratio >= TRIGGER_RATIO && !self.asked {
            self.asked = true;
            return true;
        }
        false
    }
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
}
