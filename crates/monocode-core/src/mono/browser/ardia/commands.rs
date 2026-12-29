//! The registry of every tool the Ardia gate offers: one table, one row per tool. The gate's
//! policy (`Policy::evaluate`, `Policy::offers`), the harness deny list
//! (`BrowserLevel::disabled_tools_ardia_for`), the dispatch of a call (`ArdiaUpstream::dispatch`),
//! the retry rule (`may_repeat`) and the classifier's tool name (`act::classifier_name`) are all
//! read from it, so a tool cannot be added in one place and forgotten in another.
//!
//! The public consts `upstream::TOOLS` and `upstream::ACT_TOOLS` stay for the code and tests that
//! list the tools of the first two groups; a test keeps them equal to the registry.
use crate::mono::browser::gate::APPROVAL_TOOL;
use crate::mono::browser::trust::BrowserLevel;

/// What a tool is (design spec section 4). Every tool belongs to exactly one class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Class {
    /// Reads or moves the view; changes no page state.
    Read,
    /// Loads an address in the session's own tab.
    Navigate,
    /// Changes a page through an element the gate can name.
    Act,
    /// Acts at coordinates.
    Pointer,
    /// Keys with modifiers, and keys that are not typing.
    Chord,
    /// Moves files.
    File,
    /// Tab actions on tabs the gate opened.
    OwnTab,
    /// Anything that reaches a tab or window the user owns.
    UserTab,
    /// Runs code or changes the browser's behavior.
    Power,
    /// Ardia's data of the user.
    UserData,
    /// Ardia's own configuration.
    ArdiaAdmin,
    /// Replays recorded steps.
    Flow,
    /// A `browse` command not in the registry.
    Unknown,
}

/// What a level does with a tool (design spec section 5). The gate itself only refuses on `Deny`;
/// the others say what the upstream's classifier then decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelRule {
    /// Runs without a question.
    Run,
    /// The shared classifier decides: it asks for its own reasons and otherwise runs.
    Risk,
    /// The gate refuses.
    Deny,
    /// Asks (an approval card), a grant may cover it.
    #[allow(dead_code)]
    Ask,
    /// Always asks: `Tier::Always`, no grant ever covers it.
    AlwaysAsk,
}

/// The rules of one tool at the three levels, in the order of [`level_index`]: `ReadOnly`, `Act`,
/// `FullAuto`.
pub type Levels = [LevelRule; 3];

const RUN: Levels = [LevelRule::Run, LevelRule::Run, LevelRule::Run];
const ACT: Levels = [LevelRule::Deny, LevelRule::Risk, LevelRule::Risk];
/// Full auto only: denied below it.
const FULL_AUTO: Levels = [LevelRule::Deny, LevelRule::Deny, LevelRule::Risk];
const ALWAYS_ASK: Levels = [LevelRule::Deny, LevelRule::AlwaysAsk, LevelRule::AlwaysAsk];
/// An upload: always asks at Act; at Full auto the level answers it like any other risky step
/// (a payment, a banking site, a rule of the user or a page-steered step still asks), after the
/// same file checks.
const UPLOAD: Levels = [LevelRule::Deny, LevelRule::AlwaysAsk, LevelRule::Risk];

/// The index of a level in a [`Levels`] array.
pub const fn level_index(level: BrowserLevel) -> usize {
    match level {
        BrowserLevel::ReadOnly => 0,
        BrowserLevel::Act => 1,
        BrowserLevel::FullAuto => 2,
    }
}

/// The 17 tools of the read group. `ArdiaUpstream::dispatch` runs the site tools before the live
/// checks (a public read needs no browser) and the others after them. An exhaustive `match` on
/// this enum is the dispatch, so a row without an arm and an arm without a row do not compile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadTool {
    Open,
    Navigate,
    Back,
    Forward,
    Reload,
    Snapshot,
    Read,
    Screenshot,
    Tabs,
    Console,
    Errors,
    Scroll,
    FlowList,
    FlowShow,
    SiteList,
    SiteRead,
    SiteCheck,
}

/// Which code runs a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handler {
    /// The gate's approval request (`request_approval`).
    Approval,
    /// `flow_run` (no live check first).
    FlowRun,
    /// `flow_save` (no live check first).
    FlowSave,
    /// An element action (`act_tool`): click, type, fill, press, select, check, hover, upload.
    Act,
    /// `browser_fill_emailed_code` (`act_tool`), Full auto only.
    EmailedCode,
    /// A tool of the live-checked group.
    Read(ReadTool),
    /// An action at coordinates (`pointer_tool`).
    Pointer,
}

/// One tool.
#[derive(Clone, Copy, Debug)]
pub struct ToolRow {
    /// The name the Mono calls.
    pub name: &'static str,
    /// Other command words of Ardia that mean this tool (lower case).
    pub aliases: &'static [&'static str],
    pub class: Class,
    /// The tool name the shared classifier knows (its tier table, soul rules and deny list use the
    /// extension backend's names). The audit and the Mono keep `name`.
    pub classifier: &'static str,
    pub handler: Handler,
    /// Whether the call names a target (a ref, a `g` ref or a point) that the gate resolves.
    pub resolves_target: bool,
    /// The rule at `ReadOnly`, `Act` and `FullAuto`.
    pub levels: Levels,
    /// Whether a call that failed because Ardia went away may run again (`may_repeat`).
    pub repeatable: bool,
    /// Only offered and allowed when there is a private folder for the copies of uploaded files.
    pub needs_uploads: bool,
}

impl ToolRow {
    /// The rule of this tool at `level`.
    pub fn rule(&self, level: BrowserLevel) -> LevelRule {
        self.levels[level_index(level)]
    }
}

const fn read_row(
    name: &'static str,
    aliases: &'static [&'static str],
    class: Class,
    classifier: &'static str,
    tool: ReadTool,
) -> ToolRow {
    ToolRow {
        name,
        aliases,
        class,
        classifier,
        handler: Handler::Read(tool),
        resolves_target: false,
        levels: RUN,
        repeatable: true,
        needs_uploads: false,
    }
}

const fn act_row(
    name: &'static str,
    aliases: &'static [&'static str],
    classifier: &'static str,
    resolves_target: bool,
) -> ToolRow {
    ToolRow {
        name,
        aliases,
        class: Class::Act,
        classifier,
        handler: Handler::Act,
        resolves_target,
        levels: ACT,
        repeatable: false,
        needs_uploads: false,
    }
}

const fn pointer_row(name: &'static str, classifier: &'static str) -> ToolRow {
    ToolRow {
        name,
        aliases: &[],
        class: Class::Pointer,
        classifier,
        handler: Handler::Pointer,
        resolves_target: true,
        levels: ACT,
        repeatable: false,
        needs_uploads: false,
    }
}

/// Every tool, in the order the Mono is told about them: the read group, the act group, the
/// pointer tools, then the gate's own approval tool.
pub const ROWS: &[ToolRow] = &[
    // ---- the read group (`upstream::TOOLS`) ----
    read_row(
        "browser_open",
        &["open"],
        Class::Navigate,
        "browser_navigate",
        ReadTool::Open,
    ),
    read_row(
        "browser_navigate",
        &["goto", "navigate", "visit"],
        Class::Navigate,
        "browser_navigate",
        ReadTool::Navigate,
    ),
    read_row(
        "browser_back",
        &["back"],
        Class::Navigate,
        "browser_navigate_back",
        ReadTool::Back,
    ),
    read_row(
        "browser_forward",
        &["forward"],
        Class::Navigate,
        "browser_navigate_forward",
        ReadTool::Forward,
    ),
    read_row(
        "browser_reload",
        &["reload", "refresh"],
        Class::Navigate,
        "browser_navigate",
        ReadTool::Reload,
    ),
    read_row(
        "browser_snapshot",
        &["snapshot", "snap"],
        Class::Read,
        "browser_snapshot",
        ReadTool::Snapshot,
    ),
    read_row(
        "browser_read",
        &["read", "text"],
        Class::Read,
        "browser_read",
        ReadTool::Read,
    ),
    read_row(
        "browser_screenshot",
        &["screenshot"],
        Class::Read,
        "browser_take_screenshot",
        ReadTool::Screenshot,
    ),
    // `browser_tabs` keeps today's behavior exactly: it runs at every level and may be repeated,
    // and `Policy::evaluate` still denies `adopt_active` at ReadOnly (an action, not a tool, rule).
    read_row(
        "browser_tabs",
        &[],
        Class::OwnTab,
        "browser_tabs",
        ReadTool::Tabs,
    ),
    read_row(
        "browser_console",
        &["console"],
        Class::Read,
        "browser_snapshot",
        ReadTool::Console,
    ),
    read_row(
        "browser_errors",
        &["errors"],
        Class::Read,
        "browser_snapshot",
        ReadTool::Errors,
    ),
    read_row(
        "browser_scroll",
        &["scroll", "scrollintoview", "scrollinto"],
        Class::Read,
        "browser_mouse_wheel",
        ReadTool::Scroll,
    ),
    read_row(
        "flow_list",
        &[],
        Class::Read,
        "browser_snapshot",
        ReadTool::FlowList,
    ),
    read_row(
        "flow_show",
        &[],
        Class::Read,
        "browser_snapshot",
        ReadTool::FlowShow,
    ),
    // The structured site reads: bundled read-only adapters, judged by the flow classifier before
    // they run and refused (never carded) when it finds anything.
    read_row(
        "site_list",
        &[],
        Class::Read,
        "browser_snapshot",
        ReadTool::SiteList,
    ),
    read_row(
        "site_read",
        &[],
        Class::Read,
        "browser_read",
        ReadTool::SiteRead,
    ),
    read_row(
        "site_check",
        &[],
        Class::Read,
        "browser_snapshot",
        ReadTool::SiteCheck,
    ),
    // ---- the act group (`upstream::ACT_TOOLS`) ----
    // `browser_click` and `browser_hover` stay `Class::Act` here. They will also take a `g` ref
    // or a point; the pointer path decides that at call time, from the arguments.
    act_row(
        "browser_click",
        &["click", "dblclick"],
        "browser_click",
        true,
    ),
    act_row("browser_type", &["type"], "browser_type", true),
    act_row("browser_fill", &["fill"], "browser_type", true),
    act_row("browser_fill_secret", &[], "browser_type", true),
    act_row(
        "browser_press",
        &["press", "key"],
        "browser_press_key",
        true,
    ),
    act_row("browser_select", &["select"], "browser_select_option", true),
    act_row(
        "browser_check",
        &["check", "uncheck"],
        "browser_click",
        true,
    ),
    act_row("browser_hover", &["hover"], "browser_hover", true),
    ToolRow {
        name: "browser_upload",
        aliases: &["upload"],
        class: Class::File,
        classifier: "browser_file_upload",
        handler: Handler::Act,
        resolves_target: true,
        levels: UPLOAD,
        repeatable: false,
        needs_uploads: true,
    },
    ToolRow {
        name: "flow_run",
        aliases: &[],
        class: Class::Flow,
        classifier: APPROVAL_TOOL,
        handler: Handler::FlowRun,
        resolves_target: false,
        levels: ACT,
        repeatable: false,
        needs_uploads: false,
    },
    ToolRow {
        name: "flow_save",
        aliases: &[],
        class: Class::File,
        classifier: APPROVAL_TOOL,
        handler: Handler::FlowSave,
        resolves_target: false,
        levels: ALWAYS_ASK,
        repeatable: false,
        needs_uploads: false,
    },
    // ---- Full auto only (`upstream::FULL_AUTO_TOOLS`) ----
    ToolRow {
        name: "browser_fill_emailed_code",
        aliases: &[],
        class: Class::Act,
        classifier: "browser_type",
        handler: Handler::EmailedCode,
        resolves_target: true,
        levels: FULL_AUTO,
        repeatable: false,
        needs_uploads: false,
    },
    // ---- the pointer tools (phase 1): offered and allowed at Act and Full auto only ----
    pointer_row("browser_mouse", "browser_click"),
    pointer_row("browser_drag", "browser_drag"),
    // ---- the gate's own tool ----
    ToolRow {
        name: APPROVAL_TOOL,
        aliases: &[],
        class: Class::Act,
        classifier: APPROVAL_TOOL,
        handler: Handler::Approval,
        resolves_target: false,
        levels: ALWAYS_ASK,
        repeatable: false,
        needs_uploads: false,
    },
];

/// The row of a tool name (exact).
pub fn row(name: &str) -> Option<&'static ToolRow> {
    ROWS.iter().find(|r| r.name == name)
}

/// The row a command word means: a tool name or one of its aliases (case does not matter).
pub fn lookup(word: &str) -> Option<&'static ToolRow> {
    let word = word.trim().to_lowercase();
    ROWS.iter()
        .find(|r| r.name == word || r.aliases.contains(&word.as_str()))
}

/// Whether `name` is a tool the gate offers from `ACT_TOOLS` or the pointer group: denied at
/// ReadOnly, never the approval tool.
pub fn is_act_tool(name: &str) -> bool {
    row(name).is_some_and(|r| r.handler != Handler::Approval && r.levels[0] == LevelRule::Deny)
}

/// Whether a call that failed because Ardia went away may be run again.
pub fn may_repeat(name: &str) -> bool {
    row(name).is_some_and(|r| r.repeatable)
}

/// The tool name the shared classifier knows for `name`. An unknown name gets the approval tool's,
/// as the old table did.
pub fn classifier_name(name: &str) -> &'static str {
    row(name).map_or(APPROVAL_TOOL, |r| r.classifier)
}

/// Whether the gate lists `tool` to the agent at `level`: the row exists, its rule is not `Deny`,
/// it is not the gate's own approval tool (which the gate lists itself) and its upload folder
/// exists when it needs one.
pub fn offered(name: &str, level: BrowserLevel, uploads: bool) -> bool {
    row(name).is_some_and(|r| {
        r.handler != Handler::Approval
            && r.rule(level) != LevelRule::Deny
            && (uploads || !r.needs_uploads)
    })
}

/// The tool names the Ardia upstream defines (its `tools/list`): every row but the approval tool,
/// without the upload tools when there is no upload folder.
pub fn defined(uploads: bool) -> Vec<&'static str> {
    ROWS.iter()
        .filter(|r| r.handler != Handler::Approval && (uploads || !r.needs_uploads))
        .map(|r| r.name)
        .collect()
}

/// The tools a harness must not offer at `level`: every row the level denies, in registry order.
pub fn denied_at(level: BrowserLevel) -> impl Iterator<Item = &'static str> {
    ROWS.iter()
        .filter(move |r| r.rule(level) == LevelRule::Deny)
        .map(|r| r.name)
}

/// The tools that need the private upload folder.
pub fn upload_tools() -> impl Iterator<Item = &'static str> {
    ROWS.iter().filter(|r| r.needs_uploads).map(|r| r.name)
}
