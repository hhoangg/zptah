//! The pieces of the phone and web session catalog that read no live view: the session card
//! types, model ids, branch lookup and the project id on the wire.
use monocode_core::{
    context::{CompactWindow, Meter, Usage},
    provider::Kind,
    store::MobileSessionMetadata,
};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Read each checkout once per publication. Mobile republishes every few
/// seconds for every session's checkout, so this reads HEAD from disk rather
/// than starting Git; the last cached snapshot covers anything it can't read.
/// This runs after releasing the database lock, never on the UI thread.
pub fn checkout_branch(cwd: &str, branches: &mut HashMap<String, String>) -> String {
    let key = monocode_core::files::path_key(cwd);
    if let Some(branch) = branches.get(&key) {
        return branch.clone();
    }
    let branch = head_branch(std::path::Path::new(cwd))
        .or_else(|| crate::git_cache::get(cwd).and_then(|state| state.current))
        .unwrap_or_default();
    branches.insert(key, branch.clone());
    branch
}

/// The branch HEAD names, or a detached HEAD's short hash, found from any
/// folder inside the checkout. A linked worktree's `.git` file points at its
/// own Git directory.
fn head_branch(cwd: &std::path::Path) -> Option<String> {
    let (checkout, dot_git) = cwd
        .ancestors()
        .map(|dir| (dir, dir.join(".git")))
        .find(|(_, dot_git)| dot_git.exists())?;
    let git_dir = if dot_git.is_file() {
        let text = std::fs::read_to_string(&dot_git).ok()?;
        checkout.join(text.strip_prefix("gitdir:")?.trim())
    } else {
        dot_git
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    Some(match head.strip_prefix("ref: ") {
        Some(reference) => reference
            .strip_prefix("refs/heads/")
            .unwrap_or(reference)
            .to_owned(),
        None => head.chars().take(7).collect(),
    })
}

#[derive(Clone)]
pub struct LiveSession {
    pub loaded: bool,
    pub metadata: MobileSessionMetadata,
    pub busy: bool,
    pub waiting: Option<&'static str>,
    /// How full the open conversation is and where it compacts. `None` for a session that is not open here.
    pub context: Option<LiveContext>,
}

/// The context meter and the compact-window choice of an open conversation, as the web's card carries them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LiveContext {
    /// `None` until the harness has reported the window.
    pub meter: Option<Meter>,
    /// Where Claude Code compacts this conversation (its own pick, else its Mono's, else the app default).
    /// `None` for the harnesses that do not compact below their window.
    pub compact_window: Option<CompactWindow>,
    /// The conversation's own pick, when it made one. `None` for the other harnesses too.
    pub compact_window_override: Option<CompactWindow>,
}

impl LiveContext {
    /// `effective` is the choice that applies (`Settings::compact_window_or`), `own` the conversation's own.
    pub fn new(
        kind: Kind,
        usage: Option<Usage>,
        own: Option<CompactWindow>,
        effective: CompactWindow,
    ) -> Self {
        let claude = kind == Kind::Claude;
        Self {
            meter: usage.and_then(|usage| usage.meter(kind, effective)),
            compact_window: claude.then_some(effective),
            compact_window_override: if claude { own } else { None },
        }
    }

    /// Adds `contextUsed`, `contextWindow`, `contextThreshold`, `compactWindow` and
    /// `compactWindowOverride` (null while the conversation made no pick of its own) to a session card.
    /// A field with nothing to say is left out.
    pub fn annotate(&self, card: &mut Value) {
        if let Some(meter) = self.meter {
            card["contextUsed"] = json!(meter.used);
            card["contextWindow"] = json!(meter.max);
            card["contextThreshold"] = json!(meter.threshold);
        }
        if let Some(window) = self.compact_window {
            card["compactWindow"] = json!(window.id());
            card["compactWindowOverride"] = match self.compact_window_override {
                Some(own) => json!(own.id()),
                None => Value::Null,
            };
        }
    }
}

/// The phone keeps model choices across desktop versions. Keep Tauri's
/// provider-qualified keys on the wire and native CLI IDs inside the desktop.
pub fn model_id(kind: Kind, model: Option<&str>) -> String {
    let native = model.and_then(|id| monocode_core::store::native_model(id, kind.id()));
    let id = match (kind, native.as_deref()) {
        (Kind::Claude, Some("claude-opus-4-6")) => "opus-4.6",
        (Kind::Claude, Some("claude-sonnet-4-6")) => "sonnet-4.6",
        (Kind::Claude, Some("claude-opus-4-5")) => "opus-4.5",
        (Kind::Claude, Some("claude-haiku-4-5")) => "haiku-4.5",
        (Kind::Claude, Some(id)) => id.strip_prefix("claude-").unwrap_or(id),
        (_, Some(id)) => id,
        (_, None) => "default",
    };
    format!("{}:{id}", kind.id())
}

pub fn metadata(
    saved: &MobileSessionMetadata,
    live: Option<&LiveSession>,
) -> MobileSessionMetadata {
    let mut value = live
        .filter(|live| live.loaded)
        .map_or_else(|| saved.clone(), |live| live.metadata.clone());
    if let Some(branch) = live
        .and_then(|live| live.metadata.branch.as_ref())
        .filter(|branch| !branch.is_empty())
    {
        value.branch = Some(branch.clone());
    }
    if value.worktree_removed {
        value.branch = None;
        value.worktree_cwd = None;
    }
    value
}

pub fn project_id(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(used: u64, window: u64) -> Option<Usage> {
        Some(Usage {
            used,
            window: Some(window),
        })
    }

    #[test]
    fn a_claude_card_carries_the_meter_against_the_compact_window_and_both_choices() {
        let context = LiveContext::new(
            Kind::Claude,
            usage(351_000, 1_000_000),
            None,
            CompactWindow::Standard,
        );
        let mut card = json!({"id": "s"});
        context.annotate(&mut card);
        assert_eq!(card["contextUsed"], 351_000);
        assert_eq!(card["contextWindow"], 1_000_000);
        assert_eq!(card["contextThreshold"], 400_000);
        assert_eq!(card["compactWindow"], "standard");
        assert!(card["compactWindowOverride"].is_null());
        assert!(
            card.as_object()
                .unwrap()
                .contains_key("compactWindowOverride")
        );
    }

    #[test]
    fn the_sessions_own_pick_is_reported_apart_from_the_effective_one() {
        // The Mono or the app default says standard; the session picked the full window.
        let context = LiveContext::new(
            Kind::Claude,
            usage(10_000, 1_000_000),
            Some(CompactWindow::Full),
            CompactWindow::Full,
        );
        let mut card = json!({});
        context.annotate(&mut card);
        assert_eq!(card["compactWindow"], "full");
        assert_eq!(card["compactWindowOverride"], "full");
        assert_eq!(card["contextThreshold"], 1_000_000);
    }

    #[test]
    fn other_harnesses_measure_against_their_window_and_offer_no_choice() {
        let context = LiveContext::new(
            Kind::Codex,
            usage(100_000, 272_000),
            Some(CompactWindow::Full),
            CompactWindow::Standard,
        );
        let mut card = json!({});
        context.annotate(&mut card);
        assert_eq!(card["contextThreshold"], 272_000);
        assert_eq!(card["contextWindow"], 272_000);
        assert!(card.get("compactWindow").is_none());
        assert!(card.get("compactWindowOverride").is_none());
    }

    #[test]
    fn nothing_is_reported_for_usage_the_harness_has_not_sent() {
        let context = LiveContext::new(Kind::Claude, None, None, CompactWindow::Standard);
        let mut card = json!({});
        context.annotate(&mut card);
        assert!(card.get("contextUsed").is_none());
        assert_eq!(card["compactWindow"], "standard");
    }
}
