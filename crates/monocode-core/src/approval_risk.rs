//! How risky an approval is, for the remote devices that show it. It is information only: what
//! a device may answer is decided elsewhere and never from this.
//!
//! The level comes from structured data (the tool's name, its paths, the parsed command), never
//! from text the agent wrote about itself. What can not be judged is [`Risk::High`].
//!
//! * [`Risk::Low`]: editing files inside the working directory, and nothing else, so a client
//!   may treat `low` as "a file edit".
//! * [`Risk::Medium`]: a command on the known list, or reading inside the working directory.
//! * [`Risk::High`]: pushing and publishing, discarding Git work, anything outside the working
//!   directory, credentials, files that run code or grant permissions, and everything else.
//! * [`Risk::Payment`]: browser payments, banks and wallets. See [`browser_card`].
//!
//! Paths are resolved as the filesystem is when the request arrives; a link made later, or a
//! shell that moved to another folder in an earlier command, is not seen.

use crate::mono::browser::copy::CardFacts;
use crate::mono::browser::risk::signals::{
    is_checkout_path, site_category, FieldKind, SiteCategory,
};
use crate::mono::browser::risk::Category;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

mod command;

/// Ordered from the least to the most risky, so the risk of a whole request is the maximum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Low,
    Medium,
    High,
    Payment,
}

impl Risk {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Payment => "payment",
        }
    }
}

/// The working directory a request is judged against.
struct Scope {
    /// Canonical.
    root: PathBuf,
}

/// A file or folder name that holds credentials, runs code by itself or grants an agent
/// permissions. `name` is lower case.
fn sensitive(name: &str) -> bool {
    // Windows ignores trailing dots and spaces.
    let name = name.trim_end_matches([' ', '.']);
    if matches!(
        name,
        ".git"
            | ".github"
            | ".husky"
            | ".claude"
            | ".codex"
            | ".cursor"
            | ".vscode"
            | ".agents"
            | ".gemini"
            | ".opencode"
            | ".pi"
            | "opencode.json"
            | ".cargo"
            | ".circleci"
            | ".devcontainer"
            | ".gitattributes"
            | ".githooks"
            | ".gitlab-ci.yml"
            | ".pnpmfile.cjs"
            | ".pre-commit-config.yaml"
            | ".yarnrc"
            | ".yarnrc.yml"
            | "bunfig.toml"
            | "lefthook.yml"
            | ".dev.vars"
            | ".mcp.json"
            | ".envrc"
            | ".ssh"
            | ".aws"
            | ".gnupg"
            | ".kube"
            | ".npmrc"
            | ".netrc"
            | ".pypirc"
            | ".git-credentials"
            | ".credentials.json"
            | "credentials"
            | "credentials.json"
            | "credentials.toml"
            | "secrets.json"
            | "secrets.toml"
            | "secrets.yaml"
            | "secrets.yml"
            | "auth.json"
            | "id_rsa"
            | "id_dsa"
            | "id_ecdsa"
            | "id_ed25519"
    ) {
        return true;
    }
    // Also a pattern such as `.env*`.
    if let Some(rest) = name.strip_prefix(".env") {
        return !matches!(rest, ".example" | ".sample" | ".template");
    }
    if name.starts_with("service-account") && name.ends_with(".json") {
        return true;
    }
    [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".jks",
        ".keystore",
        ".keychain",
        ".kdbx",
        ".tfstate",
        ".tfvars",
    ]
    .iter()
    .any(|ext| name.ends_with(ext))
}

fn sensitive_path(path: &Path) -> bool {
    path.components().any(|part| match part {
        Component::Normal(name) => sensitive(&name.to_string_lossy().to_lowercase()),
        _ => false,
    })
}

impl Scope {
    fn new(cwd: &Path) -> Option<Self> {
        Some(Self {
            root: cwd.canonicalize().ok()?,
        })
    }

    /// Where `text` leads from `base`, following links and `..` as the filesystem does. `None`
    /// when it is outside the working directory, or passes outside it on the way from `base`.
    fn resolve(&self, base: &Path, text: &str, glob: bool) -> Option<PathBuf> {
        if text.starts_with('~') {
            return None;
        }
        let path = Path::new(text);
        let anchor: PathBuf = path
            .components()
            .take_while(|c| matches!(c, Component::Prefix(_) | Component::RootDir))
            .collect();
        let absolute = !anchor.as_os_str().is_empty();
        let mut current = if absolute {
            // `C:file` names a folder this can not know.
            if !path.has_root() {
                return None;
            }
            anchor.canonicalize().ok()?
        } else {
            base.to_path_buf()
        };
        let mut globbed = false;
        for part in path.components() {
            match part {
                Component::Prefix(_) | Component::RootDir | Component::CurDir => continue,
                Component::ParentDir => {
                    if globbed || !current.pop() {
                        return None;
                    }
                }
                Component::Normal(name) => {
                    // Only the last part may be a pattern: what it matches is not walked.
                    if globbed {
                        return None;
                    }
                    let name_text = name.to_string_lossy();
                    if glob && name_text.contains(['*', '?', '[']) {
                        // `.*` and `[.].` match `..`.
                        if name_text.starts_with(['.', '?', '['])
                            || self.matches_risky(&current, &name_text)
                        {
                            return None;
                        }
                        globbed = true;
                    }
                    let next = current.join(name);
                    current = match std::fs::symlink_metadata(&next) {
                        Ok(meta) => match next.canonicalize() {
                            Ok(target) => target,
                            // A link to nothing: writing through it makes its target.
                            Err(_) if meta.file_type().is_symlink() => return None,
                            Err(_) => next,
                        },
                        Err(_) => next,
                    };
                }
            }
            if !absolute && !current.starts_with(&self.root) {
                return None;
            }
        }
        current.starts_with(&self.root).then_some(current)
    }

    /// Whether `pattern` could match, in `dir`, a link that leads outside or a sensitive name.
    fn matches_risky(&self, dir: &Path, pattern: &str) -> bool {
        // Matching many stars takes too long to be worth judging.
        if pattern.matches('*').count() > 3 {
            return true;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        for (count, entry) in entries.enumerate() {
            let Ok(entry) = entry else { return true };
            if count >= 2_000 {
                return true;
            }
            let name = entry.file_name().to_string_lossy().to_lowercase();
            // A pattern that does not start with a dot skips hidden names.
            if !name.starts_with('.')
                && sensitive(&name)
                && wildcard(&pattern.to_lowercase(), &name)
            {
                return true;
            }
            if entry.file_type().map_or(true, |t| t.is_symlink())
                && !entry
                    .path()
                    .canonicalize()
                    .is_ok_and(|target| target.starts_with(&self.root))
            {
                return true;
            }
        }
        false
    }

    /// Whether `text`, used from `base`, stays inside and names nothing sensitive.
    fn allows(&self, base: &Path, text: &str, glob: bool) -> bool {
        !sensitive_path(Path::new(text))
            && self.resolve(base, text, glob).is_some_and(|target| {
                target
                    .strip_prefix(&self.root)
                    .is_ok_and(|rest| !sensitive_path(rest))
            })
    }

    fn all_inside<'a>(&self, paths: impl IntoIterator<Item = &'a str>) -> Option<bool> {
        let mut any = false;
        for path in paths {
            any = true;
            if !self.allows(&self.root, path, false) {
                return Some(false);
            }
        }
        any.then_some(true)
    }
}

/// Whether `name` matches a shell pattern. A bracket set counts as any one character.
fn wildcard(pattern: &str, name: &str) -> bool {
    let mut pattern = pattern.chars();
    match pattern.next() {
        None => name.is_empty(),
        Some('*') => {
            let rest = pattern.as_str();
            (0..=name.len())
                .filter(|at| name.is_char_boundary(*at))
                .any(|at| wildcard(rest, &name[at..]))
        }
        Some(first) => {
            let mut chars = name.chars();
            let Some(found) = chars.next() else {
                return false;
            };
            let matched = match first {
                '?' => true,
                '[' => {
                    pattern.by_ref().skip(1).find(|c| *c == ']');
                    true
                }
                c => c == found,
            };
            matched && wildcard(pattern.as_str(), chars.as_str())
        }
    }
}

/// `level` when there is at least one path and all stay inside, else high.
fn paths_at(level: Risk, paths: &[&str], cwd: &Path) -> Risk {
    match Scope::new(cwd).and_then(|scope| scope.all_inside(paths.iter().copied())) {
        Some(true) => level,
        _ => Risk::High,
    }
}

/// A shell command line run in `cwd`. Never below medium.
pub fn command(line: &str, cwd: &Path) -> Risk {
    command::line(line, cwd, cwd)
}

/// A Claude Code `can_use_tool` request.
pub fn claude(request: &Value, cwd: &Path) -> Risk {
    let tool = request["tool_name"].as_str().unwrap_or("");
    let input = &request["input"];
    let text = |key: &str| input[key].as_str();
    // Claude names the path or folders that made it ask when they are outside.
    let mut reached: Vec<&str> = request["blocked_path"].as_str().into_iter().collect();
    for update in request["permission_suggestions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|update| update["type"] == "addDirectories")
    {
        let Some(list) = update["directories"].as_array() else {
            return Risk::High;
        };
        for dir in list {
            let Some(dir) = dir.as_str() else {
                return Risk::High;
            };
            reached.push(dir);
        }
    }
    if !reached.is_empty() && paths_at(Risk::Low, &reached, cwd) == Risk::High {
        return Risk::High;
    }
    let file = |level, key| match text(key) {
        Some(path) => paths_at(level, &[path], cwd),
        None => Risk::High,
    };
    match tool {
        "Edit" | "Write" | "MultiEdit" => file(Risk::Low, "file_path"),
        "NotebookEdit" => file(Risk::Low, "notebook_path"),
        "Read" => file(Risk::Medium, "file_path"),
        "LS" => file(Risk::Medium, "path"),
        "Glob" | "Grep" => {
            let pattern = if tool == "Glob" { "pattern" } else { "glob" };
            if text(pattern).is_some_and(|p| {
                p.starts_with(['/', '~'])
                    || p.contains("..")
                    || p.contains('{')
                    || sensitive_path(Path::new(p))
            }) {
                Risk::High
            } else {
                paths_at(Risk::Medium, &[text("path").unwrap_or(".")], cwd)
            }
        }
        "Bash" if input["dangerouslyDisableSandbox"] != true => {
            text("command").map_or(Risk::High, |line| command(line, cwd))
        }
        _ => Risk::High,
    }
}

/// Whether any of `keys` of a request is set.
fn any_set(value: &Value, keys: &[&str]) -> bool {
    keys.iter().any(|key| !value[*key].is_null())
}

/// A Codex approval request. `item` is the recorded input of the tool it is about.
pub fn codex(method: &str, params: &Value, item: Option<&str>, cwd: &Path) -> Risk {
    // Asking for more than the run's sandbox allows.
    if any_set(
        params,
        &[
            "grantRoot",
            "additionalPermissions",
            "networkApprovalContext",
        ],
    ) {
        return Risk::High;
    }
    match method {
        "item/commandExecution/requestApproval" | "execCommandApproval" => {
            let dir = params["cwd"].as_str().map(Path::new).unwrap_or(cwd);
            match &params["command"] {
                Value::String(line) => command::line(line, cwd, dir),
                Value::Array(words) => {
                    match words.iter().map(Value::as_str).collect::<Option<Vec<_>>>() {
                        Some(words) => command::argv(&words, cwd, dir),
                        None => Risk::High,
                    }
                }
                _ => Risk::High,
            }
        }
        "item/fileChange/requestApproval" => {
            let Some(input) = item.and_then(|raw| serde_json::from_str::<Value>(raw).ok()) else {
                return Risk::High;
            };
            let Some(mut paths) = strings(&input["paths"]) else {
                return Risk::High;
            };
            paths.extend(strings(&input["movePaths"]).unwrap_or_default());
            let level = if input["deletes"] == true {
                Risk::Medium
            } else {
                Risk::Low
            };
            paths_at(level, &paths, cwd)
        }
        "applyPatchApproval" => {
            let Some(changes) = params["fileChanges"].as_object() else {
                return Risk::High;
            };
            let mut level = Risk::Low;
            let mut paths: Vec<&str> = Vec::new();
            for (path, change) in changes {
                paths.push(path);
                let update = change.get("update").unwrap_or(change);
                paths.extend(update["move_path"].as_str());
                paths.extend(update["movePath"].as_str());
                if change["type"] == "delete" || change.get("delete").is_some() {
                    level = Risk::Medium;
                }
            }
            paths_at(level, &paths, cwd)
        }
        _ => Risk::High,
    }
}

fn strings(value: &Value) -> Option<Vec<&str>> {
    value.as_array()?.iter().map(Value::as_str).collect()
}

/// The keys of a tool's arguments that name a file or folder.
const PATH_KEYS: [&str; 14] = [
    "path",
    "paths",
    "file_path",
    "filePath",
    "filepath",
    "file",
    "filename",
    "target_file",
    "targetFile",
    "new_path",
    "newPath",
    "destination",
    "directory",
    "cwd",
];

/// Adds what a tool's arguments name. False when a name is not text.
fn input_paths<'a>(input: &'a Value, paths: &mut Vec<&'a str>) -> bool {
    PATH_KEYS.iter().all(|key| match input.get(key) {
        None | Some(Value::Null) => true,
        Some(Value::String(path)) => {
            paths.push(path);
            true
        }
        Some(list) => match strings(list) {
            Some(list) => {
                paths.extend(list);
                true
            }
            None => false,
        },
    })
}

/// An ACP permission request: `kind` is the tool's kind, `tool` the request's tool call, and
/// `known_input` and `known_display` what was recorded for that call before.
pub fn acp(
    kind: Option<&str>,
    tool: &Value,
    known_input: Option<&str>,
    known_display: Option<&Value>,
    cwd: &Path,
) -> Risk {
    let known: Option<Value> = known_input.and_then(|raw| serde_json::from_str(raw).ok());
    let raw = tool.get("rawInput").or_else(|| tool.get("raw_input"));
    let inputs: Vec<&Value> = raw.into_iter().chain(known.as_ref()).collect();
    let mut paths = Vec::new();
    if !inputs.iter().all(|input| input_paths(input, &mut paths)) {
        return Risk::High;
    }
    for source in [Some(tool), known_display].into_iter().flatten() {
        for key in ["locations", "content"] {
            for row in source[key].as_array().into_iter().flatten() {
                paths.extend(row["path"].as_str());
            }
        }
    }
    let commands: Vec<&Value> = inputs
        .iter()
        .filter_map(|input| input.get("command"))
        .collect();
    match kind {
        // Arguments apart from the command are not read.
        Some("execute") if inputs.iter().any(|input| !input["args"].is_null()) => Risk::High,
        Some("execute") if !commands.is_empty() => {
            let mut dirs = inputs.iter().flat_map(|input| working_dirs(input));
            let dir_of_run = match (dirs.next(), dirs.next()) {
                (None, _) => cwd.to_path_buf(),
                (Some(Some(dir)), None) => cwd.join(dir),
                (Some(Some(dir)), Some(Some(other))) if dir == other => cwd.join(dir),
                _ => return Risk::High,
            };
            let dir = if paths.is_empty() {
                Risk::Medium
            } else {
                paths_at(Risk::Medium, &paths, cwd)
            };
            commands
                .into_iter()
                .map(|value| match value {
                    Value::String(line) => command::line(line, cwd, &dir_of_run),
                    other => match strings(other) {
                        Some(words) => command::argv(&words, cwd, &dir_of_run),
                        None => Risk::High,
                    },
                })
                .fold(dir, Risk::max)
        }
        Some("edit") if commands.is_empty() => paths_at(Risk::Low, &paths, cwd),
        Some("read" | "search" | "delete") if commands.is_empty() => {
            paths_at(Risk::Medium, &paths, cwd)
        }
        _ => Risk::High,
    }
}

/// The folders a tool's arguments say it runs in; `None` for one that is not text.
fn working_dirs(input: &Value) -> impl Iterator<Item = Option<&str>> {
    ["workdir", "working_dir", "working_directory", "cwd"]
        .iter()
        .filter_map(|key| input.get(*key))
        .filter(|value| !value.is_null())
        .map(Value::as_str)
}

/// An OpenCode permission request. `call` is the recorded arguments of the tool call that asks,
/// since the request's patterns leave parts of a command out.
pub fn opencode(permission: &Value, call: Option<&Value>, cwd: &Path) -> Risk {
    let action = permission["permission"]
        .as_str()
        .or_else(|| permission["action"].as_str())
        .unwrap_or("");
    let metadata = &permission["metadata"];
    let patterns = match permission
        .get("patterns")
        .or_else(|| permission.get("resources"))
    {
        None => Vec::new(),
        Some(list) => match strings(list) {
            Some(list) => list,
            None => return Risk::High,
        },
    };
    let mut paths = Vec::new();
    if !input_paths(metadata, &mut paths) {
        return Risk::High;
    }
    match action {
        "bash" => {
            let Some(full) = call
                .and_then(|call| call["command"].as_str())
                .or_else(|| metadata["command"].as_str())
            else {
                return Risk::High;
            };
            let mut dirs = call.into_iter().flat_map(working_dirs);
            let dir = match (dirs.next(), dirs.next()) {
                (None, _) => cwd.to_path_buf(),
                (Some(Some(dir)), None) => cwd.join(dir),
                _ => return Risk::High,
            };
            patterns
                .into_iter()
                .chain(metadata["command"].as_str())
                .fold(command::line(full, cwd, &dir), |risk, line| {
                    risk.max(command::line(line, cwd, &dir))
                })
        }
        "edit" => {
            let mut level = Risk::Low;
            // A patch names every file it touches here, with where a move goes.
            for file in metadata["files"].as_array().into_iter().flatten() {
                let Some(path) = file["filePath"]
                    .as_str()
                    .or_else(|| file["relativePath"].as_str())
                else {
                    return Risk::High;
                };
                paths.push(path);
                paths.extend(file["movePath"].as_str());
                if matches!(file["type"].as_str(), Some("delete" | "move")) {
                    level = Risk::Medium;
                }
            }
            paths.extend(patterns);
            paths_at(level, &paths, cwd)
        }
        "read" | "list" => {
            paths.extend(patterns);
            paths_at(Risk::Medium, &paths, cwd)
        }
        _ => Risk::High,
    }
}

fn money_site(url: &str) -> bool {
    site_category(url).is_some_and(|kind| kind != SiteCategory::Government)
}

/// A browser card of a Mono: payment for a payment, a card or bank field, a bank, broker,
/// wallet or crypto site, a checkout step the gate could not read, and typed credentials not known
/// to be a password or a code (a flow does not say which); high for every other card.
pub fn browser_card(facts: &CardFacts) -> Risk {
    let has = |c: Category| facts.categories.contains(&c);
    let mut urls = std::iter::once(&facts.url).chain(&facts.touched_urls);
    let unread = has(Category::Unclear) || has(Category::BlindPointer);
    let money = has(Category::Payment)
        || matches!(
            facts.field,
            Some(
                FieldKind::CardNumber
                    | FieldKind::CardCvc
                    | FieldKind::CardExpiry
                    | FieldKind::BankAccount
            )
        )
        || (has(Category::CredentialEntry)
            && !matches!(facts.field, Some(FieldKind::Password | FieldKind::Otp)))
        || facts
            .site_kind
            .is_some_and(|kind| kind != SiteCategory::Government)
        || urls.clone().any(|url| money_site(url))
        || (unread && urls.any(|url| is_checkout_path(url)));
    if money {
        Risk::Payment
    } else {
        Risk::High
    }
}

/// A browser gate request of a conversation. Its category is the agent's own choice, so it can
/// only raise the level.
pub fn browser_request(request: &crate::mono::browser::gate::ApprovalRequest) -> Risk {
    if request.category == crate::mono::browser::gate::Category::Payment
        || money_site(&request.url)
        || is_checkout_path(&request.url)
    {
        Risk::Payment
    } else {
        Risk::High
    }
}

#[cfg(test)]
mod tests;
