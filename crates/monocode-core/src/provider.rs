//! Native provider transports, ported from Monocode's TS adapters.
//! Blocking work belongs to a worker; never call `run` from a render/input handler.
use crate::agent::{AccessMode, Approval, Control, Decision, Settings, TurnMetrics};
use crate::approval_risk::Risk;
use crate::tool::{ToolCall, ToolState};
use crate::{process, transcript::snapshot_remainder};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::thread;
use std::time::{Duration, Instant};

mod acp;
pub(crate) use acp::is_legacy_antigravity_server;
mod claude_permissions;
mod commands;
pub use commands::{
    compact, discover_commands, native_invocation, native_prompt, prepare_prompt, supports_compact,
    NativeCommand, NativeSubcommand,
};
mod attachments;
mod compaction;
pub(crate) mod devin;
mod discovery;
mod follow_up;
mod goal;
pub use goal::runs_goal;
mod intake;
mod kind;
mod lifecycle;
mod limits;
mod opencode;
mod parked;
mod pi;
pub fn configure_idle_agents(limit: usize) {
    parked::configure(limit);
    opencode::configure(limit);
}
pub fn keep_idle_agents(ids: Vec<i64>) {
    parked::keep(ids);
}
/// End every agent process that belongs to app session `session` (archive,
/// stop, delete): warm idle processes, a cancelled one still settling, and a
/// running turn's child, with the whole process tree (MCP helpers). Graceful
/// first (stdin closed, then SIGTERM), SIGKILL of the group after a short
/// grace; never blocks the caller. Windows uses `taskkill /T /F`; other
/// platforms do nothing. Safe to call repeatedly, and for sessions with none.
pub fn retire_session(session: i64) {
    drop(retire_session_task(session));
}
/// [`retire_session`], returning the background sweep so a test can wait for it.
pub(crate) fn retire_session_task(session: i64) -> thread::JoinHandle<()> {
    // The epoch bump makes running turns drop instead of park.
    process::bump_epoch(session);
    // The sweeps lock the pools and a Windows `Wire` drop blocks: never on the caller.
    // Snapshot now: a turn started after this call must not be signalled.
    let snapshot = process::session_pids(session);
    thread::spawn(move || {
        let mut retiring = parked::retire_session(session);
        retiring.extend(opencode::retire_session(session));
        process::retire_session_processes(snapshot, retiring);
    })
}
/// Drops what "Allow for this session" granted to app session `session`: it was deleted or the
/// user changed its access mode.
pub fn forget_session_grants(session: i64) {
    session_grants::forget(session);
}
/// Rises each time app session `session`'s grants are dropped. For tests of the callers.
pub fn session_grants_generation(session: i64) -> u64 {
    session_grants::generation(session)
}
pub fn discard_worktree(path: &Path) {
    parked::discard_worktree(path);
    opencode::discard_worktree(path);
}
pub fn forget_session(kind: Kind, provider_id: &str, account_id: &str, cwd: &Path) {
    parked::forget_session(kind, provider_id, account_id, cwd);
    if kind == Kind::OpenCode {
        opencode::forget_session(provider_id, account_id, cwd);
    }
}
mod questions;
mod rewind;
mod session_grants;
mod tasks;
pub use rewind::{rewind_last_turn, supports_rewind, RewindError};
#[cfg(test)]
mod goal_tests;
#[cfg(all(test, unix))]
mod text_tests;
#[cfg(all(test, unix))]
mod visual_order_tests;
pub use kind::Kind;

const BATCH_BYTES: usize = 64 * 1024;
const TICK: Duration = Duration::from_millis(16);

/// How long a finished Claude turn waits for the queued prompt's run to start.
fn claude_resume_wait() -> Duration {
    #[cfg(test)]
    if let Some(wait) = tests_resume_wait::get() {
        return wait;
    }
    Duration::from_secs(15)
}

/// Lets a test make the wait so long that only an event can end it.
#[cfg(test)]
pub(crate) mod tests_resume_wait {
    use std::{cell::Cell, time::Duration};
    thread_local!(static WAIT: Cell<Option<Duration>> = const { Cell::new(None) });
    pub fn get() -> Option<Duration> {
        WAIT.with(Cell::get)
    }
    #[cfg(unix)]
    pub fn set(wait: Duration) {
        WAIT.with(|cell| cell.set(Some(wait)));
    }
}
/// A publication is released once the text that precedes it has been received, or
/// when no more of the provider's output has been received for this long (a line
/// the provider left unterminated would otherwise hold the visual back for good).
/// Time spent receiving a backlog does not count: only a stall does.
const RELEASE_AFTER: Duration = Duration::from_secs(2);

/// `RELEASE_AFTER`, which a test can raise so that its outcome does not depend on
/// how long the machine takes.
fn release_after() -> Duration {
    #[cfg(test)]
    if let Some(longer) = RELEASE_AFTER_OVERRIDE.with(|cell| cell.get()) {
        return longer;
    }
    RELEASE_AFTER
}

#[cfg(test)]
thread_local! {
    static RELEASE_AFTER_OVERRIDE: std::cell::Cell<Option<Duration>> =
        const { std::cell::Cell::new(None) };
}

/// A publication that waits for the provider's earlier output to reach the run loop.
struct Waiting {
    /// Publications accepted when the wait began; they are shown once it ends.
    publications: u64,
    /// Bytes the provider had written then.
    written: u64,
    /// Bytes received when the output last moved, and when that was.
    delivered: u64,
    progress_at: Instant,
}

/// What the run loop does with its buffered events after one receive.
#[derive(Debug, PartialEq, Eq)]
enum Flush {
    /// Emit the buffered events.
    Events,
    /// Emit nothing, only let the consumer drain visual publications.
    Heartbeat,
    /// Keep buffering.
    Wait,
}

/// An emit that drains visual publications must come after every event that
/// already reached the loop, or a visual is saved above text that preceded it.
/// So a bare heartbeat is never chosen while text is held back: the held text
/// is flushed within a tick, and that emit drains the publications after it.
fn flush_step(has_pending: bool, due: bool, visual_bridge: bool) -> Flush {
    if has_pending {
        if due {
            Flush::Events
        } else {
            Flush::Wait
        }
    } else if visual_bridge {
        // A publication may arrive while the provider waits for its tool
        // result and therefore emits no stream events.
        Flush::Heartbeat
    } else {
        Flush::Wait
    }
}

#[derive(Clone, Debug)]
pub struct Request {
    pub kind: Kind,
    pub binary: PathBuf,
    pub cwd: PathBuf,
    pub prompt: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub settings: Settings,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ready,
    Commands(Vec<NativeCommand>),
    FollowUp(crate::follow_up::Message),
    FollowUpFailed {
        id: String,
        error: String,
    },
    SessionId(String),
    TurnId(String),
    Model(String),
    Context {
        used: Option<u64>,
        window: Option<u64>,
    },
    Metrics(TurnMetrics),
    Approval(Approval),
    ApprovalResolved(String),
    Question(crate::agent::Question),
    QuestionResolved(String),
    BeginAssistant,
    Text(String),
    Reasoning(String),
    Tool(ToolCall),
    Status(String),
    /// What the turn still waits on after the provider yielded; empty clears it.
    Background(Vec<BackgroundTask>),
    UsageLimited(crate::usage::Limit),
    /// How the run ended for the session's goal (`/goal`): met, not met or unconfirmed.
    Goal(crate::goal::Outcome),
    Interjection {
        text: String,
        custom_type: String,
        severity: Option<String>,
    },
    ConfigChanged {
        model: Option<String>,
        model_settings: HashMap<String, String>,
    },
    Done,
}

/// A command or subagent left running after the provider yielded its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackgroundTask {
    pub id: String,
    pub description: String,
    pub agent: bool,
    /// The shell command behind a backgrounded Bash call, when known.
    pub command: Option<String>,
    /// Unix milliseconds.
    pub started_at: u64,
}

fn codex_error(error: &Value, fallback: &str) -> String {
    let message = error["message"].as_str().unwrap_or(fallback);
    if error["codexErrorInfo"] == "usageLimitExceeded" {
        format!("Usage limit reached: {message}")
    } else {
        message.into()
    }
}

/// GUI apps may not inherit the login shell PATH. Try the same common user and
/// system install locations as harness.rs, plus Claude's versioned native install.
/// An explicit override wins and errors at launch rather than silently falling back.
pub fn resolve(kind: Kind) -> Option<PathBuf> {
    if let Some(path) = crate::cli::configured(kind) {
        return Some(path);
    }
    resolve_auto(kind)
}
pub fn resolve_auto(kind: Kind) -> Option<PathBuf> {
    let key = format!("MONOCODE_{}_BINARY", kind.id().to_uppercase());
    if let Some(path) = std::env::var_os(key).filter(|s| !s.is_empty()) {
        return Some(path.into());
    }
    let mut candidates: Vec<PathBuf> = Some(std::ffi::OsString::from(
        crate::scm::shell::gui_search_path(),
    ))
    .into_iter()
    .flat_map(|p| std::env::split_paths(&p).collect::<Vec<_>>())
    .filter(|p| !p.as_os_str().is_empty())
    .map(|p| p.join(kind.binary_name()))
    .collect();
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        for dir in kind.install_dirs().iter().copied().chain([
            ".local/bin",
            ".bun/bin",
            ".npm-global/bin",
            ".cargo/bin",
            "n/bin",
        ]) {
            candidates.push(home.join(dir).join(kind.binary_name()));
        }
        if kind == Kind::Claude {
            candidates.push(home.join(".claude/local/claude"));
            let dir = home.join(".local/share/claude/versions");
            let mut versions: Vec<_> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            versions.sort_by_key(|p| {
                p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .split('.')
                    .map(|s| s.parse::<u32>().unwrap_or(0))
                    .collect::<Vec<_>>()
            });
            candidates.extend(versions.into_iter().rev());
        }
        #[cfg(windows)]
        candidates.push(home.join("AppData/Roaming/npm").join(kind.binary_name()));
    }
    for dir in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/usr/bin",
        "/snap/bin",
    ] {
        candidates.push(Path::new(dir).join(kind.binary_name()));
    }
    if let Some(alias) = binary_alias(kind) {
        let paths: Vec<_> = candidates
            .iter()
            .filter_map(|p| p.parent().map(|dir| dir.join(alias)))
            .collect();
        candidates.extend(paths);
    }
    candidates.into_iter().find_map(|p| {
        #[cfg(windows)]
        for ext in ["exe", "cmd", "bat", "com"] {
            let candidate = p.with_extension(ext);
            if executable(&candidate) && discovery::matches(kind, &candidate) {
                return Some(candidate);
            }
        }
        (executable(&p) && discovery::matches(kind, &p)).then_some(p)
    })
}
/// Another file name a provider is installed under, searched after every primary candidate.
/// For Antigravity the primary name is the legacy ACP server, and `agy` is the current CLI.
fn binary_alias(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Cursor => Some("agent"),
        Kind::Pi => Some("pi-coding-agent"),
        Kind::Antigravity => Some("agy"),
        _ => None,
    }
}
fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// On resume, Claude Code replays a background-task notification from the
/// earlier session and answers it with an empty result before the real turn.
fn claude_turn_result(value: &Value) -> bool {
    value["type"] == "result"
        && !(value["origin"]["kind"] == "task-notification" && value["num_turns"] == 0)
}

fn write_json(out: &mut impl Write, value: Value) -> Result<(), String> {
    let mut frame = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
    frame.push(b'\n');
    out.write_all(&frame)
        .and_then(|_| out.flush())
        .map_err(|e| e.to_string())
}

/// State machine is deliberately testable without spawning a provider.
struct Protocol {
    initialized: bool,
    compact: bool,
    command_probe: bool,
    compact_confirmed: bool,
    active_turn: Option<String>,
    /// Items of a Mono's Codex run whose `ardia` call already stopped the turn, so the approval
    /// request that follows `item/started` for the same item declines without a second status.
    ardia_stopped: std::collections::HashSet<String>,
    previous_turn: Option<String>,
    interrupt_id: Option<String>,
    /// Set when this run may use and add to its session's "Allow for this session" grants.
    grant: Option<session_grants::Scope>,
    /// This Claude process was given session rules, by an answer or when it started.
    holds_rules: bool,
    /// This Claude process started without session grants that existed then.
    lacks_grants: bool,
    claude_prompt_sent: bool,
    /// The run still has to write `/goal` before its prompt.
    goal_set_pending: bool,
    /// The goal is running and this run counts its turns and reads its outcome.
    goal_active: bool,
    goal_turns: u32,
    goal_last_message: Option<String>,
    /// Claude reported the goal unmet (`active_goal` with a value) or met (`active_goal` null).
    goal_seen: bool,
    goal_cleared: bool,
    goal_last_reason: Option<String>,
    /// Claude's own notice that the goal was cleared by an error or paused.
    goal_note: Option<String>,
    /// The run ended at the turn limit: its process is not reused.
    goal_stopped: bool,
    claude_result_seen: bool,
    /// Steers written to stdin that the CLI has not replayed back yet. It takes
    /// one at the next tool boundary, or else runs it after the current request
    /// with a result of its own, so a result does not end the turn while any wait.
    claude_unstarted_steers: std::collections::HashSet<String>,
    claude_usage_limit: Option<crate::usage::Limit>,
    claude_resume_at: Option<Instant>,
    follow_up_ready: bool,
    steering: HashMap<String, (crate::follow_up::Message, Instant)>,
    request: Request,
    emitted: HashMap<String, String>,
    claude_message: usize,
    begun: bool,
    done: bool,
    tools: HashMap<String, ToolCall>,
    active_compaction: Option<String>,
    activities: tasks::Activities,
    /// Streaming tool id and its partial input JSON, by content block index.
    claude_tools: HashMap<u64, (String, String)>,
    text_key: Option<String>,
    approvals: HashMap<String, (Value, String, Value)>,
    metrics: TurnMetrics,
    usage_total: u64,
    acp: acp::State,
    pi: pi::State,
    probe: bool,
    catalog_result: Option<Value>,
    questions: HashMap<String, (Value, String, Value, crate::agent::Question)>,
    question_order: std::collections::VecDeque<String>,
    visible_question: Option<String>,
    async_question_items: std::collections::HashSet<String>,
    async_answers: HashMap<String, (Value, String, Value, crate::agent::Question)>,
}
impl Protocol {
    fn new(request: Request) -> Self {
        let goal_run = goal::runs_goal(
            request.kind,
            request.provider_id.as_deref(),
            &request.settings,
        );
        Self {
            grant: None,
            holds_rules: false,
            lacks_grants: false,
            goal_set_pending: goal_run,
            goal_active: goal_run,
            goal_turns: 0,
            goal_last_message: None,
            goal_seen: false,
            goal_cleared: false,
            goal_last_reason: None,
            goal_note: None,
            goal_stopped: false,
            request,
            initialized: false,
            compact: false,
            command_probe: false,
            compact_confirmed: false,
            active_turn: None,
            ardia_stopped: std::collections::HashSet::new(),
            previous_turn: None,
            interrupt_id: None,
            claude_prompt_sent: false,
            claude_result_seen: false,
            claude_unstarted_steers: Default::default(),
            claude_usage_limit: None,
            claude_resume_at: None,
            follow_up_ready: false,
            steering: HashMap::new(),
            emitted: HashMap::new(),
            claude_message: 0,
            begun: false,
            done: false,
            tools: HashMap::new(),
            active_compaction: None,
            activities: tasks::Activities::default(),
            claude_tools: HashMap::new(),
            text_key: None,
            approvals: HashMap::new(),
            metrics: TurnMetrics::default(),
            usage_total: 0,
            acp: Default::default(),
            pi: Default::default(),
            probe: false,
            catalog_result: None,
            questions: HashMap::new(),
            question_order: Default::default(),
            visible_question: None,
            async_question_items: Default::default(),
            async_answers: HashMap::new(),
        }
    }
    fn text(&mut self, key: &str, text: &str, snapshot: bool, events: &mut Vec<Event>) {
        let already = self.emitted.entry(key.to_owned()).or_default();
        let text = if snapshot {
            snapshot_remainder(already, text)
        } else {
            text
        };
        if text.is_empty() {
            return;
        }
        already.push_str(text);
        let text = text.to_owned();
        if self.text_key.as_deref() != Some(key) {
            events.push(Event::BeginAssistant);
            self.begun = true;
            self.text_key = Some(key.to_owned());
        }
        events.push(Event::Text(text));
    }
    fn frame(&mut self, v: Value, stdin: &mut impl Write) -> Result<Vec<Event>, String> {
        if self.request.kind == Kind::Codex {
            // Codex requests its clock before thread/start may have replied.
            if v["method"] == "currentTime/read" && v.get("id").is_some() {
                write_json(
                    stdin,
                    json!({"id":v["id"],"result":{"currentTimeAt":crate::time::now_ms()/1000}}),
                )?;
                return Ok(Vec::new());
            }
            let turn = v["params"]["turnId"]
                .as_str()
                .or_else(|| v["params"]["turn"]["id"].as_str());
            if turn.is_some() && turn == self.previous_turn.as_deref() {
                return Ok(Vec::new());
            }
            if let Some(id) = v["id"].as_str() {
                if let Some((wire, kind, request, question)) = self.async_answers.remove(id) {
                    if let Some(error) = v.get("error").filter(|e| !e.is_null()) {
                        let message = codex_error(error, "Could not send your answer to Codex");
                        self.questions
                            .insert(question.id.clone(), (wire, kind, request, question.clone()));
                        self.visible_question = Some(question.id.clone());
                        return Ok(vec![Event::Status(message), Event::Question(question)]);
                    }
                    return Ok(vec![Event::QuestionResolved(question.id)]);
                }
                if id.starts_with("native-answer-") || id.starts_with("native-interrupt-") {
                    return Ok(Vec::new());
                }
            }
            let method = v["method"].as_str().unwrap_or("");
            if self.previous_turn.is_some()
                && self.active_turn.is_none()
                && method != "turn/started"
                && (method.starts_with("item/") || method.starts_with("turn/") || method == "error")
            {
                return Ok(Vec::new());
            }
        }
        if self.request.kind == Kind::Claude {
            if v["type"] == "control_cancel_request" {
                let id = v["request_id"].to_string();
                let mut events = Vec::new();
                if self.approvals.remove(&id).is_some() {
                    events.push(Event::ApprovalResolved(id.clone()));
                }
                if self.questions.remove(&id).is_some() {
                    if self.visible_question.as_deref() == Some(id.as_str()) {
                        self.visible_question = None;
                    }
                    events.push(Event::QuestionResolved(id));
                    events.extend(self.show_next_question());
                }
                return Ok(events);
            }
            if v["type"] == "control_response"
                || (v["type"] == "system"
                    && matches!(v["subtype"].as_str(), Some("init" | "initialized")))
            {
                self.claude_prompt(stdin)?;
            }
            if v["type"] == "user" && v["isReplay"] == true {
                if let Some(uuid) = v["uuid"].as_str() {
                    self.claude_unstarted_steers.remove(uuid);
                }
                return Ok(Vec::new());
            }
            let starts_message = v["parent_tool_use_id"].is_null()
                && (v["type"] == "assistant"
                    || (v["type"] == "stream_event" && v["event"]["type"] == "message_start")
                    || (v["type"] == "system" && v["subtype"] == "init"));
            if starts_message && self.claude_result_seen {
                self.claude_result_seen = false;
                self.claude_resume_at = None;
                self.text_key = None;
            }
        }
        let mut activity_events = Vec::new();
        if self.activity(&v, &mut activity_events) {
            return Ok(activity_events);
        }
        if let Some(events) = self.steer_response(&v) {
            return Ok(events);
        }
        let mut started_turn = None;
        if self.request.kind == Kind::Codex {
            if v["id"] == 2 {
                if let Some(id) = v["result"]["thread"]["id"].as_str() {
                    self.request.provider_id = Some(id.into());
                }
            }
            if v["method"] == "turn/started" || v["id"] == 3 {
                let turn = if v["id"] == 3 {
                    &v["result"]["turn"]
                } else {
                    &v["params"]["turn"]
                };
                if let Some(id) = turn["id"].as_str() {
                    if self.active_turn.as_deref() != Some(id) {
                        started_turn = Some(id.to_owned());
                    }
                    self.active_turn = Some(id.into());
                }
            }
        }
        if (self.request.kind == Kind::Claude && v["type"] == "system" && v["subtype"] == "init")
            || (matches!(self.request.kind, Kind::Pi | Kind::Omp) && v["type"] == "agent_start")
        {
            self.follow_up_ready = true;
        }
        let mut events = activity_events;
        if let Some(id) = started_turn {
            events.push(Event::TurnId(id));
        }
        if self.request.kind == Kind::Claude && v["type"] == "system" {
            if v["status"] == "compacting" {
                self.compaction(None, ToolState::Running, &mut events);
            } else if v["subtype"]
                .as_str()
                .is_some_and(|subtype| subtype.starts_with("compact"))
            {
                self.compaction(None, ToolState::Completed, &mut events);
            }
        }
        if self.goal_observe(&v, &mut events, stdin) {
            return Ok(events);
        }
        if let Some(commands) = self.command_updates(&v) {
            events.push(Event::Commands(commands));
        }
        if self.request.kind == Kind::Codex {
            self.codex_async_questions(&v, &mut events, stdin)?;
        }
        if self.compact
            && self.request.kind == Kind::Claude
            && v["type"] == "system"
            && v["subtype"]
                .as_str()
                .is_some_and(|s| s.starts_with("compact"))
        {
            self.compact_confirmed = true;
        }
        match self.request.kind {
            Kind::Codex => {
                if let Some(error) = v.get("error").filter(|e| !e.is_null()) {
                    let message = codex_error(error, "RPC request failed");
                    if v["id"] == 2
                        && self.request.provider_id.is_some()
                        && lifecycle::recoverable_codex_resume(&message)
                    {
                        if self.request.settings.mono.is_some() {
                            return Err("The saved Mono Codex context could not be resumed. Retry to keep its saved context.".into());
                        }
                        self.request.provider_id = None;
                        return self.frame(json!({"id":1,"result":{}}), stdin);
                    }
                    return Err(message);
                }
                match v["id"].as_u64() {
                    Some(1) if v.get("result").is_some() => {
                        if !self.initialized {
                            write_json(stdin, json!({"method":"initialized"}))?;
                            self.initialized = true;
                        }
                        let (policy, sandbox, sandbox_policy, reviewer) = self.codex_access();
                        let mut params = json!({"cwd":self.request.cwd,"approvalPolicy":policy,"sandbox":sandbox,"sandboxPolicy":sandbox_policy,"approvalsReviewer":reviewer,
                            "developerInstructions":format!("You are the coding agent in zptah. Use the available tools to inspect and work in the supplied cwd. Do not ask the user to paste files or git output you can inspect yourself. Respect the selected access policy and request approval when required. {}", if self.request.settings.plan { "This is a planning turn: inspect and propose a plan without changing files." } else { "" })});
                        if let Some(instructions) = crate::visual_bridge::instructions(
                            &self.request.settings.environment,
                            false,
                        ) {
                            params["developerInstructions"] = format!(
                                "{}\n\n{instructions}",
                                params["developerInstructions"].as_str().unwrap_or_default()
                            )
                            .into();
                        }
                        if let Some(mono) = self
                            .request
                            .settings
                            .mono
                            .as_ref()
                            .filter(|_| !self.request.settings.text_only)
                        {
                            params["developerInstructions"] = format!(
                                "{}\n\n{}",
                                params["developerInstructions"].as_str().unwrap_or_default(),
                                crate::mono::browser::launch_instructions(
                                    mono,
                                    self.request.settings.browser_available,
                                    self.request.settings.browser_unavailable.as_deref()
                                )
                            )
                            .into();
                        }
                        if self.request.settings.mono.is_none() {
                            // A Mono's rules carry it already.
                            params["developerInstructions"] = format!(
                                "{} {}",
                                params["developerInstructions"]
                                    .as_str()
                                    .unwrap_or_default()
                                    .trim_end(),
                                crate::files::links::MENTION_RULE
                            )
                            .into();
                        }
                        if self.request.settings.text_only {
                            params["ephemeral"] = true.into();
                            params["developerInstructions"] = "Answer the supplied text request directly. Do not call tools or inspect the workspace.".into();
                        }
                        if let Some(model) = &self.request.model {
                            params["model"] = model.clone().into();
                        }
                        if let Some(tier) = self
                            .request
                            .settings
                            .service_tier
                            .as_deref()
                            .filter(|tier| *tier != "default")
                        {
                            params["serviceTier"] = tier.into();
                        }
                        let method = if let Some(id) = &self.request.provider_id {
                            params["threadId"] = id.clone().into();
                            // The app already owns its transcript. Resume the
                            // provider context without serializing its history.
                            params["excludeTurns"] = true.into();
                            "thread/resume"
                        } else {
                            "thread/start"
                        };
                        write_json(stdin, json!({"id":2,"method":method,"params":params}))?;
                    }
                    Some(2) if v.get("result").is_some() => {
                        let id = v["result"]["thread"]["id"]
                            .as_str()
                            .ok_or("Codex returned no thread id")?;
                        events.push(Event::SessionId(id.into()));
                        if let Some(model) = v["result"]["model"].as_str() {
                            events.push(Event::Model(model.into()));
                        }
                        if self.compact {
                            write_json(
                                stdin,
                                json!({"id":3,"method":"thread/compact/start","params":{"threadId":id}}),
                            )?;
                            return Ok(events);
                        }
                        let (policy, _, sandbox, reviewer) = self.codex_access();
                        let mut params = json!({"threadId":id,"input":self.request.codex_input(),
                            "approvalPolicy":policy,"sandboxPolicy":sandbox,"approvalsReviewer":reviewer});
                        if let Some(effort) = &self.request.settings.effort {
                            params["effort"] = effort.clone().into();
                        }
                        if self.request.settings.fast {
                            params["serviceTier"] = "fast".into();
                        }
                        if let Some(tier) = self
                            .request
                            .settings
                            .service_tier
                            .as_deref()
                            .filter(|tier| *tier != "default")
                        {
                            params["serviceTier"] = tier.into();
                        }
                        if self.request.settings.plan {
                            params["sandboxPolicy"] = json!({"type":"readOnly"});
                            if self.request.settings.operator
                                || self.request.settings.operator_enabled
                                || self.request.settings.orchestrator
                            {
                                params["sandboxPolicy"]["networkAccess"] = true.into();
                            }
                            params["approvalPolicy"] = "never".into();
                        }
                        if let Some(model) = self
                            .request
                            .model
                            .as_deref()
                            .or_else(|| v["result"]["model"].as_str())
                        {
                            params["collaborationMode"] = json!({"mode": if self.request.settings.plan { "plan" } else { "default" }, "settings":{"model":model,"reasoning_effort":self.request.settings.effort,"developer_instructions":null}});
                        }
                        if let Some(model) = &self.request.model {
                            params["model"] = model.clone().into();
                        }
                        write_json(stdin, json!({"id":3,"method":"turn/start","params":params}))?;
                    }
                    _ => {}
                }
                let p = &v["params"];
                match v["method"].as_str().unwrap_or("") {
                    "thread/tokenUsage/updated" => {
                        let usage = &p["tokenUsage"];
                        events.push(Event::Context {
                            used: usage["last"]["totalTokens"].as_u64(),
                            window: usage["modelContextWindow"].as_u64().filter(|w| *w > 0),
                        });
                        let total = usage["total"]["totalTokens"].as_u64().unwrap_or(0);
                        if usage["last"].is_object() && (total == 0 || total != self.usage_total) {
                            self.usage_total = total;
                            let last = &usage["last"];
                            self.metrics.input_tokens += last["inputTokens"].as_u64().unwrap_or(0);
                            self.metrics.output_tokens +=
                                last["outputTokens"].as_u64().unwrap_or(0);
                            self.metrics.cache_read_tokens +=
                                last["cachedInputTokens"].as_u64().unwrap_or(0);
                            self.metrics.cache_write_tokens +=
                                last["cacheWriteInputTokens"].as_u64().unwrap_or(0);
                            if (last.get("cachedInputTokens").is_some()
                                || last.get("cacheWriteInputTokens").is_some())
                                && self.metrics.input_tokens > 0
                            {
                                self.metrics.cache_hit_percent = Some(
                                    self.metrics.cache_read_tokens as f64
                                        / (self.metrics.input_tokens
                                            + self.metrics.cache_write_tokens)
                                            as f64
                                        * 100.,
                                );
                            }
                            if self.metrics.reported() {
                                events.push(Event::Metrics(self.metrics));
                            }
                        }
                    }
                    "item/agentMessage/delta" => {
                        self.text(
                            p["itemId"].as_str().unwrap_or("assistant"),
                            p["delta"].as_str().unwrap_or(""),
                            false,
                            &mut events,
                        );
                    }
                    "item/completed" if p["item"]["type"] == "agentMessage" => {
                        self.text(
                            p["item"]["id"].as_str().unwrap_or("assistant"),
                            p["item"]["text"].as_str().unwrap_or(""),
                            true,
                            &mut events,
                        );
                    }
                    "item/started" if p["item"]["type"] == "agentMessage" => {}
                    "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                        events.push(Event::Reasoning(p["delta"].as_str().unwrap_or("").into()));
                        events.push(Event::Status("Thinking…".into()));
                    }
                    "item/started" | "item/completed" => {
                        if v["method"] == "item/started" && self.codex_stops_ardia(&p["item"]) {
                            // Codex announces a command before it asks about it, so the turn
                            // stops in every access mode. Where Codex runs it without asking
                            // (full access) this is best effort: the process is already
                            // starting and a short call may complete before the interrupt
                            // lands. Where it asks, the approval request is declined too.
                            let status = if let (Some(thread), Some(turn)) =
                                (&self.request.provider_id, &self.active_turn)
                            {
                                write_json(
                                    stdin,
                                    json!({"id":"native-interrupt-ardia","method":"turn/interrupt","params":{"threadId":thread,"turnId":turn}}),
                                )?;
                                if let Some(id) = p["item"]["id"].as_str() {
                                    self.ardia_stopped.insert(id.into());
                                }
                                crate::mono::browser::ardia::shell::CODEX_REFUSAL
                            } else {
                                // Not expected after `turn/started`; say so rather than claim a stop.
                                crate::mono::browser::ardia::shell::CODEX_UNSTOPPED
                            };
                            events.push(Event::Status(status.into()));
                        }
                        self.codex_tool(&p["item"], v["method"] == "item/completed", &mut events)
                    }
                    "thread/compacted" if self.active_compaction.is_some() => {
                        self.compaction(None, ToolState::Completed, &mut events);
                    }
                    "item/commandExecution/outputDelta" => {
                        let id = p["itemId"].as_str().unwrap_or("");
                        let tool = self
                            .tools
                            .entry(id.into())
                            .or_insert_with(|| ToolCall::new(id, "commandExecution"));
                        tool.append_output(p["delta"].as_str().unwrap_or(""));
                        events.push(Event::Tool(tool.clone()));
                    }
                    "turn/completed" | "turn/aborted" => {
                        let status = p["turn"]["status"].as_str().unwrap_or("completed");
                        if status == "failed" {
                            return Err(codex_error(&p["turn"]["error"], "Codex turn failed"));
                        }
                        let interrupted =
                            matches!(status, "interrupted" | "cancelled" | "canceled")
                                || v["method"] == "turn/aborted";
                        for item in p["turn"]["items"].as_array().into_iter().flatten() {
                            if interrupted && item["type"] == "contextCompaction" {
                                // An aborted turn can include its unfinished
                                // compaction item in the final snapshot.
                                continue;
                            }
                            self.codex_tool(item, true, &mut events);
                        }
                        if interrupted {
                            for tool in self
                                .tools
                                .values_mut()
                                .filter(|tool| tool.state == ToolState::Running)
                            {
                                tool.state = ToolState::Cancelled;
                                events.push(Event::Tool(tool.clone()));
                            }
                        }
                        events.push(Event::Done);
                        self.done = true;
                    }
                    "error" if p["willRetry"] != true => {
                        return Err(codex_error(&p["error"], "Codex stream error"));
                    }
                    "error" => {
                        events.push(Event::Status(codex_error(
                            &p["error"],
                            "Codex is reconnecting…",
                        )));
                    }
                    "mcpServer/elicitation/request" => {
                        self.codex_elicitation(v["id"].clone(), p.clone(), &mut events, stdin)?
                    }
                    "item/tool/requestUserInput" => {
                        self.question(v["id"].clone(), "codex", p.clone(), &mut events, stdin)?
                    }
                    method
                        if v.get("id").is_some()
                            && (method.ends_with("/requestApproval")
                                || matches!(
                                    method,
                                    "execCommandApproval" | "applyPatchApproval"
                                )) =>
                    {
                        let detail = p["command"]
                            .as_str()
                            .or(p["reason"].as_str())
                            .map(str::to_owned)
                            .unwrap_or_default();
                        self.approval(
                            v["id"].clone(),
                            method,
                            p.clone(),
                            detail,
                            stdin,
                            &mut events,
                        )?;
                    }
                    method if v.get("id").is_some() && !method.is_empty() => {
                        // No approval UX in this gate: resolve every server request promptly.
                        write_json(
                            stdin,
                            json!({"id":v["id"],"error":{"code":-32601,"message":format!("Unsupported method: {method}")}}),
                        )?;
                        events.push(Event::Status(format!(
                            "Unsupported Codex request: {method}"
                        )));
                    }
                    _ => {}
                }
            }
            Kind::Claude => {
                if let Some(id) = v["session_id"].as_str() {
                    events.push(Event::SessionId(id.into()));
                }
                if let Some(model) = v["model"].as_str().filter(|_| v["type"] == "system") {
                    events.push(Event::Model(model.into()));
                }
                match v["type"].as_str().unwrap_or("") {
                    "rate_limit_event" if v["parent_tool_use_id"].is_null() => {
                        self.claude_usage_limit =
                            crate::usage::Limit::from_claude_info(&v["rate_limit_info"]);
                    }
                    "control_response" if v["response"]["request_id"] == "native-init" => {
                        self.claude_prompt(stdin)?;
                    }
                    "stream_event" => {
                        let e = &v["event"];
                        if e["type"] == "message_start" {
                            self.claude_message += 1;
                            self.claude_tools.clear();
                        }
                        if e["type"] == "content_block_start"
                            && e["content_block"]["type"] == "tool_use"
                        {
                            let block = &e["content_block"];
                            let id = block["id"].as_str().unwrap_or("");
                            let tool = ToolCall::new(id, block["name"].as_str().unwrap_or("Tool"));
                            self.claude_tools.insert(
                                e["index"].as_u64().unwrap_or(0),
                                (id.into(), String::new()),
                            );
                            self.tools.insert(id.into(), tool.clone());
                            events.push(Event::Tool(tool));
                        }
                        if e["type"] == "content_block_delta"
                            && e["delta"]["type"] == "input_json_delta"
                        {
                            // Like the desktop adapter, keep the last input that
                            // parses; a half-streamed object is not shown.
                            if let Some((id, partial)) =
                                self.claude_tools.get_mut(&e["index"].as_u64().unwrap_or(0))
                            {
                                partial.push_str(e["delta"]["partial_json"].as_str().unwrap_or(""));
                                let parsed = serde_json::from_str::<Value>(partial)
                                    .is_ok_and(|value| value.is_object());
                                if let Some(tool) =
                                    self.tools.get_mut(id.as_str()).filter(|_| parsed)
                                {
                                    tool.input = partial.clone();
                                    events.push(Event::Tool(tool.clone()));
                                }
                            }
                        }
                        if e["type"] == "content_block_delta"
                            && e["delta"]["type"] == "thinking_delta"
                        {
                            events.push(Event::Reasoning(
                                e["delta"]["thinking"].as_str().unwrap_or("").into(),
                            ));
                        }
                        if e["type"] == "content_block_delta" && e["delta"]["type"] == "text_delta"
                        {
                            self.text(
                                &self.claude_message.to_string(),
                                e["delta"]["text"].as_str().unwrap_or(""),
                                false,
                                &mut events,
                            );
                        }
                    }
                    "assistant" => {
                        if let Some(error) = v["error"].as_str() {
                            return Err(self.claude_error(error, &v));
                        }
                        if v["parent_tool_use_id"].is_null() {
                            if let Some(used) = crate::context::claude_used(&v["message"]["usage"])
                            {
                                events.push(Event::Context {
                                    used: Some(used),
                                    window: None,
                                });
                            }
                        }
                        for block in v["message"]["content"].as_array().into_iter().flatten() {
                            if block["type"] == "tool_use" {
                                let id = block["id"].as_str().unwrap_or("");
                                let tool = self.tools.entry(id.into()).or_insert_with(|| {
                                    ToolCall::new(id, block["name"].as_str().unwrap_or("Tool"))
                                });
                                tool.input = serde_json::to_string_pretty(&block["input"])
                                    .unwrap_or_default();
                                tool.refresh_agent_input();
                                events.push(Event::Tool(tool.clone()));
                            }
                        }
                        let text = v["message"]["content"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter(|b| b["type"] == "text")
                            .filter_map(|b| b["text"].as_str())
                            .collect::<String>();
                        self.text(&self.claude_message.to_string(), &text, true, &mut events);
                    }
                    "user" => {
                        for block in v["message"]["content"].as_array().into_iter().flatten() {
                            if block["type"] == "tool_result" {
                                // A background Agent's launch receipt is not its final report.
                                if block["is_error"] != true
                                    && block["tool_use_id"].as_str().is_some_and(|id| {
                                        self.activities.background_calls.contains(id)
                                    })
                                {
                                    continue;
                                }
                                if let Some(tool) = block["tool_use_id"]
                                    .as_str()
                                    .and_then(|id| self.tools.get_mut(id))
                                {
                                    tool.output = block["content"]
                                        .as_str()
                                        .map(str::to_owned)
                                        .unwrap_or_else(|| {
                                            block["content"]
                                                .as_array()
                                                .into_iter()
                                                .flatten()
                                                .filter_map(|b| b["text"].as_str())
                                                .collect::<Vec<_>>()
                                                .join("\n")
                                        });
                                    tool.bound_output();
                                    tool.state = if block["is_error"] == true {
                                        ToolState::Failed
                                    } else {
                                        ToolState::Completed
                                    };
                                    events.push(Event::Tool(tool.clone()));
                                }
                            }
                        }
                    }
                    "result" if claude_turn_result(&v) => {
                        if self.compact && !self.compact_confirmed && v["is_error"] != true {
                            return Err("Claude Code did not confirm context compaction".into());
                        }
                        let usage = &v["usage"];
                        let input = usage["input_tokens"].as_u64().unwrap_or(0);
                        let output = usage["output_tokens"].as_u64().unwrap_or(0);
                        let read = usage["cache_read_input_tokens"].as_u64().unwrap_or(0);
                        let write = usage["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                        let metrics = TurnMetrics {
                            input_tokens: input,
                            output_tokens: output,
                            cache_read_tokens: read,
                            cache_write_tokens: write,
                            cache_hit_percent: ((usage.get("cache_read_input_tokens").is_some()
                                || usage.get("cache_creation_input_tokens").is_some())
                                && input + read + write > 0)
                                .then(|| read as f64 / (input + read + write) as f64 * 100.),
                        };
                        if metrics.reported() {
                            events.push(Event::Metrics(metrics));
                        }
                        let last = v["usage"]["iterations"]
                            .as_array()
                            .and_then(|iterations| iterations.last())
                            .unwrap_or(&v["usage"]);
                        let used = crate::context::claude_used(last);
                        let window = v["modelUsage"]
                            .as_object()
                            .into_iter()
                            .flat_map(|models| models.values())
                            .filter_map(|model| model["contextWindow"].as_u64())
                            .filter(|w| *w > 0)
                            .max();
                        if used.is_some() || window.is_some() {
                            events.push(Event::Context { used, window });
                        }
                        if v["is_error"] == true {
                            let error = v["result"]
                                .as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| v["errors"].to_string());
                            return Err(self.claude_error(&error, &v));
                        }
                        // Some versions omit partial/assistant frames in simple turns.
                        if !self.begun {
                            self.text(
                                &self.claude_message.to_string(),
                                v["result"].as_str().unwrap_or(""),
                                true,
                                &mut events,
                            );
                        }
                        self.claude_result_seen = true;
                        // The queued prompt's run starts right after this result. The
                        // deadline only guards against a steer the CLI never picks up.
                        if !self.claude_unstarted_steers.is_empty() {
                            self.claude_resume_at = Some(Instant::now() + claude_resume_wait());
                        }
                        if self.activities.claude_background.is_empty()
                            && self.activities.claude_pending.is_empty()
                            && self.claude_resume_at.is_none()
                        {
                            events.extend(self.goal_finish());
                            events.push(Event::Done);
                            self.done = true;
                        } else if self.claude_unstarted_steers.is_empty() {
                            events.push(Event::Status("Waiting for background tasks…".into()));
                        }
                    }
                    // A limit reported for the replay must not carry over to the real turn.
                    "result" => self.claude_usage_limit = None,
                    "control_request" => {
                        let request = &v["request"];
                        if request["subtype"] == "can_use_tool" {
                            if request["tool_name"] == "AskUserQuestion" {
                                self.question(
                                    v["request_id"].clone(),
                                    "claude",
                                    request.clone(),
                                    &mut events,
                                    stdin,
                                )?;
                                return Ok(events);
                            }
                            let detail =
                                serde_json::to_string_pretty(&request["input"]).unwrap_or_default();
                            self.approval(
                                v["request_id"].clone(),
                                "claude",
                                request.clone(),
                                detail,
                                stdin,
                                &mut events,
                            )?;
                        } else {
                            write_json(
                                stdin,
                                json!({"type":"control_response","response":{"subtype":"error","request_id":v["request_id"],"error":"Unsupported host request"}}),
                            )?;
                        }
                    }
                    _ => {}
                }
            }
            kind if kind.is_pi() => events.extend(self.pi_frame(v, stdin)?),
            _ => events.extend(self.acp_frame(v, stdin)?),
        }
        Ok(events)
    }
    fn approval(
        &mut self,
        wire: Value,
        kind: &str,
        request: Value,
        detail: String,
        stdin: &mut impl Write,
        events: &mut Vec<Event>,
    ) -> Result<(), String> {
        let id = wire.to_string();
        let title = if kind == "claude" {
            format!("Allow {}?", request["tool_name"].as_str().unwrap_or("tool"))
        } else if kind.contains("fileChange") || kind == "applyPatchApproval" {
            "Allow file changes?".into()
        } else if kind.contains("permissions") {
            "Allow additional permissions?".into()
        } else {
            "Allow this command?".into()
        };
        let mut detail =
            if let Some(tool) = request["itemId"].as_str().and_then(|id| self.tools.get(id)) {
                let detail = if detail.is_empty() {
                    tool.summary().1
                } else {
                    detail
                };
                if tool.output.is_empty() {
                    detail
                } else {
                    format!("{detail}\n\n{}", tool.output)
                }
            } else {
                detail
            };
        if detail.is_empty() {
            detail = request
                .get("permissions")
                .and_then(|p| serde_json::to_string_pretty(p).ok())
                .unwrap_or_else(|| "The agent is requesting permission to continue.".into());
        }
        let ardia = self.codex_stops_ardia(&request);
        // The turn was already stopped for this item with its status; the decline stays silent.
        let announced = ardia
            && ["itemId", "callId"]
                .iter()
                .filter_map(|key| request[*key].as_str())
                .any(|id| self.ardia_stopped.contains(id));
        self.approvals
            .insert(id.clone(), (wire, kind.into(), request));
        if ardia {
            // Never allowed, whatever the access mode or the user would answer.
            if !announced {
                events.push(Event::Status(
                    crate::mono::browser::ardia::shell::CODEX_REFUSAL.into(),
                ));
            }
            return self.respond(
                Control {
                    id,
                    decision: Decision::Deny,
                },
                stdin,
            );
        }
        if self.request.settings.plan || self.request.settings.access == AccessMode::ReadOnly {
            return self.respond(
                Control {
                    id,
                    decision: Decision::Deny,
                },
                stdin,
            );
        }
        let file_change = kind.contains("fileChange") || kind == "applyPatchApproval";
        let permissions = kind.contains("permissions");
        if self.request.settings.access == AccessMode::FullAccess
            || (self.request.kind == Kind::Codex
                && self.request.settings.access == AccessMode::AutoAcceptEdits
                && file_change)
            || (self.request.kind == Kind::Codex
                && permissions
                && matches!(
                    self.request.settings.access,
                    AccessMode::Auto | AccessMode::AutoAcceptEdits
                ))
        {
            return self.respond(
                Control {
                    id,
                    decision: Decision::Allow,
                },
                stdin,
            );
        }
        // Claude's card offers the session answer only when it would remember something.
        let can_remember = if kind == "claude" {
            self.approvals.get(&id).is_some_and(|(_, _, request)| {
                !claude_permissions::session_updates(request, &self.request.cwd).is_empty()
            })
        } else {
            self.request.kind != Kind::Codex && !file_change
        };
        let risk = self
            .approvals
            .get(&id)
            .map_or(Risk::High, |(_, kind, request)| {
                if kind == "claude" {
                    crate::approval_risk::claude(request, &self.request.cwd)
                } else {
                    let item = request["itemId"]
                        .as_str()
                        .and_then(|item| self.tools.get(item))
                        .map(|tool| tool.input.as_str());
                    crate::approval_risk::codex(kind, request, item, &self.request.cwd)
                }
            });
        events.push(Event::Approval(Approval {
            id,
            title,
            detail,
            can_remember,
            can_allow_once: true,
            risk,
        }));
        Ok(())
    }
    fn respond(&mut self, control: Control, stdin: &mut impl Write) -> Result<(), String> {
        if matches!(control.decision, Decision::KeepOpen) {
            if let Some((_, _, _, question)) = self.questions.get_mut(&control.id) {
                question.auto_resolve_at = None;
            }
            return Ok(());
        }
        if let Some((wire, kind, request, mut question)) = self.questions.remove(&control.id) {
            if self.visible_question.as_deref() == Some(control.id.as_str()) {
                self.visible_question = None;
            }
            if kind == "codex-async" {
                if let Decision::Answer(answers) = &control.decision {
                    let text = question
                        .items
                        .iter()
                        .zip(answers)
                        .filter(|(_, a)| !a.is_empty())
                        .map(|(q, a)| format!("{}\n{}", q.prompt, a.join("\n")))
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    if !text.is_empty() && request["turnId"].as_str() == self.active_turn.as_deref()
                    {
                        question.auto_resolve_at = None;
                        let id = format!("native-answer-{}-{}", question.id, crate::time::now_ms());
                        write_json(
                            stdin,
                            json!({"id":id,"method":"turn/steer","params":{"threadId":request["threadId"],"expectedTurnId":request["turnId"],"input":[{"type":"text","text":text}]}}),
                        )?;
                        self.async_answers
                            .insert(id, (wire, kind, request, question));
                    }
                }
                return Ok(());
            }
            return questions::respond(stdin, wire, &kind, &request, &question, control.decision);
        }
        let Some((wire, kind, request)) = self.approvals.remove(&control.id) else {
            return Ok(());
        };
        let allow = matches!(control.decision, Decision::Allow | Decision::Session);
        let session = matches!(control.decision, Decision::Session);
        if kind == "acp" {
            return acp::respond(stdin, wire, &request, control.decision);
        }
        if kind == "codex-mcp" {
            return write_json(
                stdin,
                json!({"id":wire,"result":{"action":if allow {"accept"} else {"decline"},"content":if allow {request["nativeContent"].clone()} else {Value::Null},"_meta":null}}),
            );
        }
        if kind == "pi" {
            return write_json(
                stdin,
                json!({"type":"extension_ui_response","id":wire,"confirmed":allow,"cancelled":!allow}),
            );
        }
        if kind == "claude" {
            let mut response = if allow {
                json!({"behavior":"allow","updatedInput":request["input"]})
            } else {
                json!({"behavior":"deny","message":"Denied by the user"})
            };
            if session && allow {
                let updates = claude_permissions::session_updates(&request, &self.request.cwd);
                if !updates.is_empty() {
                    self.holds_rules = true;
                    if let Some(grant) = self.grant {
                        let request = &self.request;
                        grant.remember(&request.cwd, request.settings.access, &updates);
                    }
                    response["updatedPermissions"] = updates.into();
                }
            }
            write_json(
                stdin,
                json!({"type":"control_response","response":{"subtype":"success","request_id":wire,"response":response}}),
            )
        } else {
            let result = if kind.contains("permissions") {
                json!({"permissions": if allow { request["permissions"].clone() } else { json!({}) }, "scope":if self.request.settings.access == AccessMode::FullAccess { "session" } else { "turn" }})
            } else if kind == "execCommandApproval" || kind == "applyPatchApproval" {
                json!({"decision":if !allow { "denied" } else if session { "approved_for_session" } else { "approved" }})
            } else {
                json!({"decision":if !allow { "decline" } else { "accept" }})
            };
            write_json(stdin, json!({"id":wire,"result":result}))
        }
    }
    /// Whether a Mono's Codex run must refuse this approval request or `commandExecution` item:
    /// it runs `ardia` in a shell, which skips the browser gate.
    fn codex_stops_ardia(&self, item: &Value) -> bool {
        self.request.kind == Kind::Codex
            && self.request.settings.mono.is_some()
            && !self.request.settings.text_only
            && (item.get("type").is_none() || item["type"] == "commandExecution")
            && crate::mono::browser::ardia::shell::codex_item_runs_ardia(item)
    }
    fn codex_tool(&mut self, item: &Value, completed: bool, events: &mut Vec<Event>) {
        let name = item["type"].as_str().unwrap_or("");
        if name == "contextCompaction" {
            self.compaction(
                item["id"].as_str(),
                if completed {
                    ToolState::Completed
                } else {
                    ToolState::Running
                },
                events,
            );
            return;
        }
        if !matches!(
            name,
            "commandExecution" | "fileChange" | "mcpToolCall" | "webSearch" | "dynamicToolCall"
        ) {
            return;
        }
        let id = item["id"].as_str().unwrap_or("");
        let tool = self
            .tools
            .entry(id.into())
            .or_insert_with(|| ToolCall::new(id, name));
        tool.name = item["tool"].as_str().unwrap_or(name).to_owned();
        if name == "mcpToolCall" {
            tool.name = format!("{}:{}", item["server"].as_str().unwrap_or("mcp"), tool.name);
        }
        let previous_input = tool.input.clone();
        tool.input = item["command"]
            .as_str()
            .or_else(|| item["query"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                serde_json::to_string_pretty(
                    item.get("arguments")
                        .or_else(|| item.get("changes"))
                        .unwrap_or(&Value::Null),
                )
                .unwrap_or_default()
            });
        if name == "commandExecution" {
            // Keep argv and parsed provider metadata intact. Presentation unwraps
            // recognized launchers without changing the recorded execution.
            let previous = serde_json::from_str::<Value>(&previous_input).ok();
            let mut input = previous
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
            for field in [
                "command",
                "commandActions",
                "parsed_cmd",
                "parsedCmd",
                "cwd",
                "exitCode",
                "durationMs",
            ] {
                if let Some(value) = item.get(field) {
                    input[field] = value.clone();
                }
            }
            tool.input = input.to_string();
        }
        if let Some(changes) = item["changes"].as_array().filter(|_| name == "fileChange") {
            tool.input = json!({
                "path": changes.first().and_then(|c| c["path"].as_str()).unwrap_or("Files"),
                "paths": changes.iter().filter_map(|c| c["path"].as_str()).collect::<Vec<_>>(),
                // Read by `approval_risk::codex`.
                "movePaths": changes.iter().filter_map(|c| {
                    c["kind"]["move_path"].as_str().or(c["kind"]["movePath"].as_str())
                }).collect::<Vec<_>>(),
                "unnamed": changes.iter().any(|c| {
                    let moved = [&c["kind"]["move_path"], &c["kind"]["movePath"]];
                    !c["path"].is_string()
                        || moved.iter().any(|to| !to.is_null() && !to.is_string())
                }),
                "deletes": changes.iter().any(|c| {
                    c["kind"] == "delete" || c["kind"]["type"] == "delete"
                }),
            })
            .to_string();
            tool.output = changes
                .iter()
                .map(|c| {
                    format!(
                        "{}\n{}",
                        c["path"].as_str().unwrap_or(""),
                        c["diff"].as_str().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        if let Some(output) = item["aggregatedOutput"]
            .as_str()
            .or_else(|| item["output"].as_str())
        {
            tool.output = output.to_owned();
        } else if let Some(result) = item.get("result") {
            tool.output = serde_json::to_string_pretty(result).unwrap_or_default();
        }
        tool.bound_output();
        tool.state = match item["status"].as_str().unwrap_or(if completed {
            "completed"
        } else {
            "inProgress"
        }) {
            "completed" => ToolState::Completed,
            "failed" | "declined" => ToolState::Failed,
            "cancelled" | "canceled" | "interrupted" | "aborted" => ToolState::Cancelled,
            _ => ToolState::Running,
        };
        if item["exitCode"].as_i64().is_some_and(|code| code != 0) {
            tool.state = ToolState::Failed;
        }
        events.push(Event::Tool(tool.clone()));
    }
}

/// Stream at bounded memory cost. `emit` implements backpressure and must observe
/// cancellation while waiting for the viewport. Errors are returned after reaping.
pub fn run(
    request: Request,
    cancel: Arc<AtomicBool>,
    emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<(), String> {
    run_with_controls(request, cancel, None, emit)
}
pub fn run_with_controls(
    request: Request,
    cancel: Arc<AtomicBool>,
    controls: Option<mpsc::Receiver<Control>>,
    emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<(), String> {
    run_process(request, cancel, controls, false, emit).map(|_| ())
}

/// A bounded, separate conversation for titles and other background text work.
/// Never resume the user's conversation or inherit its app capabilities/tools.
pub fn run_text(request: Request, cancel: Arc<AtomicBool>) -> Result<String, String> {
    run_text_inner(request, Vec::new(), None, cancel)
}

/// Like [`run_text`], with the effort the caller chose (a workflow's decision model) instead of
/// the default one.
pub fn run_text_with_effort(
    request: Request,
    effort: Option<String>,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    run_text_inner(request, Vec::new(), effort, cancel)
}

/// Like [`run_text`], but attaches `images` to the one prompt. Still a separate text-only,
/// read-only conversation without tools; a model that cannot read images fails the call.
pub fn run_text_with_images(
    request: Request,
    images: Vec<PathBuf>,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    run_text_inner(request, images, None, cancel)
}

fn run_text_inner(
    mut request: Request,
    attachments: Vec<PathBuf>,
    effort: Option<String>,
    cancel: Arc<AtomicBool>,
) -> Result<String, String> {
    request.provider_id = None;
    request.settings = Settings {
        account: request.settings.account.clone(),
        text_only: true,
        access: AccessMode::ReadOnly,
        effort: effort.or_else(|| (request.kind == Kind::Codex).then(|| "low".into())),
        attachments,
        ..Default::default()
    };
    let mut output = String::new();
    run(request, cancel, |events| {
        for event in events {
            match event {
                Event::Text(text) if output.len() + text.len() <= 64 * 1024 => {
                    output.push_str(&text)
                }
                Event::Text(_) => return Err("Background text response exceeded its limit".into()),
                Event::Tool(tool) if tool.is_compaction() => {}
                Event::Tool(_) | Event::Approval(_) | Event::Question(_) => {
                    return Err(
                        "Background text request attempted to use tools or request input".into(),
                    );
                }
                _ => {}
            }
        }
        Ok(())
    })?;
    Ok(output)
}

pub(crate) fn catalog_for(kind: Kind, account: crate::accounts::Profile) -> Result<Value, String> {
    let binary = resolve(kind).ok_or_else(|| kind.unavailable_hint())?;
    let cwd = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or(std::env::current_dir().map_err(|e| e.to_string())?);
    run_process(
        Request {
            kind,
            binary,
            cwd,
            prompt: String::new(),
            provider_id: None,
            model: None,
            settings: Settings {
                account,
                access: AccessMode::ReadOnly,
                ..Default::default()
            },
        },
        Arc::new(AtomicBool::new(false)),
        None,
        true,
        |_| Ok(()),
    )?
    .ok_or_else(|| format!("{} returned no model catalog", kind.label()))
}

/// How much skipped non-JSON stdout is kept for error messages.
const SKIPPED_TAIL_BYTES: usize = 2048;

/// Providers whose errors say what the process printed (stderr and skipped stdout). Opt-in, so
/// the errors of the other providers stay as they are.
fn shows_output(kind: Kind) -> bool {
    kind == Kind::Antigravity
}

/// `error` ended with a sentence, followed by the bounded process output when there is any.
fn with_output(mut error: String, stderr: &[u8], skipped: &[u8]) -> String {
    let mut output = String::from_utf8_lossy(stderr).trim().to_owned();
    let printed = String::from_utf8_lossy(skipped);
    if !printed.trim().is_empty() {
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(printed.trim());
    }
    if !output.is_empty() {
        if !error.trim_end().ends_with(['.', '!', '?']) {
            error.push('.');
        }
        error.push_str(&format!(" Output: {}", last_bytes(&output, 1024)));
    }
    error
}

/// The last `limit` bytes of `text`, cut on a character boundary.
fn last_bytes(text: &str, limit: usize) -> &str {
    let mut start = text.len().saturating_sub(limit);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

fn run_process(
    request: Request,
    cancel: Arc<AtomicBool>,
    controls: Option<mpsc::Receiver<Control>>,
    probe: bool,
    emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<Option<Value>, String> {
    run_operation(request, cancel, controls, probe, false, false, emit)
}

/// The Claude MCP config as a private file (created 0600), for `--mcp-config <path>`. The servers
/// carry the browser gate's bearer token and argv is readable by other users.
fn write_mcp_config(
    servers: &serde_json::Map<String, Value>,
) -> Result<tempfile::NamedTempFile, String> {
    use std::io::Write as _;
    let fail = |e: std::io::Error| format!("Could not write the MCP config: {e}");
    let mut file = tempfile::Builder::new()
        .prefix("zptah-mcp-")
        .suffix(".json")
        .tempfile()
        .map_err(fail)?;
    file.write_all(json!({"mcpServers": servers}).to_string().as_bytes())
        .and_then(|_| file.flush())
        .map_err(fail)?;
    Ok(file)
}

/// The tools a Claude ReadOnly run may use without asking. Shared by every ReadOnly caller,
/// the unattended nightly check included.
const CLAUDE_READ_ONLY_ALLOWED: &str = "Read,Glob,Grep,Bash(git status *),Bash(git diff *),Bash(git log *),Bash(git show *),Bash(pwd),Bash(ls *),Bash(rg *)";
/// Flags of the allowed commands that write files or run programs. Claude Code applies deny
/// rules before allow rules and its `*` matches any characters, so each rule matches the flag
/// anywhere in the command, joined (`--output=f`) or separate (`--output f`):
/// - `rg --pre <cmd>` runs a program per searched file (`--pre-glob` only narrows it).
/// - `git --output <file>` writes the diff to a file; git rejects abbreviated long options
///   here, but `--out` covers them anyway.
/// - `rg --hostname-bin <cmd>` (ripgrep 14+) runs a program to learn the host name when
///   `--hyperlink-format` uses `{host}`.
/// - `git --ext-diff` runs the configured external diff program, `--textconv` the configured
///   text conversion filters. Both are already on by default for `git diff`/`log`/`show`, so
///   these two rules only stop an explicit flag: the real protection is that a ReadOnly run
///   cannot set `diff.external` or a textconv driver (no `git -c` or `git config` is allowed).
///   Do not rely on these rules alone.
///
/// Codex needs no list: its ReadOnly runs use the `readOnly` sandbox, enforced by the OS.
const CLAUDE_READ_ONLY_DENIED: &str =
    "Bash(rg *--pre*),Bash(rg *--hostname-bin*),Bash(git *--out*),Bash(git *--ext-diff*),Bash(git *--textconv*)";

/// The user clicked a choice a Mono wrote: their action, not their words.
fn is_choice(message_id: Option<&str>) -> bool {
    message_id.is_some_and(|id| id.starts_with(crate::mono::CHOICE_ID))
}
/// Whether a person typed the message that starts this run. Slack, schedules, workflows, other
/// Monos and the app never do.
fn owner_typed(settings: &Settings) -> bool {
    settings.attended
        && !settings.automated
        && !settings.internal_message
        && !is_choice(settings.mono_message_id.as_deref())
}
/// Notes what a person typed for this run of a Mono's conversation, until it ends.
fn owner_run(settings: &Settings) -> Option<crate::mono::owner_words::Run> {
    settings.mono.as_ref()?;
    let conversation = settings
        .environment
        .get("MONOCODE_APP_SESSION")?
        .parse()
        .ok()?;
    let words = settings.user_prompt.as_deref();
    Some(crate::mono::owner_words::begin(
        conversation,
        words.filter(|_| owner_typed(settings)),
    ))
}
/// Whether a person can answer a Mono's browser card in this run: not in a plan run, at read-only
/// access or without controls. Auto and Full Access can: the cards exist because those modes never
/// ask on their own.
fn can_answer_browser_cards(has_controls: bool, settings: &Settings) -> bool {
    has_controls && !settings.plan && settings.access != AccessMode::ReadOnly
}

/// The Claude rule that keeps a Mono's shell from running `ardia`, for a launch whose browser
/// is not attached (an attached one carries it in `Runtime::claude_disallowed`).
pub(crate) fn unattached_shell_deny(settings: &Settings, attached: bool) -> Option<&'static str> {
    (!attached && settings.mono.is_some() && !settings.text_only)
        .then_some(crate::mono::browser::SHELL_DENY)
}

/// Why the Chief does not run on another harness: only Claude Code can drop every built-in tool
/// (`--tools ""`) and ignore the user's MCP servers (`--strict-mcp-config`). Codex keeps
/// `apply_patch` and the servers of the user's own config however its features are set.
pub const CHIEF_HARNESS_REFUSAL: &str =
    "The Chief runs on Claude Code only: no other harness can be limited to the app tool. Choose Claude Code in the Chief's settings.";

/// What limits a Chief's Claude run to the `app` tool: no built-in tool at all (no shell, file,
/// web, sub-agent or skill tool), no MCP server but the one the launch adds (`--strict-mcp-config`
/// also drops the servers a plugin brings, checked against Claude Code 2.1.332), no slash commands.
/// The MCP server and its allowlist entry are added by the launch as for any Mono.
/// The permission mode of a Chief run: `default`, the one of `AccessMode::Supervised`. A tool
/// that is not on the allowlist (only the app tool is) waits for the owner's approval.
pub const CHIEF_PERMISSION_MODE: &str = "default";

pub const CHIEF_CLAUDE_ARGS: [&str; 4] = [
    "--tools",
    "",
    "--strict-mcp-config",
    "--disable-slash-commands",
];

/// Resolves the Mono's browser once and records the outcome in the settings, so the rules the
/// provider gets agree with what the launch adds (the server, or the reason it is missing).
fn apply_browser(
    settings: &mut Settings,
    resolve: impl FnOnce(&crate::agent::MonoContext) -> crate::mono::browser::Attach,
) -> Option<crate::mono::browser::Runtime> {
    use crate::mono::browser::Attach;
    settings.browser_unavailable = None;
    let attach = settings
        .mono
        .as_ref()
        .filter(|mono| !settings.text_only && !mono.is_chief())
        .map_or(Attach::Off, resolve);
    if let Attach::Unavailable(reason) = &attach {
        settings.browser_unavailable = Some(reason.clone());
    }
    let runtime = attach.runtime();
    settings.browser_available = runtime.is_some();
    runtime
}

fn run_operation(
    mut request: Request,
    cancel: Arc<AtomicBool>,
    controls: Option<mpsc::Receiver<Control>>,
    probe: bool,
    compact: bool,
    command_probe: bool,
    mut emit: impl FnMut(Vec<Event>) -> Result<(), String>,
) -> Result<Option<Value>, String> {
    // Before the cancel check and any spawn: see `process::begin_turn`.
    let _turn = process::begin_turn();
    if cancel.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    if request.settings.mono.as_ref().is_some_and(|m| m.is_chief()) && request.kind != Kind::Claude
    {
        return Err(CHIEF_HARNESS_REFUSAL.into());
    }
    if let Some(refusal) = isolation_refusal(request.kind, &request.settings) {
        return Err(refusal);
    }
    // A Mono's shell command that runs `ardia` skips the browser gate: it is recorded in the audit.
    let mut shell_audit = crate::mono::browser::ardia::shell::ShellAudit::new(
        request.settings.mono.as_ref(),
        process::owner(),
    );
    let mut emit = move |events: Vec<Event>| {
        for event in &events {
            if let Event::Tool(tool) = event {
                shell_audit.see(tool);
            }
        }
        emit(events)
    };
    if request.kind == Kind::OpenCode {
        return opencode::run(request, cancel, controls, probe, compact, emit);
    }
    let claude_new_session = (request.kind == Kind::Claude
        && request.provider_id.is_none()
        && !request.settings.text_only)
        .then(lifecycle::claude_session_id);
    #[cfg(unix)]
    if std::env::var_os("MONOCODE_NATIVE_TRACE").is_some() {
        unsafe {
            let mut signals = std::mem::zeroed();
            libc::pthread_sigmask(libc::SIG_SETMASK, std::ptr::null(), &mut signals);
            eprintln!(
                "provider-launch sigchld_blocked={}",
                libc::sigismember(&signals, libc::SIGCHLD)
            );
        }
    }
    // The browser server is resolved once; the rules the provider gets agree with it.
    let browser = apply_browser(&mut request.settings, |mono| {
        crate::mono::browser::resolve(mono)
    });
    // Held until the run ends: dropping it tells the gate the run is over.
    let _browser_run = browser
        .as_ref()
        .and_then(crate::mono::browser::Runtime::attach_run);
    // Only what a person typed for this turn opens the app actions that wait for the owner's word.
    let owner_run = owner_run(&request.settings);
    // A run is one agent turn: the gate starts its taint and intent tracking from the user's own
    // request text, never from anything a page returns.
    if let Some(runtime) = &browser {
        // Never `request.prompt`: that is the assembled prompt (Mono context, attachments, note
        // bodies, earlier assistant text, handoff briefs) and can carry words the user never wrote.
        // An automation's stored prompt is the user's text (task words) but was not typed in this
        // turn: it never lifts a Stop, only a message the user typed does (spec section 9).
        runtime.begin_turn(
            request.settings.user_prompt.as_deref().unwrap_or(""),
            !request.settings.automated,
        );
        // Stricter: only what a person typed or sent themselves in this turn may ask for the tabs
        // of others to be closed. Slack, schedules, workflows, other Monos and the app never do.
        let typed = owner_typed(&request.settings);
        runtime.owner_words(request.settings.user_prompt.as_deref().filter(|_| typed));
        // The extension backend asks through its own cards (`mono::browser::trust::approval`):
        // nobody can answer one in a plan run, at read-only access or without controls.
        runtime.set_can_answer(can_answer_browser_cards(
            controls.is_some(),
            &request.settings,
        ));
    }
    let mut command = Command::new(&request.binary);
    // Holds the Claude MCP config file (it carries the gate's bearer token) until the run ends.
    let mut _mcp_config_file: Option<tempfile::NamedTempFile> = None;
    crate::scm::shell::apply_gui_env(&mut command);
    command.envs(&request.settings.environment);
    keep_claude_auto_compact_on(&mut command, &request);
    request.settings.account.apply(request.kind, &mut command)?;
    match request.kind {
        Kind::Codex | Kind::Claude => {
            _mcp_config_file = configure_cli(
                &mut command,
                &request,
                browser.as_ref(),
                claude_new_session.as_ref(),
            )?;
        }
        kind if kind.is_pi() => pi::configure(&mut command, &request, probe || command_probe),
        _ => acp::configure(&mut command, &request)?,
    }
    command
        .current_dir(if acp::legacy_antigravity(&request) {
            request.binary.parent().unwrap_or(&request.cwd)
        } else {
            &request.cwd
        })
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    process::isolate(&mut command);
    if cancel.load(Ordering::Relaxed) {
        return Err("Stopped".into());
    }
    let eligible = !probe && !command_probe && !request.settings.text_only;
    let grant = (!probe && !command_probe)
        .then(|| session_grants::scope(&request))
        .flatten();
    let cached = eligible
        .then(|| parked::take(&parked::key(&request)))
        .flatten()
        .and_then(|cached| {
            // Not reused: a process holding grants that were dropped since; one holding any
            // session rule for a turn no person started, which must ask as usual; and one
            // without some of the session's grants for a turn that should have them.
            // Compaction runs no tools.
            let protocol = &cached.protocol;
            let dropped = protocol.grant.is_some_and(|grant| !grant.current());
            let attended = request.settings.attended;
            let unfit = !compact
                && if attended {
                    protocol.lacks_grants
                        || (!protocol.holds_rules
                            && grant.is_some_and(|grant| {
                                !grant
                                    .frames(&request.cwd, request.settings.access)
                                    .is_empty()
                            }))
                } else {
                    protocol.holds_rules
                };
            if dropped || unfit {
                thread::spawn(move || drop(cached));
                None
            } else {
                Some(cached)
            }
        });
    let (mut wire, mut protocol, warm) = if let Some(cached) = cached {
        let mut protocol = Protocol::new(request);
        protocol.acp = cached.protocol.acp;
        protocol.pi = cached.protocol.pi;
        protocol.previous_turn = cached.protocol.active_turn;
        protocol.holds_rules = cached.protocol.holds_rules;
        protocol.lacks_grants = cached.protocol.lacks_grants;
        (cached.wire, protocol, true)
    } else {
        if eligible {
            // A new process supersedes older warm launch configurations and
            // any cancelled process still draining for this provider binding.
            parked::discard_session(&request);
        }
        (
            parked::Wire::spawn(&mut command, &request)?,
            Protocol::new(request),
            false,
        )
    };
    let rx = &wire.rx;
    let tail = &wire.tail;
    let mut stdin = &mut wire.stdin;
    let mut pending = Vec::new();
    if let Some(id) = claude_new_session {
        protocol.request.provider_id = Some(id.clone());
        pending.push(Event::SessionId(id));
    }
    let mut stop_confirmed = false;
    // Output that is not provider JSON, and whether any JSON frame arrived. They turn a silent
    // or mis-launched provider into an error that says what it printed.
    let mut skipped = Vec::<u8>::new();
    let mut frames = 0usize;
    let mut annotated = false;
    // Publications are shown only once the text written before them has been
    // received (see `visual_bridge::Gate`).
    let mut gate = crate::visual_bridge::Gate::open(&protocol.request.settings.environment);
    let result = (|| {
        protocol.probe = probe;
        protocol.compact = compact;
        protocol.command_probe = command_probe;
        protocol.grant = grant;
        if warm {
            if protocol.request.kind.is_acp() {
                protocol.acp_resume_warm(&mut stdin)?;
            } else if protocol.request.kind.is_pi() {
                protocol.pi_start(&mut stdin)?;
            } else if protocol.request.kind == Kind::Codex {
                protocol.initialized = true;
                protocol.frame(json!({"id":1,"result":{}}), &mut stdin)?;
            } else {
                protocol.follow_up_ready = true;
                protocol.frame(
                    json!({"type":"control_response","response":{"request_id":"native-init"}}),
                    &mut stdin,
                )?;
            }
        } else if protocol.request.kind.is_acp() {
            protocol.acp_start(&mut stdin)?;
        } else if protocol.request.kind.is_pi() {
            protocol.pi_start(&mut stdin)?;
        } else if protocol.request.kind == Kind::Codex {
            write_json(
                &mut stdin,
                json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"monocode_native","title":"zptah","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}}),
            )?;
        } else {
            write_json(
                &mut stdin,
                json!({"type":"control_request","request_id":"native-init","request":{"subtype":"initialize"}}),
            )?;
            if let Some(grant) = protocol.grant {
                let request = &protocol.request;
                for frame in grant.frames(&request.cwd, request.settings.access) {
                    if request.settings.attended {
                        write_json(&mut stdin, frame)?;
                        protocol.holds_rules = true;
                    } else {
                        protocol.lacks_grants = true;
                    }
                }
            }
        }
        let mut pending_bytes = 0;
        let mut last_emit = Instant::now();
        let started = Instant::now();
        let mut ready_emitted = false;
        let mut interrupted = false;
        let mut waiting: Option<Waiting> = None;
        loop {
            if cancel.load(Ordering::Relaxed) && !interrupted {
                interrupted = true;
                if !protocol.interrupt(&mut stdin)? {
                    return Err("Stopped".into());
                }
                if protocol.request.kind == Kind::Claude {
                    return Err("Stopped".into());
                }
            }
            if !interrupted {
                if let Some(controls) = &controls {
                    while let Ok(control) = controls.try_recv() {
                        if let Decision::Steer(message) = control.decision {
                            let id = message.id.clone();
                            // Later words replace what the earlier ones allowed ("stop, keep my
                            // tabs").
                            let typed = message.attended
                                && !message.automated
                                && !message.automatic_resume
                                && !is_choice(Some(&id));
                            let words = typed.then_some(message.text.as_str());
                            if let Some(runtime) = &browser {
                                runtime.owner_words(words);
                            }
                            if let Some(run) = &owner_run {
                                run.say(words);
                            }
                            match protocol.steer(message, &mut stdin) {
                                Ok(events) => pending.extend(events),
                                Err(error) => pending.push(Event::FollowUpFailed { id, error }),
                            }
                        } else {
                            protocol.respond(control, &mut stdin)?;
                        }
                    }
                }
                pending.extend(protocol.expire_steering());
                pending.extend(protocol.lifecycle_tick(started, &mut stdin)?);
                if protocol.ready() && !ready_emitted {
                    ready_emitted = true;
                    pending.push(Event::Ready);
                }
            }
            if interrupted && protocol.request.kind.is_pi() {
                let _ = protocol.pi_tick(&mut stdin);
            }
            if interrupted && protocol.done {
                stop_confirmed = true;
                return Err("Stopped".into());
            }
            if protocol.request.settings.text_only
                && started.elapsed() >= Duration::from_secs(acp::budget_seconds(45))
            {
                return Err("Background text request timed out".into());
            }
            match rx.recv_timeout(TICK) {
                Ok(Ok(line)) => {
                    let value: Value = match serde_json::from_slice(&line) {
                        Ok(value) => value,
                        // Some CLIs print startup banners before their NDJSON stream.
                        Err(_)
                            if !line
                                .iter()
                                .copied()
                                .find(|b| !b.is_ascii_whitespace())
                                .is_some_and(|b| b == b'{') =>
                        {
                            skipped.extend_from_slice(line.trim_ascii());
                            skipped.push(b'\n');
                            let excess = skipped.len().saturating_sub(SKIPPED_TAIL_BYTES);
                            skipped.drain(..excess);
                            continue;
                        }
                        Err(e) => return Err(format!("Invalid provider JSON: {e}")),
                    };
                    frames += 1;
                    if std::env::var_os("MONOCODE_NATIVE_TRACE").is_some() {
                        let method = value["method"].as_str().unwrap_or("");
                        let item = &value["params"]["item"];
                        if !method.is_empty()
                            && !method.ends_with("Delta")
                            && !method.ends_with("/delta")
                        {
                            eprintln!(
                                "provider-frame method={method} type={} status={} id={} output_bytes={} keys={:?} legacy={}",
                                item["type"],
                                item["status"],
                                item["id"],
                                item["aggregatedOutput"].as_str().map_or(0, str::len),
                                value["params"]
                                    .as_object()
                                    .map(|o| o.keys().collect::<Vec<_>>()),
                                value["params"]["msg"]["type"]
                            );
                        }
                    }
                    if interrupted {
                        let reply_id = value["id"].as_str();
                        let turn_id = value["params"]["turnId"]
                            .as_str()
                            .or_else(|| value["params"]["turn"]["id"].as_str());
                        let terminal = matches!(
                            value["method"].as_str(),
                            Some("turn/completed" | "turn/aborted")
                        ) && (turn_id.is_some()
                            && turn_id == protocol.active_turn.as_deref()
                            || turn_id.is_none() && protocol.previous_turn.is_none());
                        let codex_ack = protocol.request.kind == Kind::Codex
                            && (reply_id.is_some() && reply_id == protocol.interrupt_id.as_deref()
                                || terminal);
                        let claude_end =
                            protocol.request.kind == Kind::Claude && claude_turn_result(&value);
                        if codex_ack || claude_end {
                            stop_confirmed = value.get("error").is_none_or(Value::is_null);
                            if terminal || claude_end {
                                protocol.done = true;
                            }
                            return Err("Stopped".into());
                        }
                    }
                    let events = match protocol.frame(value, &mut stdin) {
                        Ok(events) => events,
                        Err(_) if interrupted => return Err("Stopped".into()),
                        Err(error) => return Err(error),
                    };
                    for event in events {
                        if controls.is_none() || interrupted {
                            if let Event::Approval(approval) = &event {
                                protocol.respond(
                                    Control {
                                        id: approval.id.clone(),
                                        decision: Decision::Deny,
                                    },
                                    &mut stdin,
                                )?;
                            }
                            if let Event::Question(question) = &event {
                                protocol.respond(
                                    Control {
                                        id: question.id.clone(),
                                        decision: Decision::Deny,
                                    },
                                    &mut stdin,
                                )?;
                            }
                        }
                        if interrupted {
                            continue;
                        }
                        pending_bytes += match &event {
                            Event::Text(text) | Event::Reasoning(text) | Event::Status(text) => {
                                text.len()
                            }
                            Event::Tool(tool) => tool.input.len() + tool.output.len(),
                            Event::Approval(approval) => approval.detail.len(),
                            Event::Question(question) => {
                                question.items.iter().map(|q| q.prompt.len()).sum()
                            }
                            _ => 64,
                        };
                        if let Event::SessionId(id) = &event {
                            protocol.request.provider_id = Some(id.clone());
                        }
                        pending.push(event);
                    }
                }
                Ok(Err(error)) => return Err(error),
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    if interrupted {
                        return Err("Stopped".into());
                    }
                    if !shows_output(protocol.request.kind) {
                        return Err(format!(
                            "Provider exited before completing the turn. {}",
                            String::from_utf8_lossy(&tail.lock().unwrap())
                        ));
                    }
                    annotated = true;
                    return Err(with_output(
                        "Provider exited before completing the turn.".into(),
                        &tail.lock().unwrap(),
                        &skipped,
                    ));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            let mut released = false;
            if let Some(gate) = gate.as_mut() {
                if protocol.done {
                    // Nothing is read after the completing frame, and the provider
                    // only finishes once its tool calls have been answered.
                    gate.release(gate.published());
                    waiting = None;
                } else {
                    // Order matters: the publications first, then the bytes the
                    // provider has written. Text before a publication is among them.
                    if waiting.is_none() && gate.unreleased() {
                        waiting = Some(Waiting {
                            publications: gate.published(),
                            written: rx.intake().written(),
                            delivered: rx.intake().delivered(),
                            progress_at: Instant::now(),
                        });
                    }
                    if let Some(wait) = waiting.as_mut() {
                        let delivered = rx.intake().delivered();
                        if delivered > wait.delivered {
                            wait.delivered = delivered;
                            wait.progress_at = Instant::now();
                        }
                        if delivered >= wait.written
                            || wait.progress_at.elapsed() >= release_after()
                        {
                            gate.release(wait.publications);
                            waiting = None;
                            released = true;
                        }
                    }
                }
            }
            let step = flush_step(
                !pending.is_empty(),
                released
                    || last_emit.elapsed() >= TICK
                    || pending_bytes >= BATCH_BYTES
                    || protocol.done,
                gate.is_some(),
            );
            match step {
                Flush::Events => {
                    emit(std::mem::take(&mut pending))?;
                    pending_bytes = 0;
                    last_emit = Instant::now();
                }
                Flush::Heartbeat => emit(Vec::new())?,
                Flush::Wait => {}
            }
            if protocol.done {
                if interrupted {
                    stop_confirmed = true;
                    return Err("Stopped".into());
                }
                return Ok(protocol.catalog_result.take());
            }
            if command_probe && started.elapsed() > Duration::from_secs(acp::budget_seconds(45)) {
                return Err("Command discovery timed out".into());
            }
            let discovery_timeout = match protocol.request.kind {
                Kind::Cursor | Kind::Grok => Some(15),
                Kind::Hermes => Some(30),
                Kind::Pi | Kind::Omp => Some(45),
                Kind::Antigravity => Some(30),
                _ => Some(60),
            };
            if probe
                && discovery_timeout.is_some_and(|seconds| {
                    started.elapsed() > Duration::from_secs(acp::budget_seconds(seconds))
                })
            {
                return Err("Model discovery timed out".into());
            }
        }
    })();
    let result = match result {
        Err(error)
            if frames == 0
                && !annotated
                && error != "Stopped"
                && shows_output(protocol.request.kind) =>
        {
            Err(with_output(error, &tail.lock().unwrap(), &skipped))
        }
        other => other,
    };
    // Cancellation can arrive while publishing an event batch. Its callback
    // then returns Stopped before the next receive-loop iteration can interrupt.
    if cancel.load(Ordering::Relaxed) && protocol.interrupt_id.is_none() {
        let _ = protocol.interrupt(&mut wire.stdin);
    }
    if cancel.load(Ordering::Relaxed) && protocol.done {
        stop_confirmed = true;
    }
    if result.is_err() && !cancel.load(Ordering::Relaxed) {
        if let Some(limit) = protocol.claude_usage_limit.take() {
            pending.push(Event::UsageLimited(limit));
        }
    }
    // Whatever was published is shown with the last events, even after a failure.
    let gated = gate.take().is_some();
    if !pending.is_empty() || gated {
        let _ = emit(std::mem::take(&mut pending));
    }
    if eligible
        && cancel.load(Ordering::Relaxed)
        && !protocol.done
        && protocol.request.kind != Kind::Antigravity
        && protocol.interrupt_id.is_some()
    {
        parked::settle_cancelled(wire, protocol);
    } else if eligible
        && ((result.is_ok() && !cancel.load(Ordering::Relaxed))
            || (stop_confirmed && protocol.request.kind != Kind::Antigravity))
    {
        parked::put(wire, protocol);
    }
    result
}

/// Whether this launch gets no MCP server but the app's own: a Mono run marked `isolate_mcp`
/// (the nightly check), never the Chief or a text-only job, which have their own rules.
fn isolated_mcp(settings: &Settings) -> bool {
    settings.isolate_mcp
        && !settings.text_only
        && settings.mono.as_ref().is_some_and(|m| !m.is_chief())
}

/// Refuses an isolated launch (`isolate_mcp`, the nightly check) on a harness that cannot keep
/// the user's MCP servers out: only the Claude and Codex launches implement the isolation. Pi,
/// OpenCode and the ACP agents load their own MCP configuration, so they fail closed here
/// instead of running unattended with servers outside every app gate.
fn isolation_refusal(kind: Kind, settings: &Settings) -> Option<String> {
    (isolated_mcp(settings) && !matches!(kind, Kind::Claude | Kind::Codex)).then(|| {
        format!(
            "The nightly check runs only on Claude or Codex: {} would load your own MCP servers, which the check must not use. Switch this Mono's chat to Claude or Codex, or turn the nightly check off.",
            kind.label()
        )
    })
}

/// The Codex home this command will read: its own `CODEX_HOME`, else the app's, else `~/.codex`.
fn codex_home_of(command: &Command) -> PathBuf {
    command
        .get_envs()
        .find(|(key, _)| *key == "CODEX_HOME")
        .and_then(|(_, value)| value.map(PathBuf::from))
        .or_else(|| std::env::var_os("CODEX_HOME").map(PathBuf::from))
        .or_else(|| crate::project_add::home_dir().map(|home| home.join(".codex")))
        .unwrap_or_default()
}

/// Turns off every MCP server Codex would load from the user's configuration: each server named
/// in the Codex home's, the system's or a project's (`cwd` and its parents) `config.toml`, plus
/// apps (connectors) and plugins, which bring their own. Codex merges `-c` overrides into its
/// configuration table by table, so `mcp_servers={}` would leave the user's servers in place, and
/// an override for a server that is not configured fails the launch: hence one `enabled=false`
/// per name found. A name that cannot be written as a key refuses the launch rather than leave
/// the server on. The scan errs towards more names: a habit run starts in `$HOME`, so with a
/// non-default Codex home (`CODEX_HOME` of another account) `$HOME/.codex/config.toml` is still
/// read as a project layer. If Codex does not load that file, an override for one of its servers
/// fails the launch; that stops the run (fail closed) and never leaves a server on.
fn codex_user_mcp_off(command: &mut Command, home: &Path, cwd: &Path) -> Result<(), String> {
    command.args(["-c", "features.apps=false", "-c", "features.plugins=false"]);
    let mut files = vec![home.join("config.toml")];
    // Codex reads a system layer only on Unix.
    if cfg!(unix) {
        files.push(PathBuf::from("/etc/codex/config.toml"));
    }
    files.extend(cwd.ancestors().map(|dir| dir.join(".codex/config.toml")));
    let mut names = std::collections::BTreeSet::new();
    for file in files {
        let Some(config) = std::fs::read_to_string(&file)
            .ok()
            .and_then(|raw| toml::from_str::<toml::Value>(&raw).ok())
        else {
            continue;
        };
        if let Some(servers) = config.get("mcp_servers").and_then(toml::Value::as_table) {
            names.extend(servers.keys().cloned());
        }
    }
    for name in names {
        let plain = !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !plain {
            return Err(format!(
                "The nightly check could not turn off the Codex MCP server \"{name}\": rename it to letters, digits, - and _ only."
            ));
        }
        command.args(["-c", &format!("mcp_servers.{name}.enabled=false")]);
    }
    Ok(())
}

/// The command line of a Codex or Claude launch (every other kind is configured elsewhere).
/// Returns the Claude MCP config file, which must outlive the process start.
fn configure_cli(
    command: &mut Command,
    request: &Request,
    browser: Option<&crate::mono::browser::Runtime>,
    claude_new_session: Option<&String>,
) -> Result<Option<tempfile::NamedTempFile>, String> {
    let mut mcp_config_file = None;
    match request.kind {
        Kind::Codex => {
            command.arg("app-server");
            if let Some(mono) = &request.settings.mono {
                if let Some(home) =
                    crate::mono::codex_home(&mono.root, &request.settings.account.id)?
                {
                    let sqlite_home = serde_json::to_string(&home).map_err(|e| e.to_string())?;
                    command
                        .env("CODEX_HOME", &home)
                        .env("CODEX_SQLITE_HOME", &home)
                        .args(["-c", &format!("sqlite_home={sqlite_home}")]);
                } else {
                    // What Codex will see: `Profile::apply` already set or removed these.
                    let has_api_key = ["OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN"]
                        .iter()
                        .any(
                            |key| match command.get_envs().find(|(name, _)| name == key) {
                                Some((_, value)) => value.is_some_and(|v| !v.is_empty()),
                                None => std::env::var_os(key).is_some_and(|v| !v.is_empty()),
                            },
                        );
                    crate::mono::codex_login_check(
                        &codex_home_of(command),
                        has_api_key,
                        &request.settings.account.id,
                    )?;
                }
            }
            if isolated_mcp(&request.settings) {
                // Before the app server is added: its own `mcp_servers.<app>` keys come after.
                let home = codex_home_of(command);
                codex_user_mcp_off(command, &home, &request.cwd)?;
            } else {
                crate::visual_bridge::configure_codex(command, &request.settings.environment);
            }
            crate::mono::bridge::configure_codex(
                command,
                request.settings.mono.as_ref(),
                &request.settings.environment,
            );
            if let Some(browser) = &browser {
                browser.configure_codex(command);
            }
        }
        Kind::Claude => {
            command.args([
                "--verbose",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--include-partial-messages",
                "--replay-user-messages",
                "--permission-prompt-tool",
                "stdio",
            ]);
            let settings = &request.settings;
            let chief = settings.mono.as_ref().is_some_and(|m| m.is_chief());
            // The Chief always asks: any tool but the allowlisted app tool needs the owner's
            // approval in its chat, whatever mode the saved chat settings name.
            let mode = if chief {
                CHIEF_PERMISSION_MODE
            } else if settings.plan {
                "plan"
            } else {
                settings.access.claude()
            };
            command.args(["--permission-mode", mode]);
            if settings.text_only {
                command.args([
                    "--tools",
                    "",
                    "--max-turns",
                    "1",
                    "--no-session-persistence",
                    "--strict-mcp-config",
                    "--mcp-config",
                    "{\"mcpServers\":{}}",
                ]);
            } else if chief {
                command.args(CHIEF_CLAUDE_ARGS);
            }
            let isolated = isolated_mcp(settings);
            if isolated {
                command.arg("--strict-mcp-config");
            }
            let visual_server = (!settings.text_only && !chief && !isolated)
                .then(|| crate::visual_bridge::mcp_server(&settings.environment))
                .flatten();
            let mut allowed: Vec<String> = Vec::new();
            if !settings.text_only && !chief && settings.access == AccessMode::ReadOnly {
                command.args(["--tools", "Read,Glob,Grep,Bash"]);
                allowed.push(CLAUDE_READ_ONLY_ALLOWED.into());
            }
            let app_server = (!settings.text_only)
                .then(|| {
                    crate::mono::bridge::mcp_server(settings.mono.as_ref(), &settings.environment)
                })
                .flatten();
            let mut servers = serde_json::Map::new();
            if let Some(server) = app_server {
                servers.insert(crate::mono::bridge::MCP_SERVER.into(), server);
                allowed.push(crate::mono::bridge::CLAUDE_ALLOWED_TOOLS.into());
            }
            let mut disallowed: Vec<String> = Vec::new();
            if !settings.text_only && !chief && settings.access == AccessMode::ReadOnly {
                disallowed.push(CLAUDE_READ_ONLY_DENIED.into());
            }
            if let Some(browser) = &browser {
                servers.insert(
                    crate::mono::browser::MCP_SERVER.into(),
                    browser.claude_server(),
                );
                allowed.push(browser.claude_allowed());
                disallowed.push(browser.claude_disallowed());
            }
            // The browser is off or could not be attached: the shell route to Ardia is closed
            // all the same.
            disallowed.extend(unattached_shell_deny(settings, browser.is_some()).map(String::from));
            let mut system = Vec::new();
            if let Some(mono) = settings.mono.as_ref().filter(|_| !settings.text_only) {
                system.push(match &mono.role {
                    crate::agent::Role::Chief(chief) => crate::mono::chief::instructions(chief),
                    crate::agent::Role::Mono => crate::mono::browser::launch_instructions(
                        mono,
                        browser.is_some(),
                        settings.browser_unavailable.as_deref(),
                    ),
                });
            }
            if let Some(server) = visual_server {
                servers.insert("monocode_visual".into(), server);
                allowed.push(crate::visual_bridge::CLAUDE_ALLOWED_TOOLS.into());
                if let Some(instructions) =
                    crate::visual_bridge::instructions(&settings.environment, true)
                {
                    system.push(instructions);
                }
            }
            if !system.is_empty() {
                command.args(["--append-system-prompt", &system.join("\n\n")]);
            }
            if !servers.is_empty() {
                // A file, not argv: the servers carry the gate's bearer token and argv is readable
                // by other users (`/proc/<pid>/cmdline`). `NamedTempFile` is created 0600.
                let file = write_mcp_config(&servers)?;
                command.arg("--mcp-config").arg(file.path());
                mcp_config_file = Some(file);
            }
            if !allowed.is_empty() {
                command.args(["--allowedTools", &allowed.join(",")]);
            }
            if !disallowed.is_empty() {
                command.args(["--disallowedTools", &disallowed.join(",")]);
            }
            if mode == "bypassPermissions" {
                command.arg("--allow-dangerously-skip-permissions");
            }
            let mut config = json!({});
            if settings.disable_claude_hooks || settings.text_only || chief || isolated {
                config["disableAllHooks"] = true.into();
            }
            if settings.fast {
                config["fastMode"] = true.into();
            }
            if settings.thinking == Some(true) {
                config["alwaysThinkingEnabled"] = true.into();
            }
            if let Some(effort) = settings.effort.as_deref().filter(|e| *e != "ultrathink") {
                let effort = if effort == "ultracode" {
                    config["ultracode"] = true.into();
                    "xhigh"
                } else if effort == "xhigh"
                    && request.model.as_deref().is_some_and(|m| {
                        matches!(
                            m,
                            "claude-opus-4-6"
                                | "claude-sonnet-4-6"
                                | "claude-opus-4-5"
                                | "claude-haiku-4-5"
                                | "claude-opus-4-1"
                                | "claude-opus-4-0"
                                | "claude-sonnet-4-0"
                                | "claude-sonnet-4-5"
                        )
                    })
                {
                    "max"
                } else if effort == "max" && request.model.as_deref() == Some("claude-sonnet-4-6") {
                    "high"
                } else {
                    effort
                };
                command.args(["--effort", effort]);
            }
            command.args(["--settings", &config.to_string()]);
            if isolated {
                // No user, project or local settings: their allow rules would let a tool run
                // without reaching `can_use_tool`, and their hooks run commands.
                command.arg("--setting-sources=");
            } else if !settings.text_only {
                command.arg("--setting-sources=user,project,local");
            }
            if let Some(id) = &request.provider_id {
                command.args(["--resume", id]);
            } else if let Some(id) = &claude_new_session {
                command.args(["--session-id", id]);
            }
            if let Some(model) = &request.model {
                let model = if settings
                    .model_settings
                    .get("context")
                    .is_some_and(|value| value == "1m")
                    && !model.ends_with("[1m]")
                {
                    format!("{model}[1m]")
                } else {
                    model.clone()
                };
                command.args(["--model", &model]);
            }
        }
        _ => {}
    }
    Ok(mcp_config_file)
}

/// The variables that turn Claude Code's auto-compact off whatever its window says
/// (`DISABLE_COMPACT` also turns off `/compact`, which the app's own backstop runs).
const DISABLE_COMPACT_ENVS: [&str; 2] = ["DISABLE_AUTO_COMPACT", "DISABLE_COMPACT"];

/// A Claude launch that carries the app's compact window must be able to compact at it. A
/// `DISABLE_AUTO_COMPACT` or `DISABLE_COMPACT` inherited from the login shell would silently
/// switch compaction off, so the conversation grows past the threshold the meter shows; only the
/// session's own environment may still set them.
fn keep_claude_auto_compact_on(command: &mut Command, request: &Request) {
    let environment = &request.settings.environment;
    if request.kind != Kind::Claude || !environment.contains_key(crate::context::COMPACT_WINDOW_ENV)
    {
        return;
    }
    for name in DISABLE_COMPACT_ENVS {
        if !environment.contains_key(name) {
            command.env_remove(name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_message_a_person_typed_counts_as_their_words() {
        let typed = Settings {
            attended: true,
            automated: false,
            internal_message: false,
            mono_message_id: Some("m1".into()),
            ..Settings::default()
        };
        assert!(owner_typed(&typed));
        let choice = format!("{}m1", crate::mono::CHOICE_ID);
        for other in [
            Settings {
                attended: false,
                ..typed.clone()
            },
            Settings {
                automated: true,
                ..typed.clone()
            },
            Settings {
                internal_message: true,
                ..typed.clone()
            },
            Settings {
                mono_message_id: Some(choice),
                ..typed.clone()
            },
        ] {
            assert!(!owner_typed(&other));
        }
    }

    #[test]
    fn a_monos_run_notes_what_a_person_typed_until_it_ends() {
        use crate::mono::owner_words::said;
        let id = 9_100_777;
        let mut settings = Settings {
            attended: true,
            user_prompt: Some("remove the old threads".into()),
            mono: Some(browser_mono_context()),
            ..Settings::default()
        };
        settings
            .environment
            .insert("MONOCODE_APP_SESSION".into(), id.to_string());
        let run = owner_run(&settings);
        assert_eq!(said(id).text.as_deref(), Some("remove the old threads"));
        drop(run);
        assert_eq!(said(id).text, None);
        // Slack, a habit, a heartbeat, another Mono, a report.
        for (attended, automated, internal) in [
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            settings.attended = attended;
            settings.automated = automated;
            settings.internal_message = internal;
            let _run = owner_run(&settings);
            assert_eq!(said(id).text, None);
        }
        settings.mono = None;
        assert!(owner_run(&settings).is_none());
    }

    #[test]
    fn flush_step_never_heartbeats_while_text_is_pending() {
        for due in [false, true] {
            for bridge in [false, true] {
                let step = flush_step(true, due, bridge);
                assert_ne!(step, Flush::Heartbeat, "due={due} bridge={bridge}");
                assert_eq!(step == Flush::Events, due);
            }
        }
        assert_eq!(flush_step(false, false, true), Flush::Heartbeat);
        assert_eq!(flush_step(false, true, true), Flush::Heartbeat);
        assert_eq!(flush_step(false, false, false), Flush::Wait);
    }

    #[test]
    fn the_mcp_config_is_a_private_file_holding_the_servers() {
        let token = concat!("fake-gate-", "token");
        let mut servers = serde_json::Map::new();
        servers.insert(
            "zptah_browser".into(),
            json!({"type": "http", "url": "http://127.0.0.1:1/r/mcp", "headers": {"Authorization": format!("Bearer {token}")}}),
        );
        let file = write_mcp_config(&servers).unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            parsed["mcpServers"]["zptah_browser"]["headers"]["Authorization"],
            format!("Bearer {token}").as_str()
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(file.path()).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "{mode:o}");
        }
    }
    fn protocol(kind: Kind) -> Protocol {
        Protocol::new(Request {
            kind,
            binary: "unused".into(),
            cwd: "/tmp".into(),
            prompt: "Hello".into(),
            provider_id: None,
            model: None,
            settings: Default::default(),
        })
    }
    #[test]
    fn codex_file_changes_retain_every_edited_path() {
        let mut protocol = protocol(Kind::Codex);
        let mut events = Vec::new();
        protocol.codex_tool(&json!({
            "type":"fileChange", "id":"edit", "status":"completed",
            "changes":[{"path":"/repo/a.rs", "diff":"first"}, {"path":"/repo/b.rs", "diff":"second"}]
        }), true, &mut events);
        let Event::Tool(tool) = &events[0] else {
            panic!("missing edit tool")
        };
        let input: Value = serde_json::from_str(&tool.input).unwrap();
        assert_eq!(tool.state, ToolState::Completed);
        assert_eq!(input["path"], "/repo/a.rs");
        assert_eq!(input["paths"], json!(["/repo/a.rs", "/repo/b.rs"]));
    }
    #[test]
    fn a_monos_rules_reach_codex_as_developer_instructions() {
        let mut p = protocol(Kind::Codex);
        p.request.settings.mono = Some(crate::agent::MonoContext {
            mono: crate::mono::Mono {
                projects: vec!["/repo".into()],
                ..Default::default()
            },
            root: "/monos".into(),
            executable: "/bin/monocode-gpui".into(),
            browser_database: None,
            role: Default::default(),
        });
        let mut out = Vec::new();
        p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
        let started: Value = String::from_utf8_lossy(&out)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|message| message["method"] == "thread/start")
            .unwrap();
        let instructions = started["params"]["developerInstructions"].as_str().unwrap();
        assert!(instructions.starts_with("You are the coding agent in zptah."));
        assert!(instructions.contains("## Be quick"));
        assert!(instructions.contains("- /repo"));
    }
    #[test]
    fn a_plain_codex_session_is_told_how_to_name_files_and_a_mono_gets_it_once() {
        let developer = |mono: Option<crate::agent::MonoContext>| {
            let mut p = protocol(Kind::Codex);
            p.request.settings.mono = mono;
            let mut out = Vec::new();
            p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
            let started: Value = String::from_utf8_lossy(&out)
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .find(|message| message["method"] == "thread/start")
                .unwrap();
            started["params"]["developerInstructions"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let rule = crate::files::links::MENTION_RULE;
        assert!(developer(None).ends_with(rule));
        let mono = developer(Some(crate::agent::MonoContext {
            mono: crate::mono::Mono::default(),
            root: "/monos".into(),
            executable: "/bin/monocode-gpui".into(),
            browser_database: None,
            role: Default::default(),
        }));
        assert_eq!(mono.matches(rule).count(), 1, "{mono}");
    }
    #[test]
    fn codex_rules_mention_the_browser_only_when_the_launch_added_its_server() {
        for available in [true, false] {
            let mut p = protocol(Kind::Codex);
            p.request.settings.browser_available = available;
            p.request.settings.mono = Some(crate::agent::MonoContext {
                mono: crate::mono::Mono {
                    browser: Some(crate::mono::browser::MonoBrowser {
                        enabled: true,
                        ardia_profile: "default".into(),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                root: "/monos".into(),
                executable: "/bin/monocode-gpui".into(),
                browser_database: None,
                role: Default::default(),
            });
            let mut out = Vec::new();
            p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
            let started: Value = String::from_utf8_lossy(&out)
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .find(|message| message["method"] == "thread/start")
                .unwrap();
            let rules = started["params"]["developerInstructions"].as_str().unwrap();
            assert_eq!(rules.contains("## Browser"), available);
        }
    }
    /// A Mono request whose app server is configured (its three environment keys are set).
    fn isolated_request(kind: Kind, cwd: &Path, isolate: bool) -> Request {
        let mut settings = Settings {
            isolate_mcp: isolate,
            access: AccessMode::ReadOnly,
            ..Default::default()
        };
        let mut mono = browser_mono_context();
        mono.mono.browser = None;
        settings.mono = Some(mono);
        for key in [
            "MONOCODE_APP_ENDPOINT",
            "MONOCODE_APP_TOKEN",
            "MONOCODE_APP_SESSION",
        ] {
            settings.environment.insert(key.into(), "x".into());
        }
        Request {
            kind,
            binary: "/bin/agent".into(),
            cwd: cwd.into(),
            prompt: String::new(),
            provider_id: None,
            model: None,
            settings,
        }
    }

    #[test]
    fn an_isolated_launch_on_a_harness_without_isolation_is_refused_before_spawn() {
        let dir = tempfile::tempdir().unwrap();
        for kind in Kind::ALL {
            let request = isolated_request(kind, dir.path(), true);
            let supported = matches!(kind, Kind::Claude | Kind::Codex);
            assert_eq!(
                isolation_refusal(kind, &request.settings).is_none(),
                supported,
                "{kind:?}"
            );
            let plain = isolated_request(kind, dir.path(), false);
            assert!(
                isolation_refusal(kind, &plain.settings).is_none(),
                "{kind:?}"
            );
            if supported {
                continue;
            }
            // The refusal comes from `run_operation` itself, before any process is spawned.
            let err = run_operation(
                request,
                Arc::new(AtomicBool::new(false)),
                None,
                false,
                false,
                false,
                |_| Ok(()),
            )
            .unwrap_err();
            assert!(err.contains("only on Claude or Codex"), "{kind:?}: {err}");
            assert!(err.contains(kind.label()), "{kind:?}: {err}");
        }
    }

    fn args_of(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    /// Claude Code's rule matching for a `Bash(...)` pattern: `*` matches any characters.
    fn claude_rule_matches(rule: &str, command: &str) -> bool {
        let pattern = rule.strip_prefix("Bash(").and_then(|r| r.strip_suffix(')'));
        let Some(pattern) = pattern else { return false };
        let parts: Vec<&str> = pattern.split('*').collect();
        let (first, rest) = parts.split_first().unwrap();
        let Some(mut tail) = command.strip_prefix(first) else {
            return false;
        };
        for (i, part) in rest.iter().enumerate() {
            if i + 1 == rest.len() {
                return part.is_empty() || tail.ends_with(part);
            }
            match tail.find(part) {
                Some(at) => tail = &tail[at + part.len()..],
                None => return false,
            }
        }
        tail.is_empty()
    }

    #[test]
    fn a_claude_read_only_launch_denies_the_write_and_exec_flags_of_its_allowed_commands() {
        let dir = tempfile::tempdir().unwrap();
        let mut request = isolated_request(Kind::Claude, dir.path(), false);
        request.settings.mono = None;
        let mut command = Command::new("claude");
        let _file = configure_cli(&mut command, &request, None, None).unwrap();
        let args = args_of(&command);
        let value = |flag: &str| {
            let at = args.iter().position(|a| a == flag).expect(flag);
            args[at + 1]
                .split(',')
                .map(String::from)
                .collect::<Vec<_>>()
        };
        let (allowed, denied) = (value("--allowedTools"), value("--disallowedTools"));
        let verdict = |cmd: &str| {
            let deny = denied.iter().any(|r| claude_rule_matches(r, cmd));
            !deny && allowed.iter().any(|r| claude_rule_matches(r, cmd))
        };
        for cmd in [
            "git status --short",
            "git diff HEAD~1",
            "git log --oneline -5",
            "git show HEAD:src/main.rs",
            "ls -la",
            "rg -n foo src",
        ] {
            assert!(verdict(cmd), "{cmd} should run: {allowed:?} {denied:?}");
        }
        for cmd in [
            "rg --pre ./x foo",
            "rg --pre=sh foo",
            "rg foo --pre-glob '*.gz' --pre sh",
            "rg --hostname-bin=./x --hyperlink-format=default foo",
            "rg --hostname-bin ./x --hyperlink-format=default foo",
            "git diff --output=/tmp/x",
            "git diff --output /tmp/x",
            "git log -p --output=/tmp/x",
            "git show --output /tmp/x HEAD",
            "git diff --ext-diff",
            "git log --textconv -p",
        ] {
            assert!(!verdict(cmd), "{cmd} must be denied: {denied:?}");
        }
        // Full access has no ReadOnly allowlist and so no deny list for it either.
        request.settings.access = AccessMode::FullAccess;
        let mut command = Command::new("claude");
        let _file = configure_cli(&mut command, &request, None, None).unwrap();
        let args = args_of(&command);
        let disallowed = args
            .iter()
            .position(|a| a == "--disallowedTools")
            .map_or("", |at| args[at + 1].as_str());
        assert!(
            !disallowed.contains(CLAUDE_READ_ONLY_DENIED),
            "{disallowed:?}"
        );
    }

    #[test]
    fn the_nightly_claude_launch_loads_only_the_app_server_and_no_user_settings() {
        let dir = tempfile::tempdir().unwrap();
        for isolate in [true, false] {
            let request = isolated_request(Kind::Claude, dir.path(), isolate);
            let mut command = Command::new("claude");
            let file = configure_cli(&mut command, &request, None, None).unwrap();
            let args = args_of(&command);
            let has = |arg: &str| args.iter().any(|a| a == arg);
            assert_eq!(has("--strict-mcp-config"), isolate, "{args:?}");
            assert_eq!(has("--setting-sources="), isolate, "{args:?}");
            assert_eq!(has("--setting-sources=user,project,local"), !isolate);
            let at = args.iter().position(|a| a == "--mcp-config").unwrap();
            assert_eq!(
                args[at + 1],
                file.as_ref().unwrap().path().to_string_lossy()
            );
            let config: Value =
                serde_json::from_str(&std::fs::read_to_string(&args[at + 1]).unwrap()).unwrap();
            let servers: Vec<&String> = config["mcpServers"].as_object().unwrap().keys().collect();
            if isolate {
                assert_eq!(servers, [crate::mono::bridge::MCP_SERVER], "{servers:?}");
                let settings = &args[args.iter().position(|a| a == "--settings").unwrap() + 1];
                assert!(settings.contains("\"disableAllHooks\":true"), "{settings}");
            } else {
                assert!(servers.contains(&&crate::mono::bridge::MCP_SERVER.to_string()));
            }
        }
    }

    #[test]
    fn the_nightly_codex_launch_turns_off_every_user_mcp_server_before_the_app_server() {
        let home = tempfile::tempdir().unwrap();
        std::fs::write(
            home.path().join("config.toml"),
            "[mcp_servers.github]\ncommand = \"gh-mcp\"\n[mcp_servers.linear]\nurl = \"https://example.com\"\n",
        )
        .unwrap();
        let project = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(project.path().join(".codex")).unwrap();
        std::fs::write(
            project.path().join(".codex/config.toml"),
            "[mcp_servers.deploy]\ncommand = \"deploy-mcp\"\n",
        )
        .unwrap();
        // A fake login: a Mono's Codex launch refuses a home that cannot sign in.
        std::fs::write(home.path().join("auth.json"), "{\"fake\":true}").unwrap();
        let app = format!("mcp_servers.{}.command=", crate::mono::bridge::MCP_SERVER);
        for isolate in [true, false] {
            let request = isolated_request(Kind::Codex, project.path(), isolate);
            let mut command = Command::new("codex");
            command.env("CODEX_HOME", home.path());
            configure_cli(&mut command, &request, None, None).unwrap();
            let args = args_of(&command);
            let position = |prefix: &str| args.iter().position(|a| a.starts_with(prefix));
            let app_at = position(&app).expect("the app server is added");
            for off in [
                "mcp_servers.github.enabled=false",
                "mcp_servers.linear.enabled=false",
                "mcp_servers.deploy.enabled=false",
                "features.apps=false",
                "features.plugins=false",
            ] {
                match position(off) {
                    Some(at) => {
                        assert!(isolate, "{off} in a normal launch");
                        assert!(at < app_at, "{off} after the app server");
                    }
                    None => assert!(!isolate, "{off} missing: {args:?}"),
                }
            }
            assert!(
                !args.iter().any(|a| a.contains("monocode_visual")) || !isolate,
                "{args:?}"
            );
        }
        // A name Codex cannot take as a key refuses the launch instead of leaving the server on.
        std::fs::write(
            home.path().join("config.toml"),
            "[mcp_servers.\"my.server\"]\ncommand = \"x\"\n",
        )
        .unwrap();
        let request = isolated_request(Kind::Codex, project.path(), true);
        let mut command = Command::new("codex");
        command.env("CODEX_HOME", home.path());
        assert!(configure_cli(&mut command, &request, None, None).is_err());
    }

    fn browser_mono_context() -> crate::agent::MonoContext {
        crate::agent::MonoContext {
            mono: crate::mono::Mono {
                browser: Some(crate::mono::browser::MonoBrowser {
                    enabled: true,
                    ardia_profile: "default".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
            root: "/monos".into(),
            executable: "/bin/monocode-gpui".into(),
            browser_database: None,
            role: Default::default(),
        }
    }
    #[test]
    fn a_codex_mono_declines_every_ardia_command_whatever_the_access() {
        for access in [
            AccessMode::FullAccess,
            AccessMode::Auto,
            AccessMode::AutoAcceptEdits,
            AccessMode::Supervised,
        ] {
            let mut p = protocol(Kind::Codex);
            p.request.settings.access = access;
            p.request.settings.mono = Some(browser_mono_context());
            let mut out = Vec::new();
            let events = p.frame(json!({"id":"a1","method":"item/commandExecution/requestApproval","params":{"command":"ardia call tabs.list","itemId":"c1"}}), &mut out).unwrap();
            assert!(
                !events.iter().any(|e| matches!(e, Event::Approval(_))),
                "{access:?}: no card for an ardia command"
            );
            let reply: Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(reply["id"], "a1");
            assert_eq!(reply["result"]["decision"], "decline", "{access:?}");
            // Also when the command arrives as an argv wrapped in a login shell.
            out.clear();
            p.frame(json!({"id":"a2","method":"item/commandExecution/requestApproval","params":{"command":["/bin/zsh","-lc","cd /w && ardia browse --json open"],"itemId":"c2"}}), &mut out).unwrap();
            let reply: Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(reply["result"]["decision"], "decline", "{access:?}");
            // The legacy request is answered with its own vocabulary.
            out.clear();
            let events = p.frame(json!({"id":"a5","method":"execCommandApproval","params":{"command":["ardia","call","tabs.list"],"callId":"c5"}}), &mut out).unwrap();
            assert!(
                !events.iter().any(|e| matches!(e, Event::Approval(_))),
                "{access:?}: no card for a legacy ardia command"
            );
            let reply: Value = serde_json::from_slice(&out).unwrap();
            assert_eq!(reply["id"], "a5");
            assert_eq!(reply["result"]["decision"], "denied", "{access:?}");
        }
        // A legacy request for another command still gets its card.
        let mut p = protocol(Kind::Codex);
        p.request.settings.mono = Some(browser_mono_context());
        let mut out = Vec::new();
        let events = p.frame(json!({"id":"a6","method":"execCommandApproval","params":{"command":["cargo","check"],"callId":"c6"}}), &mut out).unwrap();
        assert!(matches!(&events[0], Event::Approval(_)));
        // Another command still gets its card, and a plain session is not touched.
        let mut p = protocol(Kind::Codex);
        p.request.settings.mono = Some(browser_mono_context());
        let mut out = Vec::new();
        let events = p.frame(json!({"id":"a3","method":"item/commandExecution/requestApproval","params":{"command":"grep -rn ardia src","itemId":"c3"}}), &mut out).unwrap();
        assert!(matches!(&events[0], Event::Approval(_)));
        let mut plain = protocol(Kind::Codex);
        let events = plain.frame(json!({"id":"a4","method":"item/commandExecution/requestApproval","params":{"command":"ardia call tabs.list","itemId":"c4"}}), &mut out).unwrap();
        assert!(matches!(&events[0], Event::Approval(_)));
    }

    #[test]
    fn a_codex_mono_stops_the_turn_when_ardia_runs_without_asking() {
        let mut p = protocol(Kind::Codex);
        p.request.settings.access = AccessMode::FullAccess;
        p.request.settings.mono = Some(browser_mono_context());
        p.request.provider_id = Some("thread-1".into());
        p.active_turn = Some("turn-1".into());
        let mut out = Vec::new();
        p.frame(json!({"method":"item/started","params":{"item":{"id":"x1","type":"commandExecution","command":"cargo check","status":"inProgress"}}}), &mut out).unwrap();
        assert!(out.is_empty(), "another command runs on");
        let events = p.frame(json!({"method":"item/started","params":{"item":{"id":"x2","type":"commandExecution","command":"/usr/local/bin/ardia call tabs.list","status":"inProgress"}}}), &mut out).unwrap();
        let sent: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(sent["method"], "turn/interrupt");
        assert_eq!(sent["params"]["threadId"], "thread-1");
        assert_eq!(sent["params"]["turnId"], "turn-1");
        assert!(events.iter().any(
            |e| matches!(e, Event::Status(s) if s == crate::mono::browser::ardia::shell::CODEX_REFUSAL)
        ));
        // Without a turn to interrupt, the status does not claim the command was stopped.
        let mut lost = protocol(Kind::Codex);
        lost.request.settings.access = AccessMode::FullAccess;
        lost.request.settings.mono = Some(browser_mono_context());
        let mut none = Vec::new();
        let events = lost.frame(json!({"method":"item/started","params":{"item":{"id":"x3","type":"commandExecution","command":"ardia call tabs.list","status":"inProgress"}}}), &mut none).unwrap();
        assert!(none.is_empty());
        assert!(events.iter().any(
            |e| matches!(e, Event::Status(s) if s == crate::mono::browser::ardia::shell::CODEX_UNSTOPPED)
        ));
        // The interrupt's reply is ours, not the user's Stop.
        assert!(p
            .frame(json!({"id":"native-interrupt-ardia","result":{}}), &mut out)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_codex_mono_stops_the_turn_once_when_ardia_is_announced_then_asked() {
        let mut p = protocol(Kind::Codex);
        p.request.settings.access = AccessMode::Supervised;
        p.request.settings.mono = Some(browser_mono_context());
        p.request.provider_id = Some("thread-1".into());
        p.active_turn = Some("turn-1".into());
        let refusal = |events: &[Event]| {
            events
                .iter()
                .filter(|e| matches!(e, Event::Status(s) if s == crate::mono::browser::ardia::shell::CODEX_REFUSAL))
                .count()
        };
        // Codex announces the command, then asks about it, for the same item.
        let mut out = Vec::new();
        let started = p.frame(json!({"method":"item/started","params":{"item":{"id":"c1","type":"commandExecution","command":"ardia call tabs.list","status":"inProgress"}}}), &mut out).unwrap();
        let interrupt: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(interrupt["method"], "turn/interrupt");
        assert_eq!(interrupt["params"]["turnId"], "turn-1");
        out.clear();
        let asked = p.frame(json!({"id":"a1","method":"item/commandExecution/requestApproval","params":{"command":"ardia call tabs.list","itemId":"c1"}}), &mut out).unwrap();
        assert!(
            !asked.iter().any(|e| matches!(e, Event::Approval(_))),
            "no card for an ardia command"
        );
        let reply: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(reply["id"], "a1");
        assert_eq!(reply["result"]["decision"], "decline");
        assert_eq!(
            refusal(&started) + refusal(&asked),
            1,
            "the refusal is shown once"
        );
        // An approval request for an item that was not announced still shows its status.
        out.clear();
        let alone = p.frame(json!({"id":"a2","method":"item/commandExecution/requestApproval","params":{"command":"ardia call tabs.list","itemId":"c2"}}), &mut out).unwrap();
        assert_eq!(refusal(&alone), 1);
    }

    #[test]
    fn every_claude_mono_launch_denies_the_ardia_shell_route() {
        let mono = Settings {
            mono: Some(browser_mono_context()),
            ..Default::default()
        };
        // Browser off, unavailable or attached (the attached one has it in `claude_disallowed`).
        assert_eq!(unattached_shell_deny(&mono, false), Some("Bash(ardia:*)"));
        assert_eq!(unattached_shell_deny(&mono, true), None);
        let plain = Settings::default();
        assert_eq!(unattached_shell_deny(&plain, false), None, "not a Mono run");
        let text_only = Settings {
            text_only: true,
            ..mono
        };
        assert_eq!(
            unattached_shell_deny(&text_only, false),
            None,
            "no tools at all"
        );
    }
    #[test]
    fn codex_is_told_why_an_enabled_browser_could_not_be_attached() {
        use crate::mono::browser::Attach;
        let mut p = protocol(Kind::Codex);
        p.request.settings.mono = Some(browser_mono_context());
        let runtime = apply_browser(&mut p.request.settings, |_| {
            Attach::Unavailable("no extension token is saved".into())
        });
        assert!(runtime.is_none() && !p.request.settings.browser_available);
        let mut out = Vec::new();
        p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
        let started: Value = String::from_utf8_lossy(&out)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|message| message["method"] == "thread/start")
            .unwrap();
        let rules = started["params"]["developerInstructions"].as_str().unwrap();
        assert!(rules.contains("could not be attached"), "{rules}");
        assert!(rules.contains("no extension token is saved"));
    }
    #[test]
    fn apply_browser_keeps_off_and_text_only_launches_silent() {
        use crate::mono::browser::Attach;
        let mut settings = Settings {
            mono: Some(browser_mono_context()),
            ..Default::default()
        };
        assert!(apply_browser(&mut settings, |_| Attach::Off).is_none());
        assert!(!settings.browser_available && settings.browser_unavailable.is_none());
        settings.text_only = true;
        let runtime = apply_browser(&mut settings, |_| panic!("not resolved for text-only"));
        assert!(runtime.is_none() && settings.browser_unavailable.is_none());
    }
    #[test]
    fn operator_thread_access_keeps_the_codex_app_bridge_reachable_on_later_turns() {
        for plan in [false, true] {
            let mut p = protocol(Kind::Codex);
            p.request.settings.operator_enabled = true;
            p.request.settings.plan = plan;
            assert!(!p.request.settings.operator);
            assert_eq!(p.codex_access().2["networkAccess"], true);
            let mut out = Vec::new();
            p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
            p.frame(json!({"id":2,"result":{"thread":{"id":"saved"}}}), &mut out)
                .unwrap();
            let started: Value = String::from_utf8_lossy(&out)
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .find(|message| message["method"] == "turn/start")
                .unwrap();
            assert_eq!(started["params"]["sandboxPolicy"]["networkAccess"], true);
            if plan {
                assert_eq!(started["params"]["sandboxPolicy"]["type"], "readOnly");
            }
        }
    }
    #[test]
    fn a_claude_launch_with_a_compact_window_drops_an_inherited_auto_compact_switch_off() {
        let removed = |kind: Kind, own: &[(&str, &str)]| {
            let mut request = protocol(kind).request;
            request
                .settings
                .environment
                .extend(own.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())));
            let mut command = Command::new("claude");
            keep_claude_auto_compact_on(&mut command, &request);
            let mut names: Vec<String> = command
                .get_envs()
                .filter(|(_, v)| v.is_none())
                .map(|(k, _)| k.to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        let window = (crate::context::COMPACT_WINDOW_ENV, "400000");
        assert_eq!(
            removed(Kind::Claude, &[window]),
            ["DISABLE_AUTO_COMPACT", "DISABLE_COMPACT"]
        );
        assert!(removed(Kind::Claude, &[]).is_empty());
        assert_eq!(
            removed(Kind::Claude, &[window, ("DISABLE_AUTO_COMPACT", "1")]),
            ["DISABLE_COMPACT"]
        );
        assert!(removed(Kind::Codex, &[window]).is_empty());
    }
    #[test]
    fn context_reports_use_the_latest_request_and_include_cached_tokens() {
        let mut codex = protocol(Kind::Codex);
        let events = codex.frame(json!({"method":"thread/tokenUsage/updated","params":{"tokenUsage":{"last":{"totalTokens":4200},"total":{"totalTokens":99000},"modelContextWindow":272000}}}),&mut Vec::new()).unwrap();
        assert_eq!(
            events,
            vec![Event::Context {
                used: Some(4200),
                window: Some(272000)
            }]
        );
        let mut claude = protocol(Kind::Claude);
        let events = claude.frame(json!({"type":"assistant","message":{"content":[],"usage":{"input_tokens":100,"cache_read_input_tokens":9000,"cache_creation_input_tokens":500,"output_tokens":25}}}),&mut Vec::new()).unwrap();
        assert_eq!(
            events,
            vec![Event::Context {
                used: Some(9625),
                window: None
            }]
        );
        assert!(claude.frame(json!({"type":"assistant","parent_tool_use_id":"subagent","message":{"content":[],"usage":{"input_tokens":999999}}}),&mut Vec::new()).unwrap().is_empty());
        let events = claude.frame(json!({"type":"result","usage":{"input_tokens":90000,"iterations":[{"input_tokens":1000},{"input_tokens":2000,"output_tokens":50}]},"modelUsage":{"model":{"contextWindow":200000}}}),&mut Vec::new()).unwrap();
        assert!(events.contains(&Event::Context {
            used: Some(2050),
            window: Some(200000)
        }));
    }
    #[test]
    fn claude_replayed_task_notification_result_does_not_end_the_turn() {
        let mut claude = protocol(Kind::Claude);
        let replayed = json!({"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","origin":{"kind":"task-notification"}});
        assert!(!claude_turn_result(&replayed));
        let events = claude.frame(replayed, &mut Vec::new()).unwrap();
        assert!(!events.contains(&Event::Done));
        assert!(!claude.done);
        // A task that finishes during the session wakes a real turn, which ends.
        let woken = json!({"type":"result","num_turns":1,"result":"Done.","origin":{"kind":"task-notification"}});
        assert!(claude
            .frame(woken, &mut Vec::new())
            .unwrap()
            .contains(&Event::Done));
    }
    #[test]
    fn claude_replayed_task_notification_result_drops_its_usage_limit() {
        let mut claude = protocol(Kind::Claude);
        claude.frame(json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1}}), &mut Vec::new()).unwrap();
        assert!(claude.claude_usage_limit.is_some());
        claude.frame(json!({"type":"result","num_turns":0,"result":"","origin":{"kind":"task-notification"}}), &mut Vec::new()).unwrap();
        assert!(claude.claude_usage_limit.is_none());
        let error = claude.frame(json!({"type":"result","is_error":true,"num_turns":1,"result":"Something else went wrong"}), &mut Vec::new()).unwrap_err();
        assert_eq!(error, "Something else went wrong");
    }
    #[test]
    fn codex_handshake_stream_snapshot_and_resume() {
        let mut p = protocol(Kind::Codex);
        p.request.provider_id = Some("saved".into());
        let mut out = Vec::new();
        p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
        assert!(String::from_utf8_lossy(&out).contains("thread/resume"));
        let resumed: Value = String::from_utf8_lossy(&out)
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|message| message["method"] == "thread/resume")
            .unwrap();
        assert_eq!(resumed["params"]["threadId"], "saved");
        assert_eq!(resumed["params"]["excludeTurns"], true);
        p.frame(json!({"id":2,"result":{"thread":{"id":"saved"}}}), &mut out)
            .unwrap();
        let e = p
            .frame(
                json!({"method":"item/agentMessage/delta","params":{"itemId":"a","delta":"Hi\n"}}),
                &mut out,
            )
            .unwrap();
        assert_eq!(e, vec![Event::BeginAssistant, Event::Text("Hi\n".into())]);
        assert_eq!(p.frame(json!({"method":"item/completed","params":{"item":{"type":"agentMessage","id":"a","text":"Hi\n\n"}}}), &mut out).unwrap(),vec![Event::Text("\n".into())]);
        assert_eq!(
            p.frame(
                json!({"method":"turn/completed","params":{"turn":{"status":"completed"}}}),
                &mut out
            )
            .unwrap(),
            vec![Event::Done]
        );
    }
    #[test]
    fn claude_stream_and_completed_snapshot_do_not_duplicate() {
        let mut p = protocol(Kind::Claude);
        let mut out = Vec::new();
        p.frame(
            json!({"type":"stream_event","event":{"type":"message_start"}}),
            &mut out,
        )
        .unwrap();
        p.frame(json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hello 🙂"}}}), &mut out).unwrap();
        assert!(p.frame(json!({"type":"assistant","message":{"content":[{"type":"text","text":"Hello 🙂"}]}}), &mut out).unwrap().is_empty());
        assert!(p
            .frame(
                json!({"type":"result","is_error":true,"result":"Login required"}),
                &mut out
            )
            .unwrap_err()
            .contains("Login"));
    }
    #[test]
    fn unknown_server_requests_are_resolved_and_errors_surface() {
        let mut p = protocol(Kind::Codex);
        let mut out = Vec::new();
        p.frame(
            json!({"id":"req-1","method":"unsupported/request","params":{}}),
            &mut out,
        )
        .unwrap();
        assert!(String::from_utf8_lossy(&out).contains("req-1"));
        assert!(p
            .frame(
                json!({"id":2,"error":{"message":"Resume failed"}}),
                &mut out
            )
            .unwrap_err()
            .contains("Resume failed"));
    }
    #[test]
    fn browser_cards_can_be_answered_in_every_access_mode_but_plan_read_only_and_unattended() {
        for kind in [Kind::Claude, Kind::Codex] {
            let mut settings = protocol(kind).request.settings;
            for access in [
                AccessMode::Supervised,
                AccessMode::AutoAcceptEdits,
                AccessMode::Auto,
                AccessMode::FullAccess,
            ] {
                settings.access = access;
                assert!(can_answer_browser_cards(true, &settings), "{access:?}");
                assert!(!can_answer_browser_cards(false, &settings), "{access:?}");
            }
            settings.access = AccessMode::ReadOnly;
            assert!(!can_answer_browser_cards(true, &settings));
            settings.access = AccessMode::FullAccess;
            settings.plan = true;
            assert!(!can_answer_browser_cards(true, &settings));
        }
    }
    #[test]
    fn a_warm_process_is_reused_only_at_the_same_browser_level() {
        use crate::mono::browser::{BrowserLevel, MonoBrowser};
        let mono = crate::mono::Mono::default();
        let key = |trust| {
            let mut request = protocol(Kind::Claude).request;
            request.settings.mono = Some(crate::agent::MonoContext {
                mono: crate::mono::Mono {
                    browser: Some(MonoBrowser {
                        trust,
                        ..Default::default()
                    }),
                    ..mono.clone()
                },
                root: "/tmp/mono".into(),
                executable: "/bin/app".into(),
                browser_database: None,
                role: Default::default(),
            });
            parked::key(&request)
        };
        assert_eq!(key(BrowserLevel::Act), key(BrowserLevel::Act));
        assert_ne!(key(BrowserLevel::Act), key(BrowserLevel::ReadOnly));
    }
    #[test]
    fn a_warm_process_is_not_reused_across_a_change_of_the_browser_outcome() {
        let context = browser_mono_context();
        let key = |available: bool, unavailable: Option<&str>| {
            let mut request = protocol(Kind::Claude).request;
            request.settings.mono = Some(context.clone());
            request.settings.browser_available = available;
            request.settings.browser_unavailable = unavailable.map(str::to_owned);
            parked::key(&request)
        };
        let attached = key(true, None);
        let no_token = key(false, Some("no extension token is saved"));
        let off = key(false, None);
        assert_eq!(attached, key(true, None));
        // Token saved after an unavailable run, and the reverse.
        assert_ne!(no_token, attached);
        assert_ne!(attached, no_token);
        assert_ne!(no_token, off);
        assert_ne!(
            no_token,
            key(false, Some("node or npx was not found on PATH"))
        );
    }
    #[test]
    fn the_unavailable_reason_reaches_the_claude_system_prompt_text() {
        use crate::mono::browser::Attach;
        let mut settings = Settings {
            mono: Some(browser_mono_context()),
            ..Default::default()
        };
        let runtime = apply_browser(&mut settings, |_| {
            Attach::Unavailable("Google Chrome was not found".into())
        });
        // The Claude launch builds its system prompt from exactly these inputs.
        let rules = crate::mono::browser::launch_instructions(
            settings.mono.as_ref().unwrap(),
            runtime.is_some(),
            settings.browser_unavailable.as_deref(),
        );
        assert!(rules.contains("Google Chrome was not found"), "{rules}");
        assert!(rules.contains("could not be attached"));
    }
    fn chief_context() -> crate::agent::MonoContext {
        crate::agent::MonoContext {
            role: crate::agent::Role::Chief(Default::default()),
            ..browser_mono_context()
        }
    }
    #[test]
    fn a_chief_run_has_no_built_in_tool_no_browser_and_no_other_mcp_server() {
        // Claude: no built-in tool, only the servers the launch adds, no skills or commands.
        assert_eq!(CHIEF_CLAUDE_ARGS[..2], ["--tools", ""]);
        assert!(CHIEF_CLAUDE_ARGS.contains(&"--strict-mcp-config"));
        assert!(CHIEF_CLAUDE_ARGS.contains(&"--disable-slash-commands"));
        // Supervised, never auto or full access: only the allowlisted app tool runs unasked.
        assert_eq!(CHIEF_PERMISSION_MODE, AccessMode::Supervised.claude());
        for tool in ["Bash", "Read", "Edit", "WebFetch", "Task"] {
            assert!(!CHIEF_CLAUDE_ARGS.contains(&tool));
        }
        // The browser is never resolved for a Chief, whatever the Mono data says.
        let mut settings = Settings {
            mono: Some(chief_context()),
            ..Default::default()
        };
        let runtime = apply_browser(&mut settings, |_| panic!("a Chief resolves no browser"));
        assert!(runtime.is_none());
        assert!(!settings.browser_available);
        assert!(settings.browser_unavailable.is_none());
        // Its one MCP server is the app tool, started in the Chief's mode.
        let environment = crate::mono::bridge::Server::start()
            .unwrap()
            .0
            .environment(9);
        let server = crate::mono::bridge::mcp_server(settings.mono.as_ref(), &environment).unwrap();
        assert_eq!(server["args"], json!(["app-mcp", "--chief"]));
        let description = crate::mono::bridge::tool_definitions_for(true)[0]["description"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(description.contains("chief.overview"));
        assert!(!description.contains("sessions.start"));
        // Every other harness is refused before anything starts.
        for kind in [Kind::Codex, Kind::OpenCode, Kind::Cursor] {
            let mut request = protocol(kind).request;
            request.settings.mono = Some(chief_context());
            let error = run_operation(
                request,
                Arc::new(AtomicBool::new(false)),
                None,
                false,
                false,
                false,
                |_| Ok(()),
            )
            .unwrap_err();
            assert_eq!(error, CHIEF_HARNESS_REFUSAL);
        }
    }
    #[test]
    fn approvals_wait_for_a_decision_and_keep_the_requested_input() {
        let mut codex = protocol(Kind::Codex);
        let mut out = Vec::new();
        let events = codex.frame(json!({"id":"permission-1","method":"item/commandExecution/requestApproval","params":{"command":"cargo build","itemId":"c1"}}), &mut out).unwrap();
        let Event::Approval(approval) = &events[0] else {
            panic!("expected an approval")
        };
        assert!(
            out.is_empty(),
            "never answer an approval before a native decision"
        );
        codex
            .respond(
                Control {
                    id: approval.id.clone(),
                    decision: Decision::Deny,
                },
                &mut out,
            )
            .unwrap();
        let response: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(response["id"], "permission-1");
        assert_eq!(response["result"]["decision"], "decline");
        let mut claude = protocol(Kind::Claude);
        out.clear();
        let input = json!({"file_path":"/work/example.rs","content":"approved"});
        let events = claude.frame(json!({"type":"control_request","request_id":"permission-2","request":{"subtype":"can_use_tool","tool_name":"Write","input":input}}), &mut out).unwrap();
        let Event::Approval(approval) = &events[0] else {
            panic!("expected an approval")
        };
        assert!(out.is_empty());
        claude
            .respond(
                Control {
                    id: approval.id.clone(),
                    decision: Decision::Allow,
                },
                &mut out,
            )
            .unwrap();
        let response: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(response["response"]["request_id"], "permission-2");
        assert_eq!(response["response"]["response"]["behavior"], "allow");
        assert_eq!(response["response"]["response"]["updatedInput"], input);
    }
    /// Sends one Claude permission request, answers it, and returns the card and the reply.
    fn claude_answer(suggestions: Option<Value>, decision: Decision) -> (Approval, Value) {
        let mut claude = protocol(Kind::Claude);
        let mut request = json!({"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"touch probe.txt"}});
        if let Some(suggestions) = suggestions {
            request["permission_suggestions"] = suggestions;
        }
        let mut out = Vec::new();
        let events = claude
            .frame(
                json!({"type":"control_request","request_id":"permission","request":request}),
                &mut out,
            )
            .unwrap();
        let [Event::Approval(card)] = events.as_slice() else {
            panic!("expected an approval, got {events:?}")
        };
        claude
            .respond(
                Control {
                    id: card.id.clone(),
                    decision,
                },
                &mut out,
            )
            .unwrap();
        let reply: Value = serde_json::from_slice(&out).unwrap();
        (card.clone(), reply["response"]["response"].clone())
    }
    #[test]
    fn approvals_carry_the_risk_of_what_they_ask() {
        // A folder that exists on every platform.
        let dir = tempfile::tempdir().unwrap();
        // The temporary folder's own name starts with a dot, as no project's does.
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        let at = |kind| {
            let mut protocol = protocol(kind);
            protocol.request.cwd = project.clone();
            protocol
        };
        let mut out = Vec::new();
        let events = at(Kind::Claude)
            .frame(
                json!({"type":"control_request","request_id":"p","request":{
                    "subtype":"can_use_tool","tool_name":"Bash","input":{"command":"touch a"}}}),
                &mut out,
            )
            .unwrap();
        let [Event::Approval(card)] = events.as_slice() else {
            panic!("expected an approval, got {events:?}")
        };
        assert_eq!(card.risk, Risk::Medium);

        let mut codex = at(Kind::Codex);
        codex.codex_tool(
            &json!({"type":"fileChange","id":"edit","status":"inProgress",
                    "changes":[{"path":"a.rs","diff":"x","kind":{"type":"update"}}]}),
            false,
            &mut Vec::new(),
        );
        for (request, expected) in [
            (
                json!({"id":"a","method":"item/fileChange/requestApproval","params":{"itemId":"edit"}}),
                Risk::Low,
            ),
            (
                json!({"id":"b","method":"item/commandExecution/requestApproval","params":{"command":"git push","itemId":"c"}}),
                Risk::High,
            ),
        ] {
            let events = codex.frame(request, &mut out).unwrap();
            let Some(Event::Approval(card)) = events.first() else {
                panic!("expected an approval, got {events:?}")
            };
            assert_eq!(card.risk, expected);
        }
    }
    #[test]
    fn a_codex_change_without_a_path_is_high() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        std::fs::create_dir(&project).unwrap();
        for nameless in [
            json!({"diff":"x","kind":{"type":"update"}}),
            json!({"path":7,"diff":"x","kind":{"type":"update"}}),
            json!({"path":"b.rs","diff":"x","kind":{"type":"update","move_path":7}}),
        ] {
            let mut codex = protocol(Kind::Codex);
            codex.request.cwd = project.clone();
            codex.codex_tool(
                &json!({"type":"fileChange","id":"edit","status":"inProgress","changes":[
                    {"path":"a.rs","diff":"x","kind":{"type":"update"}},
                    nameless.clone()]}),
                false,
                &mut Vec::new(),
            );
            let request = json!({"id":"a","method":"item/fileChange/requestApproval","params":{"itemId":"edit"}});
            let events = codex.frame(request, &mut Vec::new()).unwrap();
            let Some(Event::Approval(card)) = events.first() else {
                panic!("expected an approval, got {events:?}")
            };
            assert_eq!(card.risk, Risk::High, "{nameless}");
        }
    }
    #[test]
    fn claude_question_headers_are_kept() {
        let mut claude = protocol(Kind::Claude);
        let events = claude
            .frame(
                json!({"type":"control_request","request_id":"q","request":{
                "subtype":"can_use_tool","tool_name":"AskUserQuestion","input":{"questions":[
                    {"header":"Format","question":"Which format?","options":[{"label":"A"}]},
                    {"header":"Only a header","options":[{"label":"B"}]},
                ]}}}),
                &mut Vec::new(),
            )
            .unwrap();
        let question = events
            .iter()
            .find_map(|event| match event {
                Event::Question(question) => Some(question),
                _ => None,
            })
            .unwrap();
        assert_eq!(question.items[0].header, "Format");
        // It already stands in for the question, so it is not said twice.
        assert_eq!(question.items[1].header, "");
    }
    #[test]
    fn claude_session_approval_never_names_a_settings_file() {
        let suggestions = json!([
            {"type":"addRules","behavior":"allow","destination":"localSettings",
             "rules":[{"toolName":"Bash","ruleContent":"touch probe.txt"}]},
            {"type":"setMode","mode":"acceptEdits","destination":"session"},
        ]);
        let (card, reply) = claude_answer(Some(suggestions.clone()), Decision::Session);
        assert!(card.can_remember);
        assert_eq!(reply["behavior"], "allow");
        assert_eq!(reply["updatedInput"]["command"], "touch probe.txt");
        // The card asks about a shell command: accepted edits are not part of the answer.
        assert_eq!(
            reply["updatedPermissions"],
            json!([
                {"type":"addRules","behavior":"allow","destination":"session",
                 "rules":[{"toolName":"Bash","ruleContent":"touch probe.txt"}]},
            ])
        );
        for decision in [Decision::Allow, Decision::Deny] {
            let (_, reply) = claude_answer(Some(suggestions.clone()), decision);
            assert!(reply.get("updatedPermissions").is_none(), "{reply}");
        }
    }
    #[test]
    fn claude_request_with_nothing_to_remember_is_allow_once() {
        for suggestions in [
            None,
            Some(json!([])),
            Some(json!([{"type":"removeRules","destination":"localSettings"}])),
        ] {
            let (card, reply) = claude_answer(suggestions, Decision::Session);
            assert!(card.can_allow_once && !card.can_remember);
            assert_eq!(reply["behavior"], "allow");
            assert!(reply.get("updatedPermissions").is_none(), "{reply}");
        }
    }
    #[test]
    fn selected_model_effort_and_access_reach_the_codex_turn() {
        let mut p = protocol(Kind::Codex);
        p.request.model = Some("selected-model".into());
        p.request.settings.effort = Some("high".into());
        p.request.settings.access = AccessMode::AutoAcceptEdits;
        let mut out = Vec::new();
        p.frame(json!({"id":1,"result":{}}), &mut out).unwrap();
        let rows: Vec<Value> = String::from_utf8_lossy(&out)
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(rows[1]["params"]["sandbox"], "workspace-write");
        out.clear();
        p.frame(
            json!({"id":2,"result":{"thread":{"id":"thread"},"model":"selected-model"}}),
            &mut out,
        )
        .unwrap();
        let row: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(row["params"]["model"], "selected-model");
        assert_eq!(row["params"]["effort"], "high");
        assert_eq!(row["params"]["sandboxPolicy"]["type"], "workspaceWrite");
        assert_eq!(row["params"]["approvalsReviewer"], "user");
    }
    #[test]
    fn codex_tool_deltas_settle_to_one_completed_snapshot() {
        let mut p = protocol(Kind::Codex);
        let mut out = Vec::new();
        let started = p.frame(json!({"method":"item/started","params":{"item":{"id":"cmd-1","type":"commandExecution","command":"cargo check","status":"inProgress"}}}), &mut out).unwrap();
        assert!(
            matches!(&started[0], Event::Tool(t) if t.state == ToolState::Running && t.summary() == ("Run".into(), "cargo check".into()))
        );
        p.frame(json!({"method":"item/commandExecution/outputDelta","params":{"itemId":"cmd-1","delta":"Checking 🙂"}}), &mut out).unwrap();
        let completed = p.frame(json!({"method":"item/completed","params":{"item":{"id":"cmd-1","type":"commandExecution","command":"cargo check","status":"completed","aggregatedOutput":"Checking 🙂\nFinished"}}}), &mut out).unwrap();
        assert!(
            matches!(&completed[0], Event::Tool(t) if t.id == "cmd-1" && t.state == ToolState::Completed && t.output == "Checking 🙂\nFinished")
        );
        assert_eq!(p.tools.len(), 1);
    }
    #[test]
    fn codex_live_tool_preserves_argv_and_semantic_rollout_metadata() {
        let mut protocol = protocol(Kind::Codex);
        let mut out = Vec::new();
        let command = json!(["/bin/zsh", "-lc", "sed -n '8,20p' 'src/my file.rs'"]);
        let events = protocol.frame(json!({"method":"item/started","params":{"item":{"id":"read","type":"commandExecution","command":command,"parsed_cmd":[{"type":"read","path":"/repo/src/my file.rs"}],"cwd":"/repo","status":"inProgress"}}}), &mut out).unwrap();
        let Event::Tool(call) = &events[0] else {
            panic!()
        };
        assert_eq!(call.summary(), ("Read".into(), "src/my file.rs".into()));
        assert_eq!(
            call.presentation().command.as_deref(),
            Some("sed -n '8,20p' 'src/my file.rs'")
        );
        assert_eq!(
            serde_json::from_str::<Value>(&call.input).unwrap()["command"],
            command
        );
        let events = protocol.frame(json!({"method":"item/completed","params":{"item":{"id":"read","type":"commandExecution","status":"failed","aggregatedOutput":"permission denied","exitCode":1}}}), &mut out).unwrap();
        let Event::Tool(call) = &events[0] else {
            panic!()
        };
        assert_eq!(call.summary().0, "Read");
        assert_eq!(call.output, "permission denied");
        assert_eq!(call.state, ToolState::Failed);
        assert_eq!(
            serde_json::from_str::<Value>(&call.input).unwrap()["command"],
            command
        );
    }
    #[test]
    fn claude_tool_input_and_result_keep_identity_and_failure() {
        let mut p = protocol(Kind::Claude);
        let mut out = Vec::new();
        p.frame(json!({"type":"stream_event","event":{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"read-1","name":"Read"}}}), &mut out).unwrap();
        p.frame(json!({"type":"stream_event","event":{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"file_path\":\"src/main.rs\"}"}}}), &mut out).unwrap();
        let input = p.tools["read-1"].summary();
        assert_eq!(input, ("Read".into(), "src/main.rs".into()));
        p.frame(json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"read-1","name":"Read","input":{"file_path":"src/main.rs"}}]}}), &mut out).unwrap();
        let events = p.frame(json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"read-1","is_error":true,"content":[{"type":"text","text":"File missing"}]}]}}), &mut out).unwrap();
        assert!(
            matches!(&events[0], Event::Tool(t) if t.id == "read-1" && t.state == ToolState::Failed && t.output == "File missing")
        );
        assert_eq!(p.tools.len(), 1);
    }
    #[test]
    fn claude_partial_tool_input_waits_until_it_parses() {
        let mut p = protocol(Kind::Claude);
        let mut out = Vec::new();
        p.frame(json!({"type":"stream_event","event":{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"sh","name":"Bash"}}}), &mut out).unwrap();
        let events = p.frame(json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"command\": \"git status"}}}), &mut out).unwrap();
        assert!(events.is_empty());
        assert_eq!(p.tools["sh"].input, "");
        let events = p.frame(json!({"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":" --short\"}"}}}), &mut out).unwrap();
        let Event::Tool(call) = &events[0] else {
            panic!()
        };
        assert_eq!(call.input, r#"{"command": "git status --short"}"#);
    }
}

#[cfg(all(test, unix))]
mod process_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    fn fixture(script: &str) -> (tempfile::TempDir, Request) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("provider");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let request = Request {
            kind: Kind::Codex,
            binary: path,
            cwd: tmp.path().into(),
            prompt: "hello".into(),
            provider_id: None,
            model: None,
            settings: Default::default(),
        };
        (tmp, request)
    }
    #[test]
    fn cancellation_reaps_child_and_descendant_promptly() {
        for kind in Kind::ALL {
            let (_tmp, mut request) =
                fixture("#!/bin/sh\nsleep 60 &\nprintf ready > ready\nwait\n");
            request.kind = kind;
            request.settings.access = AccessMode::ReadOnly;
            let ready = request.cwd.join("ready");
            let cancel = Arc::new(AtomicBool::new(false));
            let stop = cancel.clone();
            let timer = thread::spawn(move || {
                // Wait until the descendant exists, then measure cancellation
                // independently of provider startup and test-runner load.
                let deadline = Instant::now() + Duration::from_secs(60);
                while !ready.exists() && Instant::now() < deadline {
                    thread::sleep(Duration::from_millis(5));
                }
                let started = ready.exists();
                let stopped_at = Instant::now();
                stop.store(true, Ordering::Relaxed);
                (started, stopped_at)
            });
            assert_eq!(run(request, cancel, |_| Ok(())).unwrap_err(), "Stopped");
            let (started, stopped_at) = timer.join().unwrap();
            assert!(started, "{} fixture did not start", kind.label());
            assert!(
                // Hang guard only: the descendant sleeps 60 s.
                stopped_at.elapsed() < Duration::from_secs(30),
                "{} cancellation must not wait on provider output",
                kind.label()
            );
        }
    }
    #[test]
    fn perf_replay_streams_a_whole_claude_turn() {
        // scripts/perf/fake-claude-stream.py stands in for `claude` when
        // profiling; it has to keep speaking the protocol this parser reads.
        if std::process::Command::new("python3")
            .arg("--version")
            .output()
            .is_err()
        {
            return;
        }
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/perf/fake-claude-stream.py");
        let tmp = tempfile::tempdir().unwrap();
        let mut request = Request {
            kind: Kind::Claude,
            binary: script,
            cwd: tmp.path().into(),
            prompt: "stream".into(),
            provider_id: None,
            model: None,
            settings: Default::default(),
        };
        request
            .settings
            .environment
            .insert("REPLAY_SECONDS".into(), "0.4".into());
        request
            .settings
            .environment
            .insert("REPLAY_INTERVAL_MS".into(), "10".into());
        let (mut text, mut done) = (String::new(), false);
        run(request, Arc::new(AtomicBool::new(false)), |events| {
            for event in events {
                match event {
                    Event::Text(t) => text.push_str(&t),
                    Event::Done => done = true,
                    _ => {}
                }
            }
            Ok(())
        })
        .unwrap();
        assert!(done, "the replay's result must end the turn");
        assert_eq!(text.chars().count(), 40 * 16);
        assert!(text.starts_with("## Step 1: tighten the frame loop"));
    }
    #[test]
    fn crash_preserves_coalesced_partial_text() {
        // Read initialization before exiting so startup cannot race a closed stdin.
        let (_tmp, request) = fixture(
            "#!/bin/sh\nIFS= read -r init\nprintf '%s\\n' '{\"method\":\"item/agentMessage/delta\",\"params\":{\"itemId\":\"a\",\"delta\":\"partial\"}}'\n",
        );
        let mut text = String::new();
        let result = run(request, Arc::new(AtomicBool::new(false)), |events| {
            for event in events {
                if let Event::Text(t) = event {
                    text.push_str(&t);
                }
            }
            Ok(())
        });
        assert!(result.unwrap_err().contains("exited"));
        assert_eq!(text, "partial");
    }
    #[test]
    fn large_history_and_tool_frames_complete_the_turn() {
        let (_tmp, mut request) = fixture(
            r#"#!/usr/bin/env python3
import json, sys
payload = 'x' * (3 * 1024 * 1024) + 'end'
def send(value):
    print(json.dumps(value), flush=True)
for line in sys.stdin:
    value = json.loads(line)
    if value.get('id') == 1:
        send({'id': 1, 'result': {}})
    elif value.get('id') == 2:
        assert value['method'] == 'thread/resume'
        send({'id': 2, 'result': {'thread': {'id': 'large-thread', 'turns': [
            {'items': [{'id': 'history', 'type': 'agentMessage', 'text': payload}]}
        ]}}})
    elif value.get('id') == 3:
        send({'method': 'item/started', 'params': {'item': {
            'id': 'large-tool', 'type': 'commandExecution', 'command': 'large output', 'status': 'inProgress'
        }}})
        send({'method': 'item/completed', 'params': {'item': {
            'id': 'large-tool', 'type': 'commandExecution', 'status': 'completed', 'aggregatedOutput': payload
        }}})
        send({'method': 'item/agentMessage/delta', 'params': {'itemId': 'answer', 'delta': 'Complete'}})
        send({'method': 'turn/completed', 'params': {'turn': {'status': 'completed'}}})
"#,
        );
        request.provider_id = Some("large-thread".into());
        let mut text = String::new();
        let mut output = String::new();
        let mut done = false;
        run(request, Arc::new(AtomicBool::new(false)), |events| {
            for event in events {
                match event {
                    Event::Text(delta) => text.push_str(&delta),
                    Event::Tool(tool)
                        if tool.id == "large-tool" && tool.state == ToolState::Completed =>
                    {
                        output = tool.output;
                    }
                    Event::Done => done = true,
                    _ => {}
                }
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(text, "Complete");
        assert!(output.ends_with("end"));
        assert!(done);
    }

    #[test]
    fn malformed_provider_json_fails() {
        // Exercise JSON parsing after startup, rather than a broken initialization pipe.
        let (_tmp, request) = fixture("#!/bin/sh\nIFS= read -r init\nprintf '{invalid json\\n'\n");
        let error = run(request, Arc::new(AtomicBool::new(false)), |_| Ok(())).unwrap_err();
        assert!(error.starts_with("Invalid provider JSON:"), "{error}");
    }

    /// A fake Antigravity binary. `snippet` defines `custom(method, params, id)`, which returns
    /// True when it answered the request itself.
    const AGY_HEADER: &str = r#"#!/usr/bin/env python3
import json, os, sys
HERE = os.path.dirname(os.path.abspath(sys.argv[0]))
def send(value):
    print(json.dumps(value), flush=True)
def ok(id, result):
    return {'jsonrpc': '2.0', 'id': id, 'result': result}
def fail(id, message):
    return {'jsonrpc': '2.0', 'id': id, 'error': {'code': -32603, 'message': message}}
def note(name, text):
    with open(os.path.join(HERE, name), 'w') as f:
        f.write(text)
SESSION = json.loads('''{"sessionId":"c8775056","models":{"availableModels":[{"modelId":"gemini-4-neon-high","name":"Gemini 4 Neon (High)"}]},
"modes":{"currentModeId":"default","availableModes":[{"id":"default","name":"Default"},{"id":"accept-edits","name":"Accept edits"},{"id":"auto","name":"Auto"},{"id":"plan","name":"Plan"}]},
"configOptions":[
{"id":"model","name":"Model","category":"model","type":"select","currentValue":"gemini-4-neon","options":[{"value":"gemini-4-neon","name":"Gemini 4 Neon"},{"value":"gemini-4-carbon","name":"Gemini 4 Carbon"},{"value":"claude-opus-5-5","name":"Claude Opus 5.5"},{"value":"gpt-oss-120b-medium","name":"GPT-OSS 120B (Medium)"}]},
{"id":"thought_level","name":"Thinking Level","category":"thought_level","type":"select","currentValue":"high","options":[{"value":"low","name":"Low"},{"value":"medium","name":"Medium"},{"value":"high","name":"High"},{"value":"xhigh","name":"Extra"}]},
{"id":"mode","name":"Mode","category":"mode","type":"select","currentValue":"default","options":[{"value":"default","name":"Default"},{"value":"accept-edits","name":"Accept edits"},{"value":"auto","name":"Auto"},{"value":"plan","name":"Plan"}]}],
"_meta":{}}''')
"#;
    const AGY_LOOP: &str = r#"
if os.path.basename(sys.argv[0]) == 'agy' and sys.argv[1:] != ['acp']:
    sys.stdin.read()
    sys.exit(0)
note('argv', ' '.join(sys.argv[1:]))
note('cwd', os.getcwd())
for line in sys.stdin:
    msg = json.loads(line)
    method, id, params = msg.get('method'), msg.get('id'), msg.get('params', {})
    if id is None:
        continue
    if custom(method, params, id):
        continue
    if method == 'initialize':
        send(ok(id, {'protocolVersion': 1}))
    elif method == 'session/new':
        send(ok(id, SESSION))
    else:
        send(ok(id, {}))
"#;
    const AGY_PLAIN: &str = "def custom(method, params, id):\n    return False\n";
    const AGY_REPLY: &str = r#"def custom(method, params, id):
    if method == 'session/set_mode':
        note('mode', params['modeId'])
    if method == 'session/prompt':
        send({'jsonrpc': '2.0', 'method': 'session/update', 'params': {'sessionId': SESSION['sessionId'], 'update': {'sessionUpdate': 'agent_message_chunk', 'content': {'type': 'text', 'text': 'pong'}}}})
        send(ok(id, {'stopReason': 'end_turn'}))
        return True
    return False
"#;
    fn agy(name: &str, snippet: &str) -> (tempfile::TempDir, Request) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(name);
        std::fs::write(&path, format!("{AGY_HEADER}{snippet}{AGY_LOOP}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        let cwd = tmp.path().join("work");
        std::fs::create_dir(&cwd).unwrap();
        let request = Request {
            kind: Kind::Antigravity,
            binary: path,
            cwd,
            prompt: "ping".into(),
            provider_id: None,
            model: None,
            settings: Default::default(),
        };
        (tmp, request)
    }
    /// Shortens ACP request deadlines for the current test thread until dropped.
    struct Deadlines;
    impl Deadlines {
        fn capped(seconds: u64) -> Self {
            acp::DEADLINE_CAP.set(Some(seconds));
            Self
        }
    }
    impl Drop for Deadlines {
        fn drop(&mut self) {
            acp::DEADLINE_CAP.set(None);
        }
    }
    fn probe(request: Request) -> Result<Option<Value>, String> {
        run_process(
            request,
            Arc::new(AtomicBool::new(false)),
            None,
            true,
            |_| Ok(()),
        )
    }
    fn turn(request: Request) -> (Result<(), String>, String, bool) {
        let (mut text, mut done) = (String::new(), false);
        let result = run(request, Arc::new(AtomicBool::new(false)), |events| {
            for event in events {
                match event {
                    Event::Text(t) => text.push_str(&t),
                    Event::Done => done = true,
                    _ => {}
                }
            }
            Ok(())
        });
        (result, text, done)
    }
    #[test]
    fn antigravity_cli_model_listing_runs_agy_acp() {
        let (_tmp, request) = agy("agy", AGY_PLAIN);
        let value = probe(request).unwrap().unwrap();
        let models = crate::catalog::acp_models(&value);
        let ids: Vec<_> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "gemini-4-neon",
                "gemini-4-carbon",
                "claude-opus-5-5",
                "gpt-oss-120b-medium"
            ]
        );
        assert!(models
            .iter()
            .all(|m| m.efforts == ["low", "medium", "high", "xhigh"]));
        assert!(models[0].default);
    }
    #[test]
    fn antigravity_model_listing_times_out_with_the_cli_path_hint() {
        let _cap = Deadlines::capped(1);
        let (_tmp, request) = agy("agy", "def custom(method, params, id):\n    return True\n");
        let binary = request.binary.display().to_string();
        let error = probe(request).unwrap_err();
        assert!(
            error.contains("Antigravity: initialize timed out after 1 s."),
            "{error}"
        );
        assert!(
            error.contains(&binary) && error.contains("CLI path in Settings"),
            "{error}"
        );
    }
    #[test]
    fn antigravity_model_listing_reports_rpc_errors() {
        for (failing, message) in [
            ("initialize", "no handshake"),
            ("session/new", "no session"),
        ] {
            let (_tmp, request) = agy(
                "agy",
                &format!(
                    "def custom(method, params, id):\n    if method == '{failing}':\n        send(fail(id, '{message}'))\n        return True\n    return False\n"
                ),
            );
            let error = probe(request).unwrap_err();
            assert!(error.contains(message), "{error}");
        }
    }
    #[test]
    fn antigravity_turn_runs_in_the_work_dir_with_an_advertised_mode() {
        let (tmp, mut request) = agy("agy", AGY_REPLY);
        request.settings.access = AccessMode::FullAccess;
        let cwd = request.cwd.clone();
        let (result, text, done) = turn(request);
        result.unwrap();
        assert_eq!(text, "pong");
        assert!(done);
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("mode")).unwrap(),
            "auto"
        );
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("argv")).unwrap(),
            "acp"
        );
        assert_eq!(
            std::fs::canonicalize(std::fs::read_to_string(tmp.path().join("cwd")).unwrap())
                .unwrap(),
            std::fs::canonicalize(cwd).unwrap()
        );
    }
    #[test]
    fn antigravity_plan_only_turn_counts_as_a_reply() {
        let (_tmp, mut request) = agy(
            "agy",
            "def custom(method, params, id):\n    if method == 'session/prompt':\n        send({'jsonrpc': '2.0', 'method': 'session/update', 'params': {'sessionId': SESSION['sessionId'], 'update': {'sessionUpdate': 'plan', 'entries': [{'content': 'Step one', 'status': 'pending'}]}}})\n        send(ok(id, {'stopReason': 'end_turn'}))\n        return True\n    return False\n",
        );
        request.settings.access = AccessMode::ReadOnly;
        let (result, _, done) = turn(request);
        result.unwrap();
        assert!(done);
    }
    #[test]
    fn antigravity_turn_reports_a_prompt_error() {
        let (_tmp, request) = agy(
            "agy",
            "def custom(method, params, id):\n    if method == 'session/prompt':\n        send(fail(id, 'quota exhausted'))\n        return True\n    return False\n",
        );
        let (result, text, done) = turn(request);
        assert!(result.unwrap_err().contains("quota exhausted"));
        assert!(text.is_empty() && !done);
    }
    #[test]
    fn antigravity_turn_without_a_reply_is_an_error() {
        let (_tmp, request) = agy(
            "agy",
            "def custom(method, params, id):\n    if method == 'session/prompt':\n        send(ok(id, {'stopReason': 'end_turn'}))\n        return True\n    return False\n",
        );
        let (result, _, done) = turn(request);
        assert_eq!(
            result.unwrap_err(),
            "Antigravity ended the turn without a reply."
        );
        assert!(!done);
    }
    #[test]
    fn antigravity_output_that_is_not_json_is_shown_when_it_exits() {
        let (_tmp, request) = agy(
            "agy",
            "sys.stdin.readline()\nprint('usage: agy [command] [flags]', flush=True)\nsys.exit(2)\ndef custom(method, params, id):\n    return True\n",
        );
        let (result, _, _) = turn(request);
        let error = result.unwrap_err();
        assert!(error.contains("Provider exited"), "{error}");
        assert!(error.contains("usage: agy [command] [flags]"), "{error}");
    }
    #[test]
    fn legacy_antigravity_server_gets_no_acp_argument_and_runs_in_its_own_directory() {
        // The legacy server does not advertise session modes.
        let legacy_reply = format!(
            "{AGY_REPLY}\nSESSION.pop('modes', None)\nSESSION['configOptions'] = [o for o in SESSION['configOptions'] if o['id'] != 'mode']\n"
        );
        let (tmp, mut request) = agy("agy_acp_server.par", &legacy_reply);
        request.settings.access = AccessMode::FullAccess;
        let (result, text, _) = turn(request);
        result.unwrap();
        assert_eq!(text, "pong");
        let argv = std::fs::read_to_string(tmp.path().join("argv")).unwrap();
        assert!(!argv.contains("acp"), "{argv}");
        assert_eq!(
            std::fs::canonicalize(std::fs::read_to_string(tmp.path().join("cwd")).unwrap())
                .unwrap(),
            std::fs::canonicalize(tmp.path()).unwrap()
        );
        // The legacy server takes its fixed mode ids.
        assert_eq!(
            std::fs::read_to_string(tmp.path().join("mode")).unwrap(),
            "yolo"
        );
    }
}
