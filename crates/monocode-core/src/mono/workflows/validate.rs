//! Full validation of a workflow definition. Issue messages are copied verbatim from the React
//! app: the Mono and the workflow guide read them.
use super::condition::condition_syntax_problem;
use super::event::{check_event, EventTrigger};
use super::model::{
    is_node_id, Checkout, Cwd, Handle, Node, NodeId, NodeKind, Requirement, RequirementKind,
    SessionMode, SessionSurface, SessionTarget, TargetInstance, Workflow, WorkspaceMode,
    CONCURRENCY_LIMIT, DEFAULT_MAX_PARALLEL, FULL_ACCESS, MAX_PARALLEL_LIMIT, MAX_ROUNDS_LIMIT,
    MAX_TIMEOUT_MINUTES, SESSION_ACCESS_IDS, SWITCH_DEFAULT, TEMPLATABLE_TARGET_OPTIONS,
    TRIGGERS_MAX,
};
use super::output::{is_builtin_name, session_builtins, COMMAND_BUILTINS};
use super::parse::{is_ai_decide, is_map_key, is_name};
use super::template::{js_space, js_trim, shell_template_problems, template_vars};
use crate::inbox::is_tracker;
use crate::mono::habits::Schedule;
use serde_json::json;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowIssue {
    pub node_id: Option<NodeId>,
    pub message: String,
}

/// `worktree` and `branch` are the run worktree's path and branch (empty without one).
pub(super) const RUN_VARS: [&str; 5] = ["round", "id", "startedAt", "worktree", "branch"];
/// Template variables a node output must not shadow.
const RESERVED_NODE_IDS: [&str; 4] = ["run", "inputs", "results", "trigger"];
/// Extra `run` fields only the summary template gets (see `compose_report`).
const REPORT_RUN_VARS: [&str; 4] = ["name", "status", "statusLabel", "endedAt"];
/// The fields of `{{trigger.*}}`: the trigger node that fired, what kind of caller started the run
/// and, for an event run, the item. "trigger" is a reserved node id, so nothing else shares it.
pub(super) const TRIGGER_VARS: [&str; 3] = ["node", "kind", "item"];
const FOR_EACH_FIELDS: [&str; 1] = ["results"];
const PATH_ROOTS: [&str; 14] = [
    "Users",
    "home",
    "Volumes",
    "private",
    "tmp",
    "var",
    "opt",
    "etc",
    "usr",
    "mnt",
    "root",
    "Library",
    "Applications",
    "System",
];

// --- absolute path matchers ----------------------------------------------------------------
// Hand written: the React app uses lookaround regexes.

/// `[\s"'`=(\[,<>|;&:]`: what may come right before a path.
fn path_prefix(c: char) -> bool {
    js_space(c)
        || matches!(
            c,
            '"' | '\'' | '`' | '=' | '(' | '[' | ',' | '<' | '>' | '|' | ';' | '&' | ':'
        )
}

fn starts_at(c: &[char], i: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(k, p)| c.get(i + k) == Some(&p))
}

fn drive_at(c: &[char], i: usize) -> bool {
    c.get(i).is_some_and(char::is_ascii_alphabetic)
        && c.get(i + 1) == Some(&':')
        && matches!(c.get(i + 2), Some('\\' | '/'))
}

/// `~\/|\/(?:Users|home|...)\/|[A-Za-z]:[\\/]` at `i`.
fn home_path_at(c: &[char], i: usize) -> bool {
    starts_at(c, i, "~/")
        || (c.get(i) == Some(&'/')
            && PATH_ROOTS
                .iter()
                .any(|root| starts_at(c, i + 1, root) && c.get(i + 1 + root.len()) == Some(&'/')))
        || drive_at(c, i)
}

fn shell_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | '-')
}

/// `~\/|\/(?!\/|dev\/(?:null|stdin|stdout|stderr)(?![\w/.-]))\S|[A-Za-z]:[\\/]` at `i`.
fn command_path_at(c: &[char], i: usize) -> bool {
    if starts_at(c, i, "~/") || drive_at(c, i) {
        return true;
    }
    if c.get(i) != Some(&'/') {
        return false;
    }
    if c.get(i + 1) == Some(&'/') {
        return false;
    }
    if starts_at(c, i + 1, "dev/") {
        let device = ["null", "stdin", "stdout", "stderr"].iter().any(|d| {
            starts_at(c, i + 5, d) && c.get(i + 5 + d.len()).is_none_or(|n| !shell_word_char(*n))
        });
        if device {
            return false;
        }
    }
    c.get(i + 1).is_some_and(|n| !js_space(*n))
}

/// The first match of the absolute-path pattern (`strict` for shell commands), as the whole
/// match including the delimiter before it.
fn path_match(text: &str, strict: bool) -> Option<String> {
    let c: Vec<char> = text.chars().collect();
    let body = |i: usize| {
        if strict {
            command_path_at(&c, i)
        } else {
            home_path_at(&c, i)
        }
    };
    let run_end = |from: usize| {
        c[from..]
            .iter()
            .position(|ch| js_space(*ch))
            .map_or(c.len(), |p| from + p)
    };
    for p in 0..=c.len() {
        if p == 0 && body(0) {
            return Some(c[..run_end(0)].iter().collect());
        }
        if p < c.len() && path_prefix(c[p]) && body(p + 1) {
            return Some(c[p..run_end(p + 1)].iter().collect());
        }
    }
    None
}

/// The first thing in `text` that reads as an absolute path on this machine, if any. Something
/// that reads as a path here is a home or well-known root directory, a Windows drive, or `~/`.
/// A bare `/api/users` is not matched, so prompts may talk about URL paths.
pub fn find_absolute_path(text: &str) -> Option<String> {
    path_match(text, false).map(|m| js_trim(&m).to_string())
}

/// For shell commands every word that starts with `/` or `~/` is a path on this machine, also
/// right after a redirect or operator. `//` is left alone so a URL is not read as a path, and so
/// are the harmless /dev/null-style device files.
fn find_command_path(text: &str) -> Option<String> {
    path_match(text, true).map(|m| js_trim(&m).to_string())
}

// --- graph ---------------------------------------------------------------------------------

struct Graph<'a> {
    by_id: HashMap<&'a str, &'a Node>,
    /// First-seen order of the ids in `by_id`.
    order: Vec<&'a str>,
    /// Neighbours over non-loop edges whose endpoints both exist.
    next: HashMap<&'a str, Vec<&'a str>>,
    prev: HashMap<&'a str, Vec<&'a str>>,
}

fn reach<'a>(start: &str, adjacency: &HashMap<&'a str, Vec<&'a str>>) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut queue = vec![start];
    while let Some(id) = queue.pop() {
        for n in adjacency.get(id).into_iter().flatten() {
            if seen.insert(*n) {
                queue.push(n);
            }
        }
    }
    seen
}

impl<'a> Graph<'a> {
    fn new(w: &'a Workflow) -> Self {
        let mut by_id = HashMap::new();
        let mut order = Vec::new();
        for node in &w.nodes {
            // The first node with an id wins.
            if !by_id.contains_key(node.id.as_str()) {
                by_id.insert(node.id.as_str(), node);
                order.push(node.id.as_str());
            }
        }
        let mut next: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut prev: HashMap<&str, Vec<&str>> = HashMap::new();
        for e in &w.edges {
            if e.loop_spec.is_some()
                || !by_id.contains_key(e.from.as_str())
                || !by_id.contains_key(e.to.as_str())
            {
                continue;
            }
            next.entry(e.from.as_str()).or_default().push(e.to.as_str());
            prev.entry(e.to.as_str()).or_default().push(e.from.as_str());
        }
        Self {
            by_id,
            order,
            next,
            prev,
        }
    }

    /// Nodes that sit on a cycle of non-loop edges (or are reachable only through one).
    fn cycle_nodes(&self) -> Vec<&'a str> {
        let mut indegree: HashMap<&str, usize> = self
            .order
            .iter()
            .map(|id| (*id, self.prev.get(id).map_or(0, Vec::len)))
            .collect();
        let mut queue: Vec<&str> = self
            .order
            .iter()
            .copied()
            .filter(|id| indegree[id] == 0)
            .collect();
        let mut done = HashSet::new();
        while let Some(id) = queue.pop() {
            done.insert(id);
            for n in self.next.get(id).into_iter().flatten() {
                let left = indegree.get(n).copied().unwrap_or(0).saturating_sub(1);
                indegree.insert(n, left);
                if left == 0 {
                    queue.push(n);
                }
            }
        }
        self.order
            .iter()
            .copied()
            .filter(|id| !done.contains(id))
            .collect()
    }
}

/// Why a terminal step cannot run: it is the provider's own CLI, so it needs Claude (the only
/// harness that takes a first prompt there), this computer (no cloud target, no remote project)
/// and, off Windows, the hooks that tell when a turn ended. Empty when it can. `project` is the
/// path the step's project resolves to; `windows` is a parameter so the rule is tested everywhere.
pub fn terminal_problems(
    project: Option<&str>,
    harness: Option<&str>,
    model: Option<&str>,
    cloud: bool,
    windows: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    if cloud {
        out.push(
            "A terminal step runs on this computer: it cannot have a cloud target".to_string(),
        );
    }
    // A project on another machine has no local terminal to run the CLI in.
    if project.is_some_and(crate::surface::is_remote) {
        out.push(
            "A terminal step runs on this computer: its project is on another machine, so use a chat step"
                .to_string(),
        );
    }
    if windows {
        out.push("A terminal step is not available on Windows: use a chat step".to_string());
    }
    if let Some(h) = harness.filter(|h| !h.is_empty() && *h != "claude") {
        out.push(format!("harness \"{h}\": a terminal step runs Claude only"));
    } else if let Some(owner) = model
        .and_then(super::models::id_harness)
        .filter(|h| *h != "claude")
    {
        out.push(format!(
            "model: a terminal step runs Claude only, but the model belongs to \"{owner}\""
        ));
    }
    out
}

struct Checker<'a> {
    w: &'a Workflow,
    /// Whether the app runs on Windows, where a terminal session has no hooks to tell when its
    /// turn ended. A parameter so the rule is tested on every platform.
    windows: bool,
    g: Graph<'a>,
    issues: Vec<WorkflowIssue>,
    ancestors_cache: RefCell<HashMap<String, HashSet<&'a str>>>,
    descendants_cache: RefCell<HashMap<String, HashSet<&'a str>>>,
}

/// The names `{{node.<name>}}` may use for `node`: the built-in outputs and what a session
/// declares.
pub(super) fn output_fields(node: &Node) -> Vec<String> {
    match &node.kind {
        NodeKind::Session { output, target, .. } => {
            let mut fields: Vec<String> =
                session_builtins(node.kind.session_surface(), target.is_some())
                    .into_iter()
                    .map(str::to_string)
                    .collect();
            fields.extend(output.keys().filter(|k| !is_builtin_name(k)).cloned());
            fields
        }
        NodeKind::Command { .. } => COMMAND_BUILTINS
            .iter()
            .map(|(name, _)| name.to_string())
            .collect(),
        NodeKind::ForEach { .. } => FOR_EACH_FIELDS.iter().map(|s| s.to_string()).collect(),
        _ => Vec::new(),
    }
}

/// Why a session node lacks a built-in field it would have elsewhere, for the issue message.
fn builtin_gap(node: &Node, field: &str) -> Option<&'static str> {
    let NodeKind::Session { target, .. } = &node.kind else {
        return None;
    };
    if !super::output::SESSION_BUILTINS
        .iter()
        .any(|(n, _)| *n == field)
    {
        return None;
    }
    if target.is_some() {
        Some("a cloud step has only the reply and sessionId built-ins")
    } else if field == "reply" {
        Some("only a chat session has a reply")
    } else {
        None
    }
}

/// The loop variable name of a For each node.
fn item_name(node: &Node) -> Option<String> {
    match &node.kind {
        NodeKind::ForEach { item, .. } => Some(item.clone().unwrap_or_else(|| "item".into())),
        _ => None,
    }
}

/// Whether a string anywhere in `value` holds a `{{` template opener.
fn json_has_template(value: &super::ordered::Json) -> bool {
    use super::ordered::Json;
    match value {
        Json::String(s) => s.contains("{{"),
        Json::Array(items) => items.iter().any(json_has_template),
        Json::Object(map) => map.values().any(json_has_template),
        _ => false,
    }
}

fn builtin_list() -> String {
    let mut names: Vec<&str> = super::output::SESSION_BUILTINS
        .iter()
        .chain(COMMAND_BUILTINS.iter())
        .map(|(name, _)| *name)
        .collect();
    names.sort_unstable();
    names.dedup();
    names.join(", ")
}

fn is_whole(n: f64) -> bool {
    n.fract() == 0.0 && n.is_finite()
}

impl<'a> Checker<'a> {
    fn add(&mut self, message: impl Into<String>, node_id: Option<&str>) {
        self.issues.push(WorkflowIssue {
            node_id: node_id.map(str::to_string),
            message: message.into(),
        });
    }

    fn ancestors(&self, id: &str) -> HashSet<&'a str> {
        let mut cache = self.ancestors_cache.borrow_mut();
        cache
            .entry(id.to_string())
            .or_insert_with(|| reach(id, &self.g.prev))
            .clone()
    }

    fn descendants(&self, id: &str) -> HashSet<&'a str> {
        let mut cache = self.descendants_cache.borrow_mut();
        cache
            .entry(id.to_string())
            .or_insert_with(|| reach(id, &self.g.next))
            .clone()
    }

    /// The For each nodes `node` runs inside, innermost first.
    fn parent_chain(&self, node: &Node) -> Vec<&'a Node> {
        let mut chain = Vec::new();
        let mut seen: HashSet<&str> = HashSet::from([node.id.as_str()]);
        let mut parent = node
            .parent
            .as_deref()
            .and_then(|p| self.g.by_id.get(p).copied());
        while let Some(p) = parent {
            if !matches!(p.kind, NodeKind::ForEach { .. }) || seen.contains(p.id.as_str()) {
                break;
            }
            chain.push(p);
            seen.insert(p.id.as_str());
            parent = p
                .parent
                .as_deref()
                .and_then(|id| self.g.by_id.get(id).copied());
        }
        chain
    }

    fn item_names(&self, node: &Node) -> HashSet<String> {
        self.parent_chain(node)
            .iter()
            .filter_map(|p| item_name(p))
            .collect()
    }

    /// Nodes whose output is in scope for `id`: upstream over non-loop edges, the loop body when
    /// inside a loop (it holds the previous round's output), and whatever is upstream of the
    /// enclosing For each nodes.
    fn scope_of(&self, id: &str) -> HashSet<String> {
        let mut scope: HashSet<String> = HashSet::new();
        self.visit(id, &mut HashSet::new(), &mut scope);
        scope.remove(id);
        scope
    }

    fn visit(&self, node_id: &str, seen: &mut HashSet<String>, scope: &mut HashSet<String>) {
        if !seen.insert(node_id.to_string()) {
            return;
        }
        scope.extend(self.ancestors(node_id).into_iter().map(str::to_string));
        for e in &self.w.edges {
            if e.loop_spec.is_none()
                || !self.g.by_id.contains_key(e.from.as_str())
                || !self.g.by_id.contains_key(e.to.as_str())
            {
                continue;
            }
            let from_ancestors = self.ancestors(&e.from);
            let mut candidates: Vec<&str> = self.descendants(&e.to).into_iter().collect();
            candidates.push(e.to.as_str());
            let body: Vec<&str> = candidates
                .into_iter()
                .filter(|n| *n == e.from || from_ancestors.contains(n))
                .collect();
            if !body.contains(&node_id) {
                continue;
            }
            scope.extend(
                body.into_iter()
                    .filter(|n| *n != node_id)
                    .map(str::to_string),
            );
        }
        if let Some(parent) = self.g.by_id.get(node_id).and_then(|n| n.parent.as_deref()) {
            if self
                .g
                .by_id
                .get(parent)
                .is_some_and(|p| matches!(p.kind, NodeKind::ForEach { .. }))
            {
                self.visit(parent, seen, scope);
            }
        }
    }

    fn check_var_list(
        &mut self,
        vars: &[String],
        node_id: Option<&str>,
        scope: &HashSet<String>,
        item_names: &HashSet<String>,
        run_vars: &[&str],
    ) {
        for v in vars {
            let path: Vec<&str> = v.split('.').collect();
            let head = path[0];
            let field = path.get(1).copied();
            let label = format!("{{{{{v}}}}}");
            if head == "inputs" {
                if path.len() < 2 || !self.w.inputs.contains_key(field.unwrap_or("")) {
                    self.add(format!("{label} does not name a declared input"), node_id);
                }
            } else if head == "run" {
                if path.len() != 2 || !run_vars.contains(&field.unwrap_or("")) {
                    let list: Vec<String> = run_vars.iter().map(|f| format!("run.{f}")).collect();
                    self.add(
                        format!("{label} is not a run variable (use {})", list.join(", ")),
                        node_id,
                    );
                }
            } else if head == "trigger"
                && field.is_some_and(|f| TRIGGER_VARS.contains(&f))
                && (path.len() == 2 || field == Some("item"))
            {
                // `trigger.item` holds whatever the event brought; its shape is not declared.
            } else if head == "trigger" {
                self.add(
                    format!(
                        "{label} is not a trigger variable (use {})",
                        TRIGGER_VARS
                            .iter()
                            .map(|f| format!("trigger.{f}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    node_id,
                );
            } else if item_names.contains(head) {
                // Any path under the loop variable is allowed; the items' shape is not declared.
            } else if let Some(node) = self.g.by_id.get(head).copied() {
                if !scope.contains(head) {
                    self.add(
                        format!("{label} refers to \"{head}\", which is not upstream of this node"),
                        node_id,
                    );
                } else if path.len() > 1
                    && !output_fields(node)
                        .iter()
                        .any(|f| Some(f.as_str()) == field)
                {
                    let missing = field.unwrap_or("");
                    let why = builtin_gap(node, missing)
                        .map(|why| format!(" ({why})"))
                        .unwrap_or_default();
                    self.add(
                        format!("{label}: \"{head}\" has no output field \"{missing}\"{why}"),
                        node_id,
                    );
                }
            } else {
                self.add(
                    format!(
                        "{label} is unknown: it names no input, upstream node or loop variable"
                    ),
                    node_id,
                );
            }
        }
    }

    fn check_vars(
        &mut self,
        text: &str,
        node_id: Option<&str>,
        scope: &HashSet<String>,
        item_names: &HashSet<String>,
    ) {
        self.check_var_list(&template_vars(text), node_id, scope, item_names, &RUN_VARS);
    }

    fn check_text(&mut self, text: &str, node: &Node) {
        let scope = self.scope_of(&node.id);
        let item_names = self.item_names(node);
        self.check_vars(text, Some(&node.id), &scope, &item_names);
    }

    fn check_text_in(&mut self, node_id: Option<&str>, label: &str, text: &str, strict: bool) {
        let found = if strict {
            find_command_path(text)
        } else {
            find_absolute_path(text)
        };
        if let Some(path) = found {
            self.add(
                format!("{label} contains an absolute path (\"{path}\"); use a project input or a relative path"),
                node_id,
            );
        }
    }

    fn check_paths(&mut self, node: &Node) {
        let mut fields: Vec<(String, &str, bool)> = Vec::new();
        if let Some(title) = &node.title {
            fields.push(("title".into(), title, false));
        }
        match &node.kind {
            NodeKind::Schedule { schedule } => {
                fields.push((
                    "schedule.scheduleKind".into(),
                    &schedule.schedule_kind,
                    false,
                ));
                fields.push(("schedule.time".into(), &schedule.time, false));
                if let Some(from) = &schedule.interval_from {
                    fields.push(("schedule.intervalFrom".into(), from, false));
                }
            }
            NodeKind::Manual | NodeKind::Event(_) => {}
            NodeKind::Session {
                prompt,
                checkout,
                output,
                harness,
                model,
                effort,
                nest_under,
                ..
            } => {
                fields.push(("prompt".into(), prompt, false));
                if let Checkout::WorktreeOf(id) = checkout {
                    fields.push(("checkout.worktreeOf".into(), id, false));
                }
                for (name, field) in output.iter() {
                    if let Some(d) = &field.description {
                        fields.push((format!("outputs.{name}.description"), d, false));
                    }
                }
                for (label, value) in [
                    ("harness", harness),
                    ("model", model),
                    ("effort", effort),
                    ("nestUnder", nest_under),
                ] {
                    if let Some(v) = value {
                        fields.push((label.into(), v, false));
                    }
                }
            }
            NodeKind::Command { command, cwd, .. } => {
                fields.push(("command".into(), command, true));
                if let Some(Cwd::WorktreeOf(id)) = cwd {
                    fields.push(("cwd.worktreeOf".into(), id, false));
                }
            }
            NodeKind::If {
                condition,
                question,
                ..
            } => {
                for (label, value) in [("condition", condition), ("question", question)] {
                    if let Some(v) = value {
                        fields.push((label.into(), v, false));
                    }
                }
            }
            NodeKind::Switch {
                value,
                cases,
                question,
                ..
            } => {
                for (label, text) in [("value", value), ("question", question)] {
                    if let Some(v) = text {
                        fields.push((label.into(), v, false));
                    }
                }
                for c in cases {
                    fields.push(("cases".into(), c, false));
                }
            }
            NodeKind::ForEach { list, item, .. } => {
                fields.push(("in".into(), list, false));
                if let Some(item) = item {
                    fields.push(("as".into(), item, false));
                }
            }
        }
        for (label, text, strict) in fields {
            self.check_text_in(Some(&node.id), &label, text, strict);
        }
    }

    /// An event trigger: a known source and event, and a project that is a path or a project
    /// input. Items from a code host belong to a project, so such a trigger needs one (its own or
    /// the workflow's); a tracker item that carries no project matches any.
    fn check_event_trigger(&mut self, node: &Node, event: &EventTrigger) {
        let at = Some(node.id.as_str());
        if let Err(problem) = check_event(&event.source, &event.event) {
            self.add(problem, at);
            return;
        }
        let project = event.project.as_deref().map(js_trim).unwrap_or_default();
        if !project.is_empty() {
            if let Some(problem) = self.project_text_problem("project", project) {
                self.add(problem, at);
            }
        } else if !is_tracker(&event.source) && js_trim(&self.w.workspace.project).is_empty() {
            self.add(
                "project is not set: give the trigger a project or the workflow a workspace.project",
                at,
            );
        }
    }

    /// A session's `access`, `folder` and `linkWorkItem`.
    fn check_session_access_and_links(
        &mut self,
        node: &Node,
        access: Option<&str>,
        folder: Option<&str>,
        link_work_item: Option<bool>,
        cloud: bool,
    ) {
        let at = Some(node.id.as_str());
        if let Some(access) = access.filter(|a| !SESSION_ACCESS_IDS.contains(a)) {
            self.add(
                format!(
                    "access \"{access}\" is not valid: use {}",
                    SESSION_ACCESS_IDS.join(", ")
                ),
                at,
            );
        }
        if folder.is_some() && cloud {
            self.add(
                "folder only applies to a local step: a cloud session is filed by its instance",
                at,
            );
        }
        if link_work_item == Some(true) && cloud {
            self.add(
                "linkWorkItem only applies to a local step: a cloud session is not linked to a work item",
                at,
            );
        }
        if link_work_item == Some(true) && !self.has_event_ancestor(&node.id) {
            self.add(
                "linkWorkItem needs an event trigger before this step: only a run started by an event has an item to link",
                at,
            );
        }
    }

    /// Whether an event trigger leads to `id`.
    fn has_event_ancestor(&self, id: &str) -> bool {
        self.ancestors(id).iter().any(|a| {
            self.g
                .by_id
                .get(a)
                .is_some_and(|n| matches!(n.kind, NodeKind::Event(_)))
        })
    }

    /// A step's `project`: empty (the workflow's `workspace.project`), a project path, or exactly
    /// `{{inputs.<name>}}` naming a project input.
    fn check_project(&mut self, node: &Node, project: &str) {
        let at = Some(node.id.as_str());
        if js_trim(project).is_empty() {
            if js_trim(&self.w.workspace.project).is_empty() {
                self.add(
                    "project is not set: give the step a project or the workflow a workspace.project",
                    at,
                );
            }
            return;
        }
        if let Some(problem) = self.project_text_problem("project", project) {
            self.add(problem, at);
        }
    }

    /// Why `project` is not a project path or `{{inputs.<name>}}`, if it is not.
    fn project_text_problem(&self, label: &str, project: &str) -> Option<String> {
        if !project.contains("{{") && !project.contains("}}") {
            return None;
        }
        match project_ref(project) {
            None => Some(format!(
                "{label} must be a project path or exactly {{{{inputs.<name>}}}} naming a project input"
            )),
            Some(name) => {
                let declared = self
                    .w
                    .inputs
                    .get(name)
                    .is_some_and(|i| i.ty == super::model::InputType::Project);
                (!declared).then(|| format!("{project} is not a declared project input"))
            }
        }
    }

    /// The folder a step's `project` names: a path as written, or the value of the project input
    /// it names. `None` when it names an input that has no value yet.
    fn resolved_project(&self, project: &str) -> Option<String> {
        let project = js_trim(project);
        match project_ref(project) {
            Some(name) => match self.w.input_values.get(name) {
                Some(super::model::InputValue::String(path)) if !js_trim(path).is_empty() => {
                    Some(js_trim(path).trim_end_matches('/').to_string())
                }
                _ => None,
            },
            None => Some(project.trim_end_matches('/').to_string()),
        }
    }

    /// Whether two `project` texts name the same folder: the same text, or texts that resolve
    /// (through the input values) to the same path.
    fn same_project(&self, a: &str, b: &str) -> bool {
        if js_trim(a) == js_trim(b) {
            return true;
        }
        matches!((self.resolved_project(a), self.resolved_project(b)), (Some(a), Some(b)) if a == b)
    }

    /// `workspace` and `concurrency`.
    fn check_workspace(&mut self) {
        let workspace = &self.w.workspace;
        if !js_trim(&workspace.project).is_empty() {
            if let Some(problem) =
                self.project_text_problem("workspace.project", &workspace.project)
            {
                self.add(problem, None);
            }
        }
        // A worktree is made with the Git of this computer, in a folder next to the project.
        if workspace.mode == WorkspaceMode::PerRun
            && self
                .resolved_project(&workspace.project)
                .is_some_and(|path| path.starts_with("remote://"))
        {
            self.add(
                "workspace.project is on a remote machine, and a run worktree is made on this computer only: use a local project, or workspace mode none",
                None,
            );
        }
        if let Some(branch) = &workspace.base_branch {
            let bad = js_trim(branch).is_empty()
                || branch.starts_with(['-', '/', '@'])
                || branch.ends_with(['/', '.'])
                || branch.contains("..")
                || branch.contains("{{")
                || branch
                    .chars()
                    .any(|c| js_space(c) || c.is_control() || "~^:?*[\\".contains(c));
            if bad {
                self.add(
                    format!("workspace.baseBranch \"{branch}\" is not a valid branch name"),
                    None,
                );
            }
        }
        let max = self.w.concurrency.max;
        if !(is_whole(max) && max >= 1.0 && max <= f64::from(CONCURRENCY_LIMIT)) {
            self.add(
                format!("concurrency.max must be a whole number from 1 to {CONCURRENCY_LIMIT}"),
                None,
            );
        }
    }

    /// `checkout` of a local session step: what the step needs from the workflow's workspace.
    fn check_checkout(&mut self, node: &Node, project: &str, checkout: &Checkout) {
        let at = Some(node.id.as_str());
        match checkout {
            Checkout::Run => {
                let workspace = &self.w.workspace;
                let another = workspace.per_run()
                    && !js_trim(project).is_empty()
                    && !self.same_project(project, &workspace.project);
                if another {
                    self.add(
                        format!(
                            "checkout run works in the run worktree of the workspace project ({}), but this step's project is {}: use checkout root, newWorktree or existing, or the workspace project",
                            js_trim(&workspace.project),
                            js_trim(project)
                        ),
                        at,
                    );
                }
            }
            Checkout::Existing(path) if js_trim(path).is_empty() => {
                self.add("checkout existing needs a folder", at);
            }
            _ => {}
        }
    }

    fn check_session_ref(&mut self, target: &str, what: &str, node: &Node) {
        match self.g.by_id.get(target) {
            None => self.add(
                format!("{what} \"{target}\" does not exist"),
                Some(&node.id),
            ),
            Some(t) if !matches!(t.kind, NodeKind::Session { .. }) => self.add(
                format!("{what} \"{target}\" must be a session node"),
                Some(&node.id),
            ),
            Some(_) => {}
        }
    }

    /// Whether `id` is a session node with a cloud target.
    fn runs_in_cloud(&self, id: &str) -> bool {
        matches!(
            self.g.by_id.get(id).map(|n| &n.kind),
            Some(NodeKind::Session {
                target: Some(_),
                ..
            })
        )
    }

    /// The shape of a step's `account`: plain text, used as written. For a local and a cloud
    /// step alike, `project:` is refused: the catalog keys an account by the text a step names,
    /// and `project:<path>` is the key of "the project's selected account", so a named account
    /// that began with it would be read as that (cloud accounts are keyed and probed the same
    /// way).
    fn check_account_shape(&mut self, account: &str, at: Option<&str>) {
        if account.trim().starts_with(super::models::PROJECT_ACCOUNT) {
            self.add(
                format!(
                    "account must not start with \"{}\": that is not an account",
                    super::models::PROJECT_ACCOUNT
                ),
                at,
            );
        } else if account.trim().is_empty() || account.chars().count() > 128 {
            self.add(
                "account must be a non-empty text of at most 128 characters",
                at,
            );
        } else if account.contains("{{") {
            self.add(
                "account is used as written: {{ }} templates are not filled in there",
                at,
            );
        }
    }

    /// A session node that runs in a codespace or sandbox: its checkout, harness and model
    /// must fit a cloud session, and `sameAs` must name an earlier cloud step of the same kind.
    fn check_target(
        &mut self,
        node: &Node,
        target: &SessionTarget,
        checkout: &Checkout,
        harness: Option<&str>,
        model: Option<&str>,
        account: Option<&str>,
    ) {
        let at = Some(node.id.as_str());
        if let Some(h) = harness.filter(|h| !h.is_empty() && *h != "claude") {
            self.add(
                format!("harness \"{h}\": a cloud session runs Claude only"),
                at,
            );
        } else if let Some(owner) = model
            .and_then(super::models::id_harness)
            .filter(|h| *h != "claude")
        {
            self.add(
                format!(
                    "model: a cloud session runs Claude only, but the model belongs to \"{owner}\""
                ),
                at,
            );
        }
        match checkout {
            Checkout::Root => {}
            Checkout::Run => self.add(
                "A cloud session works in its instance's own checkout: use checkout \"root\" (checkout \"run\" is the run worktree on this computer)",
                at,
            ),
            Checkout::Existing(_) => self.add(
                "A cloud session cannot use checkout existing: it works in its instance's own checkout, so use checkout \"root\"",
                at,
            ),
            Checkout::NewWorktree => self.add(
                "A cloud session works in its instance's own checkout: use checkout \"root\" and target.branch instead of newWorktree",
                at,
            ),
            Checkout::WorktreeOf(_) => self.add(
                "A cloud session cannot use checkout worktreeOf: to share an instance use target.instance {\"sameAs\": \"<node id>\"}",
                at,
            ),
        }
        // A string option may hold a template, filled in when the step starts (and judged then,
        // before anything is created). Its value cannot be judged now, so it is left out of the
        // value checks below; its key still counts (an existing instance takes no options, and
        // `template` does not go with `image`). Any other template is refused.
        let mut unfilled: Vec<&str> = Vec::new();
        for (key, value) in target.options.iter() {
            if !json_has_template(value) {
                continue;
            }
            unfilled.push(key.as_str());
            if let (super::ordered::Json::String(text), true) =
                (value, TEMPLATABLE_TARGET_OPTIONS.contains(&key.as_str()))
            {
                self.check_text(text, node);
                // A project input renders to a path on this computer, which means nothing in
                // an instance and must not be sent to the provider.
                for var in template_vars(text) {
                    let mut path = var.split('.');
                    let named = match (path.next(), path.next()) {
                        (Some("inputs"), Some(name)) => self.w.inputs.get(name),
                        _ => None,
                    };
                    if named.is_some_and(|input| input.ty == super::model::InputType::Project) {
                        self.add(
                            format!(
                                "target.{key}: {{{{{var}}}}} is a project input, which fills in a path on this computer; use a text input"
                            ),
                            at,
                        );
                    }
                }
            } else {
                self.add(
                    format!(
                        "target.{key} is used as written: {{{{ }}}} templates are filled in only in {}",
                        TEMPLATABLE_TARGET_OPTIONS
                            .iter()
                            .map(|k| format!("target.{k}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    at,
                );
            }
        }
        if let Some(account) = account {
            self.check_account_shape(account, at);
            if !matches!(target.instance, TargetInstance::New) {
                self.add(
                    format!(
                        "account: {} Remove account, or use instance \"new\"",
                        crate::mono::api::ACCOUNT_EXISTING_INSTANCE
                    ),
                    at,
                );
            }
        }
        let mut raw = serde_json::Map::new();
        raw.insert("kind".into(), json!(target.kind));
        match &target.instance {
            TargetInstance::New => {}
            // Any session reference does: only the node it names is checked below.
            TargetInstance::SameAs(_) => {
                raw.insert("instance".into(), json!({ "session": 1 }));
            }
            TargetInstance::Invalid(_) => {}
        }
        for (key, value) in target.options.iter() {
            raw.insert(key.clone(), value.to_value());
        }
        let invalid_instance = matches!(target.instance, TargetInstance::Invalid(_));
        if invalid_instance {
            // validate_target would judge the instance itself: report that in our own words.
            raw.remove("instance");
            self.add(
                "target.instance must be \"new\" or {\"sameAs\": \"<session node id>\"}",
                at,
            );
        }
        if let Err(problem) = crate::mono::cloud_api::validate::validate_target_except(
            &serde_json::Value::Object(raw),
            &json!({ "harness": "claude" }),
            &unfilled,
        ) {
            // With an invalid instance only the kind and the options are judged: the instance
            // was dropped, so a lone "only applies when creating" cannot be said about it.
            if !(invalid_instance && problem.contains("only applies when creating")) {
                self.add(format!("target: {problem}"), at);
            }
        }
        if let TargetInstance::SameAs(other) = &target.instance {
            self.check_same_as(node, target, other);
        }
    }

    fn check_same_as(&mut self, node: &Node, target: &SessionTarget, other: &str) {
        let at = Some(node.id.as_str());
        let what = "target.instance sameAs";
        let Some(found) = self.g.by_id.get(other).copied() else {
            self.add(format!("{what} \"{other}\" does not exist"), at);
            return;
        };
        let NodeKind::Session {
            target: other_target,
            project: other_project,
            ..
        } = &found.kind
        else {
            self.add(format!("{what} \"{other}\" must be a session node"), at);
            return;
        };
        if other == node.id {
            self.add(format!("{what} \"{other}\" cannot be the node itself"), at);
            return;
        }
        match other_target {
            None => self.add(
                format!("{what} \"{other}\" must be a cloud session node (one with a target)"),
                at,
            ),
            Some(t) if t.kind != target.kind => self.add(
                format!(
                    "{what} \"{other}\" must be the same kind: it is a {}, this node is a {}",
                    t.kind, target.kind
                ),
                at,
            ),
            Some(_) => {}
        }
        if let NodeKind::Session { project, .. } = &node.kind {
            if project != other_project {
                self.add(
                    format!(
                        "{what} \"{other}\" must use the same project input: it uses {other_project}, this node uses {project}"
                    ),
                    at,
                );
            }
        }
        if !self.ancestors(&node.id).contains(other) {
            self.add(
                format!("{what} \"{other}\" must run before this node (upstream of it)"),
                at,
            );
        }
    }

    /// A node that decides with AI needs a model to ask: the workflow's, or the nearest upstream
    /// session's.
    fn check_decision_model(&mut self, node_id: &str, who: &str) {
        if decision_model_for(self.w, node_id).is_none() {
            self.add(
                format!("{who} decides with AI but no model is set: set the workflow's decisionModel, or put a session step before it"),
                Some(node_id),
            );
        }
    }

    /// `mode` and `surface` of a session node. A terminal session is the provider's own CLI: only
    /// Claude takes a first prompt there, it is local, and it needs the hooks that tell when a
    /// turn ended, which Windows has not.
    fn check_mode_and_surface(
        &mut self,
        node: &Node,
        harness: Option<&str>,
        model: Option<&str>,
        cloud: bool,
    ) {
        let NodeKind::Session { mode, surface, .. } = &node.kind else {
            return;
        };
        let at = Some(node.id.as_str());
        if SessionMode::parse(mode.as_deref()).is_none() {
            self.add(
                format!(
                    "mode \"{}\" is not valid: use auto or waitForMe",
                    mode.as_deref().unwrap_or("")
                ),
                at,
            );
        }
        match SessionSurface::parse(surface.as_deref()) {
            None => self.add(
                format!(
                    "surface \"{}\" is not valid: use chat or terminal",
                    surface.as_deref().unwrap_or("")
                ),
                at,
            ),
            Some(SessionSurface::Terminal) => {
                let project = super::board_edit::project_path(self.w, node);
                for problem in
                    terminal_problems(project.as_deref(), harness, model, cloud, self.windows)
                {
                    self.add(problem, at);
                }
            }
            Some(SessionSurface::Chat) => {}
        }
    }

    fn check_timeout(&mut self, node: &Node, timeout: Option<f64>) {
        let Some(t) = timeout else { return };
        // Parsed numbers are finite, so `<=` is the negation of `>` here.
        if t <= 0.0 {
            self.add("timeoutMinutes must be greater than 0", Some(&node.id));
        } else if t > MAX_TIMEOUT_MINUTES as f64 {
            self.add(
                format!("timeoutMinutes must be at most {MAX_TIMEOUT_MINUTES} (24 hours)"),
                Some(&node.id),
            );
        }
    }

    fn check_node(&mut self, node: &Node) {
        if let Some(parent) = &node.parent {
            match self.g.by_id.get(parent.as_str()) {
                None => self.add(
                    format!("parent \"{parent}\" does not exist"),
                    Some(&node.id),
                ),
                Some(p) if !matches!(p.kind, NodeKind::ForEach { .. }) => self.add(
                    format!("parent \"{parent}\" must be a For each node"),
                    Some(&node.id),
                ),
                Some(_) => {}
            }
        }
        self.check_paths(node);
        match &node.kind {
            NodeKind::Schedule { schedule } => {
                if let Some(problem) = schedule_problem(schedule) {
                    self.add(format!("Invalid schedule: {problem}"), Some(&node.id));
                }
            }
            NodeKind::Manual => {}
            NodeKind::Event(event) => self.check_event_trigger(node, event),
            NodeKind::Session {
                project,
                prompt,
                checkout,
                output,
                harness,
                model,
                nest_under,
                timeout_minutes,
                target,
                account,
                access,
                folder,
                link_work_item,
                ..
            } => {
                self.check_project(node, project);
                self.check_session_access_and_links(
                    node,
                    access.as_deref(),
                    folder.as_deref(),
                    *link_work_item,
                    target.is_some(),
                );
                if target.is_none() {
                    self.check_checkout(node, project, checkout);
                }
                self.check_text(prompt, node);
                for name in output.keys() {
                    if !is_map_key(name) {
                        self.add(
                            format!("Invalid output field name \"{name}\": use letters, digits and underscores"),
                            Some(&node.id),
                        );
                    } else if is_builtin_name(name) {
                        self.add(
                            format!("Output field \"{name}\" is a built-in output (the built-ins are {}); use another name", builtin_list()),
                            Some(&node.id),
                        );
                    }
                }
                self.check_mode_and_surface(
                    node,
                    harness.as_deref(),
                    model.as_deref(),
                    target.is_some(),
                );
                if let Checkout::WorktreeOf(of) = checkout {
                    self.check_session_ref(of, "checkout worktreeOf", node);
                    if target.is_none() && self.runs_in_cloud(of) {
                        self.add(
                            format!("checkout worktreeOf \"{of}\": that node runs in the cloud and has no local worktree"),
                            Some(&node.id),
                        );
                    }
                }
                if let Some(target) = target {
                    self.check_target(
                        node,
                        target,
                        checkout,
                        harness.as_deref(),
                        model.as_deref(),
                        account.as_deref(),
                    );
                } else if let Some(account) = account {
                    // A local step runs with this app account of its harness. Whether the
                    // account exists is judged against the catalog (`session_node_problem`),
                    // like the model.
                    self.check_account_shape(account, Some(&node.id));
                    // An account belongs to a harness, so the step must say which one: the
                    // run would otherwise look it up in the app's default harness.
                    let owner = harness.as_deref().filter(|h| !h.is_empty()).is_some()
                        || model
                            .as_deref()
                            .and_then(super::models::id_harness)
                            .is_some();
                    if !owner && !account.trim().is_empty() {
                        self.add(
                            "account needs a harness: set harness (or a model that names one), as an account belongs to one harness",
                            Some(&node.id),
                        );
                    }
                }
                if let Some(target) = nest_under {
                    self.check_session_ref(target, "nestUnder", node);
                }
                self.check_timeout(node, *timeout_minutes);
            }
            NodeKind::Command {
                project,
                command,
                cwd,
                timeout_minutes,
                on_failure,
            } => {
                self.check_project(node, project);
                if let Some(value) = on_failure
                    .as_deref()
                    .filter(|v| !matches!(*v, "fail" | "continue"))
                {
                    self.add(
                        format!("onFailure \"{value}\" is not valid: use fail or continue"),
                        Some(&node.id),
                    );
                }
                self.check_text(command, node);
                // Commands are shell text, so quoting problems are security problems.
                for problem in shell_template_problems(command) {
                    self.add(problem, Some(&node.id));
                }
                if let Some(Cwd::WorktreeOf(target)) = cwd {
                    self.check_session_ref(target, "cwd worktreeOf", node);
                    if self.runs_in_cloud(target) {
                        self.add(
                            format!("cwd worktreeOf \"{target}\": that node runs in the cloud and has no local worktree"),
                            Some(&node.id),
                        );
                    }
                }
                self.check_timeout(node, *timeout_minutes);
            }
            NodeKind::If {
                condition,
                decide,
                question,
            } => {
                let has_condition = condition.as_deref().is_some_and(|c| !js_trim(c).is_empty());
                if has_condition == decide.is_some() {
                    self.add(
                        "An If node needs either a condition or decide \"ai\", not both or neither",
                        Some(&node.id),
                    );
                }
                if decide.is_some() {
                    self.check_decision_model(&node.id, &format!("The If node \"{}\"", node.id));
                }
                if has_condition {
                    if let Some(problem) = condition.as_deref().and_then(condition_syntax_problem) {
                        self.add(problem, Some(&node.id));
                    }
                }
                if let Some(c) = condition.as_deref().filter(|c| !c.is_empty()) {
                    self.check_text(c, node);
                }
                if let Some(q) = question.as_deref().filter(|q| !q.is_empty()) {
                    self.check_text(q, node);
                }
            }
            NodeKind::Switch {
                value,
                cases,
                decide,
                question,
            } => {
                let has_value = value.as_deref().is_some_and(|v| !js_trim(v).is_empty());
                if has_value == decide.is_some() {
                    self.add(
                        "A Switch node needs either a value or decide \"ai\", not both or neither",
                        Some(&node.id),
                    );
                }
                if decide.is_some() {
                    self.check_decision_model(
                        &node.id,
                        &format!("The Switch node \"{}\"", node.id),
                    );
                }
                if cases.is_empty() {
                    self.add("A Switch node needs at least one case", Some(&node.id));
                }
                let mut seen: HashSet<&str> = HashSet::new();
                for case in cases {
                    if js_trim(case).is_empty() {
                        self.add("A Switch case cannot be blank", Some(&node.id));
                    } else if case == SWITCH_DEFAULT {
                        self.add(
                            format!(
                                "\"{SWITCH_DEFAULT}\" is reserved for the Switch fallback and cannot be a case"
                            ),
                            Some(&node.id),
                        );
                    } else if !seen.insert(case.as_str()) {
                        self.add(
                            format!("Switch case \"{case}\" is listed more than once"),
                            Some(&node.id),
                        );
                    }
                }
                if let Some(v) = value.as_deref().filter(|v| !v.is_empty()) {
                    self.check_text(v, node);
                }
                if let Some(q) = question.as_deref().filter(|q| !q.is_empty()) {
                    self.check_text(q, node);
                }
            }
            NodeKind::ForEach {
                list,
                item,
                max_parallel,
            } => {
                if js_trim(list).is_empty() {
                    self.add("A For each node needs an input list", Some(&node.id));
                } else {
                    self.check_text(list, node);
                }
                let name = item.clone().unwrap_or_else(|| "item".into());
                if !is_name(&name)
                    || RESERVED_NODE_IDS.contains(&name.as_str())
                    || self.g.by_id.contains_key(name.as_str())
                {
                    self.add(
                        format!("Invalid loop variable name \"{name}\""),
                        Some(&node.id),
                    );
                }
                if let Some(p) = max_parallel {
                    if !(is_whole(*p) && *p >= 1.0 && *p <= MAX_PARALLEL_LIMIT as f64) {
                        self.add(
                            format!(
                                "maxParallel must be a whole number from 1 to {MAX_PARALLEL_LIMIT}"
                            ),
                            Some(&node.id),
                        );
                    }
                }
            }
        }
    }

    /// The summary is rendered with `inputs`, `run`, `trigger`, `results` and the outputs of
    /// top-level nodes (see `compose_report`). Steps inside a For each, and its loop variable, are
    /// not in that scope: their outputs reach the summary through `results`.
    fn check_summary_template(&mut self, template: &str) {
        let loop_names: HashSet<String> = self.w.nodes.iter().filter_map(item_name).collect();
        let mut readable: Vec<String> = Vec::new();
        for v in template_vars(template) {
            let head = v.split('.').next().unwrap_or("");
            if head == "results" {
                continue;
            }
            let target = self.g.by_id.get(head).copied();
            if let Some(parent) = target.and_then(|t| t.parent.as_deref()) {
                self.add(
                    format!(
                        "The summary cannot read \"{v}\": steps inside a For each are listed in {{{{results}}}} (or use {{{{{parent}.results}}}})."
                    ),
                    None,
                );
            } else if target.is_none()
                && head != "inputs"
                && head != "run"
                && loop_names.contains(head)
            {
                self.add(
                    format!(
                        "The summary cannot read \"{v}\": the loop variable only exists inside a For each; use {{{{results}}}}."
                    ),
                    None,
                );
            } else {
                readable.push(v);
            }
        }
        let run_vars: Vec<&str> = RUN_VARS
            .iter()
            .chain(REPORT_RUN_VARS.iter())
            .copied()
            .collect();
        // Every top-level node has run by the time the summary is written.
        let scope: HashSet<String> = self
            .w
            .nodes
            .iter()
            .filter(|n| n.parent.is_none())
            .map(|n| n.id.clone())
            .collect();
        self.check_var_list(&readable, None, &scope, &HashSet::new(), &run_vars);
    }
}

/// The input name of `{{inputs.<name>}}` when `project` is exactly that.
fn project_ref(project: &str) -> Option<&str> {
    let name = project.strip_prefix("{{inputs.")?.strip_suffix("}}")?;
    (!name.is_empty()
        && !name
            .chars()
            .any(|c| matches!(c, '{' | '}' | '.') || js_space(c)))
    .then_some(name)
}

/// What `habitSchedule()` would throw for this schedule, if anything.
fn schedule_problem(s: &Schedule) -> Option<String> {
    let mut input = json!({
        "kind": s.schedule_kind,
        "time": s.time,
        "minute": s.minute,
        "dayOfWeek": s.day_of_week,
    });
    if let Some(hours) = s.interval_hours {
        input["hours"] = json!(hours);
    }
    Schedule::from_cli(&input).err()
}

pub const REQUIRES_MAX: usize = 30;
pub const REQUIREMENT_HINT_MAX: usize = 300;
const MCP_NAME_MAX: usize = 128;

/// `^[A-Za-z0-9][A-Za-z0-9._+-]{0,63}$`: a command name, never a path or anything a shell reads.
pub fn is_cli_name(name: &str) -> bool {
    let b = name.as_bytes();
    (1..=64).contains(&b.len())
        && b[0].is_ascii_alphanumeric()
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'+' | b'-'))
}

/// `^[A-Za-z_][A-Za-z0-9_]{0,127}$`
pub fn is_env_name(name: &str) -> bool {
    let b = name.as_bytes();
    (1..=128).contains(&b.len())
        && (b[0].is_ascii_alphabetic() || b[0] == b'_')
        && b[1..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// An MCP server name is only compared with the names the harness reports, so spaces inside are
/// fine ("docs server"); control characters and edge spaces are not.
fn is_mcp_name(name: &str) -> bool {
    (1..=MCP_NAME_MAX).contains(&name.chars().count())
        && !name.chars().any(char::is_control)
        && name.trim() == name
}

fn requirement_problem(r: &Requirement) -> Option<String> {
    let name = &r.name;
    let ok = match r.kind {
        RequirementKind::Cli => is_cli_name(name),
        RequirementKind::Env => is_env_name(name),
        RequirementKind::Mcp => is_mcp_name(name),
    };
    if !ok {
        let rule = match r.kind {
            RequirementKind::Cli => {
                "a command name of letters, digits, dots, underscores, plus signs and hyphens (max 64), with no path or spaces"
            }
            RequirementKind::Env => {
                "letters, digits and underscores, not starting with a digit (max 128)"
            }
            RequirementKind::Mcp => {
                "1 to 128 characters, no control characters, no leading or trailing space"
            }
        };
        return Some(format!(
            "Invalid {} requirement {name:?}: use {rule}",
            r.kind.key()
        ));
    }
    let hint = r.hint.as_deref()?;
    if hint.chars().count() > REQUIREMENT_HINT_MAX {
        return Some(format!(
            "The hint of requirement {} {name} is too long (max {REQUIREMENT_HINT_MAX} characters)",
            r.kind.key()
        ));
    }
    if hint.chars().any(char::is_control) {
        return Some(format!(
            "The hint of requirement {} {name} must not contain control characters",
            r.kind.key()
        ));
    }
    None
}

/// What a template in node `node_id` may refer to, by the same rules `validate_workflow` applies
/// to it: the nodes whose output is in scope and the loop variable names (innermost first).
/// `None` when the workflow has no such node. The variable list of the inspector is built on this
/// so it can never offer what validation would refuse.
pub(super) fn node_scope(w: &Workflow, node_id: &str) -> Option<(HashSet<String>, Vec<String>)> {
    let c = Checker {
        w,
        windows: false,
        g: Graph::new(w),
        issues: Vec::new(),
        ancestors_cache: RefCell::default(),
        descendants_cache: RefCell::default(),
    };
    let node = c.g.by_id.get(node_id).copied()?;
    // Innermost first; a name an inner loop shares with an outer one is the inner loop's.
    let mut items: Vec<String> = Vec::new();
    for name in c.parent_chain(node).iter().filter_map(|p| item_name(p)) {
        if !items.contains(&name) {
            items.push(name);
        }
    }
    Some((c.scope_of(node_id), items))
}

pub fn validate_workflow(w: &Workflow) -> Vec<WorkflowIssue> {
    validate_workflow_on(w, cfg!(windows))
}

/// `validate_workflow` for an app that runs on Windows or not.
pub fn validate_workflow_on(w: &Workflow, windows: bool) -> Vec<WorkflowIssue> {
    let mut c = Checker {
        w,
        windows,
        g: Graph::new(w),
        issues: Vec::new(),
        ancestors_cache: RefCell::default(),
        descendants_cache: RefCell::default(),
    };

    // --- structure ---------------------------------------------------------------------------
    let triggers: Vec<&Node> = w.nodes.iter().filter(|n| n.is_trigger()).collect();
    if triggers.is_empty() {
        c.add("A workflow needs at least one trigger (found 0)", None);
    } else if triggers.len() > TRIGGERS_MAX {
        c.add(
            format!(
                "A workflow can have at most {TRIGGERS_MAX} triggers (found {})",
                triggers.len()
            ),
            None,
        );
    }
    if triggers.len() > 1 {
        // Any trigger can start a run, so each must lead to the same first step.
        let all: Vec<Vec<String>> = triggers
            .iter()
            .map(|t| {
                let mut next: Vec<String> =
                    c.g.next
                        .get(t.id.as_str())
                        .map(|n| n.iter().map(|s| s.to_string()).collect())
                        .unwrap_or_default();
                next.sort_unstable();
                next.dedup();
                next
            })
            .collect();
        for (trigger, steps) in triggers.iter().zip(&all) {
            if steps.is_empty() {
                c.add(
                    format!(
                        "Trigger \"{}\" is not connected: every trigger must lead to the same first step",
                        trigger.id
                    ),
                    Some(&trigger.id),
                );
            } else if *steps != all[0] {
                c.add(
                    format!(
                        "Trigger \"{}\" leads to {}, but \"{}\" leads to {}: every trigger must lead to the same first step",
                        trigger.id,
                        steps.join(", "),
                        triggers[0].id,
                        all[0].join(", ")
                    ),
                    Some(&trigger.id),
                );
            }
        }
    }

    let mut ids: HashSet<&str> = HashSet::new();
    for node in &w.nodes {
        if !is_node_id(&node.id) {
            c.add(
                format!(
                    "Invalid node id \"{}\": use lowercase letters, digits and underscores, starting with a letter (max 40)",
                    node.id
                ),
                Some(&node.id),
            );
        }
        if RESERVED_NODE_IDS.contains(&node.id.as_str()) {
            c.add(
                format!(
                    "Node id \"{}\" is reserved (it is a template variable)",
                    node.id
                ),
                Some(&node.id),
            );
        }
        if ids.contains(node.id.as_str()) {
            c.add(format!("Duplicate node id \"{}\"", node.id), Some(&node.id));
        }
        ids.insert(&node.id);
    }

    for name in w.inputs.keys() {
        if !is_map_key(name) {
            c.add(
                format!("Invalid input name \"{name}\": use letters, digits and underscores"),
                None,
            );
        }
    }

    if w.requires.len() > REQUIRES_MAX {
        c.add(
            format!(
                "Too many requirements ({}); a workflow may declare at most {REQUIRES_MAX}",
                w.requires.len()
            ),
            None,
        );
    }
    let mut seen_requirements: HashSet<(RequirementKind, &str)> = HashSet::new();
    for r in &w.requires {
        if let Some(problem) = requirement_problem(r) {
            c.add(problem, None);
        }
        if !seen_requirements.insert((r.kind, r.name.as_str())) {
            c.add(
                format!("Duplicate requirement {} {:?}", r.kind.key(), r.name),
                None,
            );
        }
    }

    for e in &w.edges {
        for end in [&e.from, &e.to] {
            if !c.g.by_id.contains_key(end.as_str()) {
                c.add(
                    format!(
                        "Edge {} -> {} points at \"{end}\", which does not exist",
                        e.from, e.to
                    ),
                    None,
                );
            }
        }
    }

    let cyclic = c.g.cycle_nodes();
    if !cyclic.is_empty() {
        c.add(
            format!(
                "The workflow has a cycle without a loop edge ({}); declare a loop edge to repeat steps",
                cyclic.join(", ")
            ),
            None,
        );
    }

    c.check_workspace();

    // --- per node, in the order the user reads them ------------------------------------------
    for node in &w.nodes {
        c.check_node(node);
    }

    // --- edges -------------------------------------------------------------------------------
    let mut loop_sources: HashSet<&str> = HashSet::new();
    let mut switch_handles: HashSet<(&str, &str)> = HashSet::new();
    for e in &w.edges {
        let from = c.g.by_id.get(e.from.as_str()).copied();
        let to = c.g.by_id.get(e.to.as_str()).copied();
        let is_if = |n: Option<&Node>| n.is_some_and(|n| matches!(n.kind, NodeKind::If { .. }));
        let switch_cases = from.and_then(|n| match &n.kind {
            NodeKind::Switch { cases, .. } => Some(cases),
            _ => None,
        });
        if e.handle.is_some() && from.is_some() && !is_if(from) && switch_cases.is_none() {
            c.add(
                format!(
                    "Edge {} -> {} has a handle, but only If and Switch nodes have handles",
                    e.from, e.to
                ),
                Some(&e.from),
            );
        }
        if is_if(from) {
            if e.loop_spec.is_none() && e.handle.is_none() {
                c.add(
                    format!(
                        "Edge {} -> {} leaves an If node without a \"true\" or \"false\" handle",
                        e.from, e.to
                    ),
                    Some(&e.from),
                );
            }
            if let Some(Handle::Case(name)) = &e.handle {
                c.add(
                    format!(
                        "Edge {} -> {} leaves an If node with handle \"{name}\"; use \"true\" or \"false\"",
                        e.from, e.to
                    ),
                    Some(&e.from),
                );
            }
        }
        if let Some(cases) = switch_cases {
            match &e.handle {
                None if e.loop_spec.is_none() => c.add(
                    format!(
                        "Edge {} -> {} leaves a Switch node without a case or \"{SWITCH_DEFAULT}\" handle",
                        e.from, e.to
                    ),
                    Some(&e.from),
                ),
                Some(h) if h.as_str() != SWITCH_DEFAULT && !cases.iter().any(|x| x == h.as_str()) => {
                    c.add(
                        format!(
                            "Edge {} -> {} leaves a Switch node with handle \"{}\", which is not one of its cases or \"{SWITCH_DEFAULT}\"",
                            e.from,
                            e.to,
                            h.as_str()
                        ),
                        Some(&e.from),
                    )
                }
                Some(h) => {
                    let twins = w
                        .edges
                        .iter()
                        .filter(|o| o.from == e.from && o.handle.as_ref() == Some(h))
                        .count();
                    if twins > 1 && switch_handles.insert((e.from.as_str(), h.as_str())) {
                        c.add(
                            format!(
                                "Switch node \"{}\" has more than one edge for handle \"{}\"; only one is allowed",
                                e.from,
                                h.as_str()
                            ),
                            Some(&e.from),
                        );
                    }
                }
                None => {}
            }
        }
        let (Some(spec), Some(from), Some(to)) = (&e.loop_spec, from, to) else {
            continue;
        };

        if !matches!(
            from.kind,
            NodeKind::Session { .. } | NodeKind::Command { .. }
        ) {
            c.add(
                format!(
                    "Loop edge {} -> {}: a loop can only start from a session or command node",
                    e.from, e.to
                ),
                Some(&e.from),
            );
        }
        let sources = w
            .edges
            .iter()
            .filter(|o| o.loop_spec.is_some() && o.from == e.from)
            .count();
        if sources > 1 && loop_sources.insert(e.from.as_str()) {
            c.add(
                format!(
                    "Node \"{}\" is the source of more than one loop edge; only one is allowed",
                    e.from
                ),
                Some(&e.from),
            );
        }
        if !c.ancestors(&e.from).contains(e.to.as_str()) {
            c.add(
                format!(
                    "Loop edge {} -> {}: \"{}\" must be an ancestor of \"{}\"",
                    e.from, e.to, e.to, e.from
                ),
                Some(&e.from),
            );
        }
        if from.parent != to.parent {
            c.add(
                format!(
                    "Loop edge {} -> {} must stay inside the same For each",
                    e.from, e.to
                ),
                Some(&e.from),
            );
        }
        let rounds = spec.max_rounds;
        if !(is_whole(rounds) && rounds >= 1.0 && rounds <= MAX_ROUNDS_LIMIT as f64) {
            c.add(
                format!(
                    "Loop edge {} -> {}: maxRounds must be a whole number from 1 to {MAX_ROUNDS_LIMIT}",
                    e.from, e.to
                ),
                Some(&e.from),
            );
        }
        if is_ai_decide(&spec.decide) {
            c.check_decision_model(&e.from, &format!("Loop edge {} -> {}", e.from, e.to));
        } else {
            if js_trim(&spec.decide).is_empty() {
                c.add(
                    format!(
                        "Loop edge {} -> {}: decide must be \"ai\" or a condition",
                        e.from, e.to
                    ),
                    Some(&e.from),
                );
            } else {
                if let Some(problem) = condition_syntax_problem(&spec.decide) {
                    c.add(
                        format!("Loop edge {} -> {}: {problem}", e.from, e.to),
                        Some(&e.from),
                    );
                }
                let mut scope = c.scope_of(&e.from);
                scope.insert(e.from.clone());
                let item_names = c.item_names(from);
                c.check_vars(&spec.decide, Some(&e.from), &scope, &item_names);
            }
        }
    }

    if let Some(template) = w.summary_template.as_deref().filter(|t| !t.is_empty()) {
        c.check_text_in(None, "summaryTemplate", template, false);
        c.check_summary_template(template);
    }

    c.issues
}

// --- warnings ------------------------------------------------------------------------------

/// What a step with a checkout of its own shares with other steps: steps with the same key write
/// into the same folder. `None` for a step that is not on this computer or writes nowhere shared.
fn worktree_key(w: &Workflow, g: &Graph, node: &Node, depth: usize) -> Option<String> {
    let project = |own: &str| {
        let own = js_trim(own);
        if own.is_empty() {
            js_trim(&w.workspace.project).to_string()
        } else {
            own.to_string()
        }
    };
    let run_key = |own: &str| {
        if w.workspace.per_run() {
            // One worktree per run, and one per branch of a For each.
            format!("run:{}", node.parent.as_deref().unwrap_or(""))
        } else {
            format!("root:{}", project(own))
        }
    };
    match &node.kind {
        NodeKind::Session {
            project: own,
            checkout,
            target: None,
            ..
        } => match checkout {
            Checkout::Run => Some(run_key(own)),
            Checkout::Root => Some(format!("root:{}", project(own))),
            Checkout::Existing(path) => Some(format!("path:{path}")),
            Checkout::NewWorktree => Some(format!("own:{}", node.id)),
            Checkout::WorktreeOf(other) if depth < 8 => g
                .by_id
                .get(other.as_str())
                .and_then(|n| worktree_key(w, g, n, depth + 1)),
            Checkout::WorktreeOf(_) => None,
        },
        NodeKind::Command {
            project: own, cwd, ..
        } => match cwd {
            None => Some(run_key(own)),
            Some(Cwd::Root) => Some(format!("root:{}", project(own))),
            Some(Cwd::WorktreeOf(other)) if depth < 8 => g
                .by_id
                .get(other.as_str())
                .and_then(|n| worktree_key(w, g, n, depth + 1)),
            Some(Cwd::WorktreeOf(_)) => None,
        },
        _ => None,
    }
}

/// Whether `a` and `b` sit on different sides of one If or Switch, so only one of them runs.
fn exclusive(g: &Graph, w: &Workflow, a: &str, b: &str) -> bool {
    let side = |to: &str| -> HashSet<String> {
        let mut set: HashSet<String> = reach(to, &g.next).into_iter().map(str::to_string).collect();
        set.insert(to.to_string());
        set
    };
    for node in &w.nodes {
        if !matches!(node.kind, NodeKind::If { .. } | NodeKind::Switch { .. }) {
            continue;
        }
        let outs: Vec<(&str, &str)> = w
            .edges
            .iter()
            .filter(|e| e.loop_spec.is_none() && e.from == node.id)
            .filter_map(|e| e.handle.as_ref().map(|h| (h.as_str(), e.to.as_str())))
            .collect();
        for (h1, t1) in &outs {
            for (h2, t2) in &outs {
                if h1 == h2 {
                    continue;
                }
                let (s1, s2) = (side(t1), side(t2));
                if s1.contains(a) && s2.contains(b) && !s2.contains(a) && !s1.contains(b) {
                    return true;
                }
            }
        }
    }
    false
}

/// The steps and the workspace that name a project the app does not have (D3: projects resolve
/// against the app's projects only). A project that is `{{inputs.<name>}}` is judged by the value
/// the input holds, when it has one; empty means the workspace project. `projects` are the app's
/// project paths.
pub fn unknown_project_issues(w: &Workflow, projects: &[String]) -> Vec<WorkflowIssue> {
    let known = |text: &str| -> Option<bool> {
        let text = js_trim(text);
        if text.is_empty() {
            return None;
        }
        let path = match project_ref(text) {
            Some(name) => match w.input_values.get(name) {
                Some(super::model::InputValue::String(path)) if !js_trim(path).is_empty() => {
                    path.clone()
                }
                _ => return None,
            },
            None if text.contains("{{") => return None,
            None => text.to_string(),
        };
        Some(crate::mono::resolve_project(projects, &path).is_ok())
    };
    let mut out = Vec::new();
    if known(&w.workspace.project) == Some(false) {
        out.push(WorkflowIssue {
            node_id: None,
            message: format!(
                "workspace.project \"{}\" is not one of the app's projects: add it to the app or pick another",
                js_trim(&w.workspace.project)
            ),
        });
    }
    for node in &w.nodes {
        let project = match &node.kind {
            NodeKind::Session { project, .. } | NodeKind::Command { project, .. } => project,
            NodeKind::Event(EventTrigger {
                project: Some(project),
                ..
            }) => project,
            _ => continue,
        };
        if known(project) == Some(false) {
            out.push(WorkflowIssue {
                node_id: Some(node.id.clone()),
                message: format!(
                    "project \"{}\" is not one of the app's projects: add it to the app or pick another",
                    js_trim(project)
                ),
            });
        }
    }
    out
}

/// Advice about a definition that never blocks a save or a run: a risk the user may accept.
/// Today it covers steps that can run at the same time in one worktree (D25 included).
pub fn workflow_warnings(w: &Workflow) -> Vec<WorkflowIssue> {
    let g = Graph::new(w);
    let mut out = Vec::new();
    let writers: Vec<(&Node, String)> = w
        .nodes
        .iter()
        .filter_map(|n| worktree_key(w, &g, n, 0).map(|key| (n, key)))
        .collect();
    let mut ancestors: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (n, _) in &writers {
        ancestors.insert(n.id.as_str(), reach(n.id.as_str(), &g.prev));
    }
    for (i, (a, key_a)) in writers.iter().enumerate() {
        for (b, key_b) in &writers[i + 1..] {
            if key_a != key_b || a.id == b.id {
                continue;
            }
            let ordered = ancestors[a.id.as_str()].contains(b.id.as_str())
                || ancestors[b.id.as_str()].contains(a.id.as_str());
            if ordered || exclusive(&g, w, &a.id, &b.id) {
                continue;
            }
            let place = if key_a.starts_with("run:") {
                "the run worktree".to_string()
            } else if let Some(project) = key_a.strip_prefix("root:") {
                format!("the project folder {project}")
            } else if let Some(path) = key_a.strip_prefix("path:") {
                format!("the folder {path}")
            } else {
                "the same worktree".to_string()
            };
            out.push(WorkflowIssue {
                node_id: Some(b.id.clone()),
                message: format!(
                    "Steps \"{}\" and \"{}\" can run at the same time and both write into {place}: connect one after the other, or give one a checkout of its own (newWorktree)",
                    a.id, b.id
                ),
            });
        }
    }
    // The items of a For each go in parallel: a step that writes into a folder shared by every
    // item (the project folder or a named one) races with itself.
    for (node, key) in &writers {
        if !(key.starts_with("root:") || key.starts_with("path:")) {
            continue;
        }
        let parallel = std::iter::successors(node.parent.as_deref(), |id| {
            g.by_id.get(id).and_then(|n| n.parent.as_deref())
        })
        .filter_map(|id| g.by_id.get(id))
        .find_map(|n| match &n.kind {
            NodeKind::ForEach { max_parallel, .. } => {
                Some(max_parallel.unwrap_or(f64::from(DEFAULT_MAX_PARALLEL)))
            }
            _ => None,
        });
        if parallel.is_some_and(|p| p > 1.0) {
            let place = match key.strip_prefix("root:") {
                Some(project) => format!("the project folder {project}"),
                None => format!("the folder {}", key.trim_start_matches("path:")),
            };
            out.push(WorkflowIssue {
                node_id: Some(node.id.clone()),
                message: format!(
                    "Step \"{}\" runs for several items at the same time and every item writes into {place}: lower maxParallel to 1, or give each item a worktree of its own (checkout run with a perRun workspace, or newWorktree)",
                    node.id
                ),
            });
        }
    }
    // Issue and PR text from outside people goes straight into the prompt of a step downstream
    // of an event trigger, so full access there lets a stranger steer an unattended agent.
    for node in &w.nodes {
        if node.kind.session_access() == FULL_ACCESS
            && reach(node.id.as_str(), &g.prev).iter().any(|a| {
                g.by_id
                    .get(a)
                    .is_some_and(|n| matches!(n.kind, NodeKind::Event(_)))
            })
        {
            out.push(WorkflowIssue {
                node_id: Some(node.id.clone()),
                message: format!(
                    "Step \"{}\" has full access and runs after an event trigger: text from an issue or pull request, which anyone may write, reaches its prompt and the agent could run commands unattended. Use auto-accept-edits or auto instead",
                    node.id
                ),
            });
        }
    }
    // Without a worktree per run (mode none, or perRun with no workspace.project, which makes
    // none), runs that go at once write into the same project folder.
    let shared_root =
        |key: &str| key.starts_with("root:") || (key.starts_with("run:") && !w.workspace.per_run());
    let concurrent = w.concurrency.limit() > 1;
    if concurrent && !w.workspace.per_run() && writers.iter().any(|(_, key)| shared_root(key)) {
        let why = if w.workspace.mode == WorkspaceMode::None {
            "with workspace mode none"
        } else {
            "with no workspace project, so no run worktree is made"
        };
        out.push(WorkflowIssue {
            node_id: None,
            message: format!(
                "Up to {} runs of this workflow can go at the same time and, {why}, its steps write into the project folder itself: set concurrency.max to 1, or let each run work in its own worktree (workspace mode perRun with a project)",
                w.concurrency.limit()
            ),
        });
    }
    out
}

/// Where the model an AI decision runs on came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecisionModelSource {
    /// The workflow's `decisionModel`.
    Workflow,
    /// The nearest upstream session node.
    Session(NodeId),
}

/// The harness, model and effort an AI decision is asked with. From a session node, a field the
/// node leaves unset is `None`: the runner then uses the app's default for a new session, as that
/// node would.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedDecisionModel {
    pub source: DecisionModelSource,
    pub harness: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// The model the AI decision of `node_id` (an If, a Switch, or the source node of a loop edge)
/// runs on: the workflow's `decisionModel` when it is set, otherwise the harness and model of the
/// nearest upstream session node (the node itself counts, for a loop edge on a session). `None`
/// when neither exists, which validation reports. Pure: the runner calls it too.
pub fn decision_model_for(w: &Workflow, node_id: &str) -> Option<ResolvedDecisionModel> {
    if let Some(model) = &w.decision_model {
        return Some(ResolvedDecisionModel {
            source: DecisionModelSource::Workflow,
            harness: Some(model.harness.clone()),
            model: model.model.clone(),
            effort: model.effort.clone(),
        });
    }
    let g = Graph::new(w);
    g.by_id.get(node_id)?;
    let position: HashMap<&str, usize> =
        g.order.iter().enumerate().map(|(i, id)| (*id, i)).collect();
    let mut seen: HashSet<&str> = HashSet::from([node_id]);
    let mut level: Vec<&str> = vec![node_id];
    while !level.is_empty() {
        // The nearest wins; among equals the one defined first.
        let nearest = level
            .iter()
            .copied()
            .filter(|id| {
                g.by_id
                    .get(id)
                    .is_some_and(|n| matches!(n.kind, NodeKind::Session { .. }))
            })
            .min_by_key(|id| position.get(id).copied().unwrap_or(usize::MAX));
        if let Some(id) = nearest {
            if let Some(NodeKind::Session {
                harness,
                model,
                effort,
                ..
            }) = g.by_id.get(id).map(|n| &n.kind)
            {
                let set = |v: &Option<String>| v.clone().filter(|v| !v.is_empty());
                return Some(ResolvedDecisionModel {
                    source: DecisionModelSource::Session(id.to_string()),
                    harness: set(harness),
                    model: set(model),
                    effort: set(effort),
                });
            }
        }
        let mut next: Vec<&str> = Vec::new();
        for id in &level {
            let node = g.by_id.get(id).copied();
            let parent = node.and_then(|n| n.parent.as_deref());
            for before in g.prev.get(id).into_iter().flatten().copied().chain(parent) {
                if g.by_id.contains_key(before) && seen.insert(before) {
                    next.push(before);
                }
            }
        }
        level = next;
    }
    None
}
