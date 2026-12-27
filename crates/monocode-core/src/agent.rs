//! Composer settings and approval decisions shared by the native view and transports.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AccessMode {
    ReadOnly,
    #[default]
    Supervised,
    AutoAcceptEdits,
    Auto,
    FullAccess,
}
impl AccessMode {
    pub fn id(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::Supervised => "supervised",
            Self::AutoAcceptEdits => "auto-accept-edits",
            Self::Auto => "auto",
            Self::FullAccess => "full-access",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnly => "Read-only",
            Self::Supervised => "Supervised",
            Self::AutoAcceptEdits => "Auto-accept edits",
            Self::Auto => "Auto",
            Self::FullAccess => "Full access",
        }
    }
    pub fn from_id(id: &str) -> Self {
        match id {
            "read-only" => Self::ReadOnly,
            "auto-accept-edits" => Self::AutoAcceptEdits,
            "auto" => Self::Auto,
            "full-access" => Self::FullAccess,
            _ => Self::Supervised,
        }
    }
    /// codexProtocol.ts::runtimeModeToCodexConfig.
    pub fn codex(self) -> (Value, &'static str, Value, &'static str) {
        match self {
            Self::ReadOnly => (
                json!("never"),
                "read-only",
                json!({"type":"readOnly"}),
                "user",
            ),
            Self::Supervised => (
                json!("untrusted"),
                "read-only",
                json!({"type":"readOnly"}),
                "user",
            ),
            Self::AutoAcceptEdits => (
                json!("on-request"),
                "workspace-write",
                json!({"type":"workspaceWrite"}),
                "user",
            ),
            Self::Auto => (
                json!("on-request"),
                "workspace-write",
                json!({"type":"workspaceWrite"}),
                "auto_review",
            ),
            Self::FullAccess => (
                json!("on-request"),
                "danger-full-access",
                json!({"type":"dangerFullAccess"}),
                "user",
            ),
        }
    }
    pub fn claude(self) -> &'static str {
        match self {
            Self::ReadOnly => "plan",
            Self::Supervised => "default",
            Self::AutoAcceptEdits => "acceptEdits",
            Self::Auto => "auto",
            Self::FullAccess => "bypassPermissions",
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Native remote control invocation, never saved as provider configuration.
    #[serde(skip)]
    pub remote_action: Option<serde_json::Value>,
    /// Set once per launch: the Mono's browser server is really added, so its rules mention it.
    #[serde(skip)]
    pub browser_available: bool,
    /// Set once per launch: the Mono's browser is on but could not be attached, and why.
    #[serde(skip)]
    pub browser_unavailable: Option<String>,
    pub account: crate::accounts::Profile,
    pub usage_limit: Option<crate::usage::Limit>,
    /// The completion condition of a Claude session (`/goal`) with its turn limit and how its
    /// last run ended. Saved with the session, so the status survives a restart.
    pub goal: Option<crate::goal::Goal>,
    /// The user turned automatic resume off for this session while the global
    /// "auto resume at usage limit reset" preference was on. The global switch
    /// never arms an opted-out session again; arming it by hand clears this.
    pub auto_resume_opt_out: bool,
    /// Where Claude Code auto-compacts this session, when the user picked one for it. Unset: the
    /// Mono's choice, else the app default (see [`Settings::compact_window`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compact_window: Option<crate::context::CompactWindow>,
    /// Isolated background text jobs; never persisted as conversation settings.
    #[serde(skip)]
    pub text_only: bool,
    /// Transport-only context (for example selected MCP servers). The raw user
    /// message remains the transcript and queue label.
    #[serde(skip)]
    pub prepared_prompt: Option<String>,
    /// Immutable identity captured for this newly submitted turn.
    #[serde(skip)]
    pub turn_model: Option<TurnInfo>,
    #[serde(skip)]
    pub disable_claude_hooks: bool,
    /// The run gets no MCP server but the app's own: the user's servers (Claude settings and
    /// `.mcp.json`, Codex `config.toml`, plugins and connectors) and the user's Claude settings
    /// are left out. Set for the nightly check, which reads untrusted text unattended.
    #[serde(skip)]
    pub isolate_mcp: bool,
    /// A person's own action started this turn: they typed it, or clicked, here or on a paired
    /// device. Only such a turn uses what was allowed for the session; a turn started by Slack,
    /// a schedule, a workflow, another agent or the app itself asks as usual.
    #[serde(skip)]
    pub attended: bool,
    #[serde(skip)]
    pub environment: std::collections::HashMap<String, String>,
    #[serde(skip)]
    pub mono: Option<MonoContext>,
    #[serde(skip)]
    pub mono_message_id: Option<String>,
    #[serde(skip)]
    pub mono_sent_at: Option<u64>,
    #[serde(skip)]
    pub internal_message: bool,
    /// The run was started by an automation, not by a message the user typed. Its stored prompt
    /// is still the user's own text, so it counts as `user_prompt` below, but it does not lift a
    /// browser Stop (the gate is told it was not typed, see `Runtime::begin_turn`).
    #[serde(skip)]
    pub automated: bool,
    /// The run is the app's own "Continue from where you left off." after a usage limit reset,
    /// not words the user wrote: it brings no user words to the browser gate and never lifts a
    /// Stop. A resume the user clicks is typed and leaves this false.
    #[serde(skip)]
    pub automatic_resume: bool,
    /// The text the user wrote for this turn: a typed message or an automation's stored prompt
    /// (`Some`), never a message from another Mono, from the app or from a scheduler or
    /// workflow (`None`), and never the assembled prompt (attachments, notes, Mono context,
    /// earlier assistant text). The browser gate starts its task tracking from it and lifts a
    /// Stop only when it is non-empty and typed in this turn (`automated` is false).
    #[serde(skip)]
    pub user_prompt: Option<String>,
    #[serde(skip)]
    pub attachments: Vec<std::path::PathBuf>,
    pub revision: u64,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub access: AccessMode,
    pub fast: bool,
    pub service_tier: Option<String>,
    pub thinking: Option<bool>,
    /// Provider-advertised controls beyond the common effort/speed switches.
    pub model_settings: std::collections::HashMap<String, String>,
    pub plan: bool,
    pub operator: bool,
    /// A submitted /operator grants this thread access independently of its next draft.
    pub operator_enabled: bool,
    pub orchestrator: bool,
    pub new_worktree: bool,
    pub worktree_base: Option<String>,
    pub worktree_cwd: Option<String>,
    pub worktree_removed: bool,
    /// Removing the worktree moved the session's own folder to the main checkout (it was inside
    /// the worktree), so bringing the worktree back moves it again.
    pub worktree_cwd_moved: bool,
    pub handoff: Option<Handoff>,
    pub pending_provider_switch: Option<ProviderSwitch>,
    pub turns: std::collections::HashMap<usize, TurnInfo>,
}

impl Settings {
    /// Where this session compacts: its own choice, else its Mono's, else `app_default`.
    pub fn compact_window_or(
        &self,
        app_default: crate::context::CompactWindow,
    ) -> crate::context::CompactWindow {
        self.compact_window
            .or_else(|| self.mono.as_ref().and_then(|mono| mono.mono.compact_window))
            .unwrap_or(app_default)
    }
    /// Puts the compact window into the launch environment of a Claude session (other
    /// harnesses keep their own behaviour). The environment is part of the parked process key, so
    /// a changed choice starts a fresh process.
    pub fn apply_compact_window(
        &mut self,
        kind: crate::provider::Kind,
        app_default: crate::context::CompactWindow,
    ) {
        if kind == crate::provider::Kind::Claude {
            let window = self.compact_window_or(app_default);
            self.environment.insert(
                crate::context::COMPACT_WINDOW_ENV.to_owned(),
                window.env_value(),
            );
        }
    }
    /// The folder a session with this configuration runs in: its worktree unless that is gone,
    /// else `cwd` (the session's own folder).
    pub fn execution_cwd<'a>(&'a self, cwd: &'a str) -> &'a str {
        if self.worktree_removed {
            return cwd;
        }
        self.worktree_cwd.as_deref().unwrap_or(cwd)
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderSwitch {
    pub from: String,
    /// The outgoing model's display name, for the transfer status.
    pub model_label: String,
    pub cwd: String,
    pub model: Option<String>,
    pub model_settings: std::collections::HashMap<String, String>,
    pub effort: Option<String>,
    pub fast: bool,
    pub service_tier: Option<String>,
    pub thinking: Option<bool>,
    pub skip_outgoing_recap: bool,
    pub account: crate::accounts::Profile,
    pub provider_id: Option<String>,
}
#[derive(Clone, Debug)]
pub struct MonoContext {
    pub mono: crate::mono::Mono,
    pub root: std::path::PathBuf,
    pub executable: std::path::PathBuf,
    /// The database that holds the Mono's browser token. None: no browser server is added.
    pub browser_database: Option<std::path::PathBuf>,
    pub role: Role,
}
/// What the chat behind a [`MonoContext`] is. A Chief chat reuses the Mono chat machinery (a
/// hidden conversation, the `app` tool, rotation) with its own rules, files and tool set.
#[derive(Clone, Debug, Default)]
pub enum Role {
    #[default]
    Mono,
    Chief(Box<crate::mono::chief::Chief>),
}
impl MonoContext {
    pub fn is_chief(&self) -> bool {
        matches!(self.role, Role::Chief(_))
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TurnInfo {
    /// An accepted steer belongs to the provider run that opened this receipt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined_turn: Option<usize>,
    pub provider_turn_id: Option<String>,
    pub provider: String,
    pub model: String,
    pub model_id: Option<String>,
    pub duration_ms: u64,
    /// Distinguishes a measured zero from a legacy turn without timing.
    pub duration_known: bool,
    pub started_at: Option<u64>,
    pub completed_at: Option<u64>,
    pub metrics: Option<TurnMetrics>,
}
impl TurnInfo {
    pub fn has_duration(&self) -> bool {
        self.duration_known || self.duration_ms > 0
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Handoff {
    pub from: String,
    pub brief: String,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TurnMetrics {
    #[serde(alias = "inputTokens")]
    pub input_tokens: u64,
    #[serde(alias = "outputTokens")]
    pub output_tokens: u64,
    #[serde(alias = "cacheReadTokens")]
    pub cache_read_tokens: u64,
    #[serde(alias = "cacheWriteTokens")]
    pub cache_write_tokens: u64,
    #[serde(alias = "cacheHitPercent")]
    pub cache_hit_percent: Option<f64>,
}
impl TurnMetrics {
    pub fn reported(self) -> bool {
        self.input_tokens > 0
            || self.output_tokens > 0
            || self.cache_read_tokens > 0
            || self.cache_write_tokens > 0
            || self.cache_hit_percent.is_some()
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Approval {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub can_remember: bool,
    /// Whether "allow" is exactly one time. False when the provider offers
    /// no one-time option, so an allow would fall back to "always"; a remote
    /// device never answers such a request (U-13).
    pub can_allow_once: bool,
    /// Told to remote devices; it never decides what one may answer.
    pub risk: crate::approval_risk::Risk,
}
#[derive(Clone, Debug)]
pub enum Decision {
    Steer(crate::follow_up::Message),
    Allow,
    Session,
    Deny,
    Answer(Vec<Vec<String>>),
    KeepOpen,
}
#[derive(Clone, Debug, PartialEq)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
    pub description: String,
}
#[derive(Clone, Debug, PartialEq)]
pub struct QuestionItem {
    pub id: String,
    /// The provider's short label for the question, empty when it sent none.
    pub header: String,
    pub prompt: String,
    pub multiple: bool,
    pub allow_custom: bool,
    pub options: Vec<QuestionOption>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub id: String,
    pub title: String,
    pub items: Vec<QuestionItem>,
    pub auto_resolve_at: Option<u64>,
}
pub struct Control {
    pub id: String,
    pub decision: Decision,
}

#[cfg(test)]
mod compact_window_tests {
    use super::*;
    use crate::{
        context::{CompactWindow, COMPACT_WINDOW_ENV},
        provider::Kind,
    };

    fn mono_with(window: Option<CompactWindow>) -> MonoContext {
        MonoContext {
            mono: crate::mono::Mono {
                compact_window: window,
                ..Default::default()
            },
            root: std::path::PathBuf::new(),
            executable: std::path::PathBuf::new(),
            browser_database: None,
            role: Role::Mono,
        }
    }

    #[test]
    fn the_session_beats_its_mono_and_the_mono_beats_the_app_default() {
        let mut settings = Settings::default();
        assert_eq!(
            settings.compact_window_or(CompactWindow::Standard),
            CompactWindow::Standard
        );
        assert_eq!(
            settings.compact_window_or(CompactWindow::Full),
            CompactWindow::Full
        );
        settings.mono = Some(mono_with(Some(CompactWindow::Full)));
        assert_eq!(
            settings.compact_window_or(CompactWindow::Standard),
            CompactWindow::Full
        );
        settings.compact_window = Some(CompactWindow::Standard);
        assert_eq!(
            settings.compact_window_or(CompactWindow::Full),
            CompactWindow::Standard
        );
    }

    #[test]
    fn only_a_claude_launch_gets_the_window_in_its_environment() {
        let mut settings = Settings::default();
        settings.apply_compact_window(Kind::Codex, CompactWindow::Standard);
        assert!(!settings.environment.contains_key(COMPACT_WINDOW_ENV));
        settings.apply_compact_window(Kind::Claude, CompactWindow::Standard);
        assert_eq!(settings.environment[COMPACT_WINDOW_ENV], "400000");
        settings.compact_window = Some(CompactWindow::Full);
        settings.apply_compact_window(Kind::Claude, CompactWindow::Standard);
        assert_eq!(settings.environment[COMPACT_WINDOW_ENV], "1000000");
    }

    #[test]
    fn the_session_choice_is_saved_and_an_old_record_reads_as_unset() {
        let settings = Settings {
            compact_window: Some(CompactWindow::Full),
            ..Default::default()
        };
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json["compact_window"], "full");
        let back: Settings = serde_json::from_value(json).unwrap();
        assert_eq!(back.compact_window, Some(CompactWindow::Full));
        let unset = serde_json::to_value(Settings::default()).unwrap();
        assert!(unset.get("compact_window").is_none());
        let old: Settings = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(old.compact_window, None);
    }
}
