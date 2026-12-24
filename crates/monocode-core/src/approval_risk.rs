//! How risky an approval is, for the remote devices that show it. It is information only: what
//! a device may answer is decided elsewhere and never from this.
//!
//! The level comes from structured data (the tool's name, its paths, the parsed command), never
//! from text the agent wrote about itself. What can not be judged is [`Risk::High`].
//!
//! * [`Risk::Low`]: editing an ordinary file inside the working directory.
//! * [`Risk::Medium`]: a command on the short list (see the `command` module), reading inside
//!   the working directory, or editing a file that decides what a later command runs.
//! * [`Risk::High`]: agent instructions, hooks, CI, IDE tasks and credentials, anything outside
//!   the working directory, every edit when that is the home folder or a filesystem root, and
//!   every command that is not on the list.
//! * [`Risk::Payment`]: browser payments, banks and wallets. See [`browser_card`].
//!
//! A level describes a request; it is not a reason to approve one without asking. An ordinary
//! source file also runs when the project is built or tested.
//!
//! Paths are resolved as the filesystem is when the request arrives; a link made later, or a
//! shell that moved to another folder in an earlier command, is not seen.

use crate::mono::browser::copy::CardFacts;
use crate::mono::browser::risk::signals::{
    is_checkout_path, site_category, FieldKind, SiteCategory,
};
use crate::mono::browser::risk::Category;
use serde_json::Value;
use std::cell::Cell;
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
    /// As given.
    raw: PathBuf,
    /// Entries that recursive searches may still look through, for one whole request.
    search_budget: Cell<usize>,
    /// The home folder, a filesystem root, or a folder that is itself sensitive: nothing
    /// written here counts as kept inside a project.
    broad: bool,
}

/// Holds credentials. Reading one is high too. `name` is as [`folded`] gives it.
fn secret(name: &str) -> bool {
    if matches!(
        name,
        ".aws"
            | ".credentials.json"
            | ".dev.vars"
            | ".docker"
            | ".envrc"
            | ".git"
            | ".git-credentials"
            | ".gnupg"
            | ".htpasswd"
            | ".pgpass"
            | ".vault-token"
            | ".kube"
            | ".mcp.json"
            | ".netrc"
            | ".npmrc"
            | ".pypirc"
            | ".ssh"
            | ".yarnrc"
            | ".yarnrc.yml"
            | "auth.json"
            | "id_dsa"
            | "id_ecdsa"
            | "id_ed25519"
            | "id_rsa"
            | "kubeconfig"
    ) {
        return true;
    }
    // `.env`, `.env.local`, `prod.env`, but not the examples.
    let env = name
        .strip_prefix(".env")
        .map(|rest| rest.trim_start_matches('.'));
    let env = env.or_else(|| name.strip_suffix(".env"));
    if let Some(rest) = env {
        return !matches!(rest, "example" | "sample" | "template");
    }
    // `secrets.yaml` and `.secrets`, but not `secrets.rs`.
    let (stem, ext) = name
        .trim_start_matches('.')
        .split_once('.')
        .unwrap_or((name.trim_start_matches('.'), ""));
    if matches!(stem, "credentials" | "secrets")
        && matches!(
            ext,
            "" | "conf" | "env" | "ini" | "json" | "toml" | "txt" | "yaml" | "yml"
        )
    {
        return true;
    }
    if name.starts_with("service-account") && name.ends_with(".json") {
        return true;
    }
    [
        ".jks",
        ".kdbx",
        ".key",
        ".keychain",
        ".keystore",
        ".kubeconfig",
        ".p12",
        ".pem",
        ".pfx",
        ".tfstate",
        ".tfvars",
    ]
    .iter()
    .any(|ext| name.ends_with(ext))
        || name.contains(".tfstate.")
}

/// Instructs or permits an agent, or runs by itself: a hook, CI or an IDE task. Writing one is
/// high.
fn control(name: &str) -> bool {
    matches!(
        name,
        ".agent"
            | ".agents"
            | ".aider.conf.yml"
            | ".claude-plugin"
            | ".devin"
            | ".forgejo"
            | ".fx"
            | ".gitea"
            | ".grok"
            | ".hermes"
            | ".omp"
            | ".woodpecker"
            | ".woodpecker.yaml"
            | ".woodpecker.yml"
            | "agent.md"
            | "opencode.jsonc"
            | ".buildkite"
            | ".circleci"
            | ".claude"
            | ".clinerules"
            | ".codex"
            | ".cursor"
            | ".cursorrules"
            | ".devcontainer"
            | ".drone.yml"
            | ".gemini"
            | ".gitattributes"
            | ".gitconfig"
            | ".githooks"
            | ".github"
            | ".gitlab"
            | ".gitlab-ci.yml"
            | ".gitmodules"
            | ".husky"
            | ".idea"
            | ".kiro"
            | ".lefthook"
            | ".opencode"
            | ".pi"
            | ".pnpmfile.cjs"
            | ".pre-commit-config.yaml"
            | ".pre-commit-config.yml"
            | ".travis.yml"
            | ".vscode"
            | ".windsurf"
            | ".windsurfrules"
            | ".yarn"
            | ".zed"
            | ".cargo"
            | "agents.md"
            | "agents.override.md"
            | "appveyor.yml"
            | "azure-pipelines.yml"
            | "bitbucket-pipelines.yml"
            | "bunfig.toml"
            | "claude.local.md"
            | "claude.md"
            | "gemini.md"
            | "jenkinsfile"
            | "opencode.json"
    ) || name.trim_start_matches('.').starts_with("lefthook")
}

/// Decides what a later command runs.
fn run_by_a_command(name: &str) -> bool {
    if matches!(
        name,
        ".babelrc"
            | ".justfile"
            | "deno.jsonc"
            | "nextest.toml"
            | ".mise.toml"
            | ".tool-versions"
            | "bin"
            | "build.gradle"
            | "build.gradle.kts"
            | "build.rs"
            | "bun.lock"
            | "cargo.lock"
            | "cargo.toml"
            | "cmakelists.txt"
            | "composer.json"
            | "conftest.py"
            | "containerfile"
            | "deno.json"
            | "gemfile"
            | "gnumakefile"
            | "go.mod"
            | "justfile"
            | "makefile"
            | "mise.toml"
            | "noxfile.py"
            | "package-lock.json"
            | "package.json"
            | "pnpm-lock.yaml"
            | "pnpm-workspace.yaml"
            | "pom.xml"
            | "pyproject.toml"
            | "rakefile"
            | "rust-toolchain"
            | "rust-toolchain.toml"
            | "scripts"
            | "setup.cfg"
            | "setup.py"
            | "tox.ini"
            | "yarn.lock"
    ) {
        return true;
    }
    let parts: Vec<&str> = name.split('.').collect();
    let config = matches!(
        parts[..],
        [_, .., "config", "cjs" | "cts" | "js" | "mjs" | "mts" | "ts"]
    );
    config
        || name.starts_with(".eslintrc")
        || name.starts_with(".lintstagedrc")
        || name.starts_with(".prettierrc")
        || name.starts_with("dockerfile")
        || name.starts_with("docker-compose")
        || name.starts_with("compose.")
        || name.starts_with("tsconfig")
        || [
            ".bash",
            ".bat",
            ".cmd",
            ".dockerfile",
            ".mk",
            ".ps1",
            ".sh",
            ".zsh",
        ]
        .iter()
        .any(|ext| name.ends_with(ext))
}

/// A network share: looking it up contacts its server, before anyone has approved anything.
fn network(path: &str) -> bool {
    let mut start = path.chars();
    matches!(start.next(), Some('/' | '\\')) && matches!(start.next(), Some('/' | '\\'))
}

/// A file name as a case-blind filesystem reads it. Windows ignores trailing dots and spaces.
fn folded(name: &str) -> String {
    name.trim_end_matches([' ', '.'])
        .to_uppercase()
        .to_lowercase()
}

/// The names along a path, with either separator.
fn names(path: &str) -> Vec<String> {
    path.split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .map(folded)
        .collect()
}

fn holds_secret(path: &str) -> bool {
    let names = names(path);
    names.iter().any(|name| secret(name))
        || names
            .windows(2)
            .any(|pair| pair[0] == "gh" && pair[1] == "hosts.yml")
}

/// What the names of a path alone make a write to it.
fn name_level(path: &str) -> Risk {
    let names = names(path);
    // Git hooks kept in a `hooks` folder, and not the hooks of a web app.
    let git_hook = names.windows(2).any(|pair| {
        pair[0] == "hooks"
            && matches!(
                pair[1].as_str(),
                "applypatch-msg"
                    | "commit-msg"
                    | "fsmonitor-watchman"
                    | "post-applypatch"
                    | "post-index-change"
                    | "pre-auto-gc"
                    | "push-to-checkout"
                    | "sendemail-validate"
                    | "post-commit"
                    | "post-rewrite"
                    | "pre-applypatch"
                    | "pre-merge-commit"
                    | "reference-transaction"
                    | "post-checkout"
                    | "post-merge"
                    | "pre-commit"
                    | "pre-push"
                    | "pre-rebase"
                    | "prepare-commit-msg"
            )
    });
    if git_hook || holds_secret(path) || names.iter().any(|name| control(name)) {
        Risk::High
    } else if names.iter().any(|name| run_by_a_command(name)) {
        Risk::Medium
    } else {
        Risk::Low
    }
}

impl Scope {
    fn new(cwd: &Path) -> Option<Self> {
        let root = cwd.canonicalize().ok()?;
        let home = crate::project_add::home_dir().and_then(|home| home.canonicalize().ok());
        // Inside a sensitive folder, other than a worktree an agent app keeps in one.
        let parts = names(&root.to_string_lossy());
        let sensitive = parts.iter().enumerate().any(|(at, name)| {
            (secret(name) || control(name))
                && parts.get(at + 1).is_none_or(|next| next != "worktrees")
        });
        let broad = root.parent().is_none()
            || home.is_some_and(|home| home.starts_with(&root))
            || sensitive;
        let raw = cwd.to_path_buf();
        let search_budget = Cell::new(5_000);
        Some(Self {
            root,
            raw,
            search_budget,
            broad,
        })
    }

    /// Where `text` leads from `base`, following links and `..` as the filesystem does. `None`
    /// when it is empty, outside the working directory, or passes outside it on the way.
    fn resolve(&self, base: &Path, text: &str) -> Option<PathBuf> {
        if text.is_empty() || text.len() > 4096 || text.contains('\0') || text.starts_with('~') {
            return None;
        }
        if network(text) {
            return None;
        }
        // A separator on Windows only, so `..` behind one is not walked here.
        if text.contains('\\') && text.split(['/', '\\']).any(|part| part == "..") {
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
        for part in path.components() {
            match part {
                Component::Prefix(_) | Component::RootDir | Component::CurDir => continue,
                Component::ParentDir => {
                    if !current.pop() {
                        return None;
                    }
                }
                Component::Normal(name) => {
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

    /// The path below the working directory, links followed.
    fn below(&self, target: &Path) -> Option<String> {
        let rest = target.strip_prefix(&self.root).ok()?;
        Some(rest.to_string_lossy().into_owned())
    }

    /// `text` without the working directory in front, so that the folders the project is in
    /// do not count against it.
    fn asked(&self, text: &str) -> String {
        let rest = [&self.raw, &self.root]
            .iter()
            .find_map(|root| Path::new(text).strip_prefix(root).ok());
        match rest {
            Some(rest) => self.with_folder(&rest.to_string_lossy()),
            None => text.into(),
        }
    }

    /// A path below the root, with the root's own name in front where a rule depends on it, as
    /// for `gh/hosts.yml` or `hooks/pre-commit`.
    fn with_folder(&self, below: &str) -> String {
        match self.root.file_name().and_then(|name| name.to_str()) {
            Some(folder)
                if matches!(folded(folder).as_str(), "bin" | "gh" | "hooks" | "scripts") =>
            {
                format!("{folder}/{below}")
            }
            _ => below.into(),
        }
    }

    /// Where `text` leads, when it may be read: inside, and no credential.
    fn readable(&self, base: &Path, text: &str) -> Option<PathBuf> {
        let target = self.resolve(base, text)?;
        let in_credentials = names(&self.root.to_string_lossy())
            .iter()
            .any(|name| secret(name));
        (!in_credentials
            && !holds_secret(&self.asked(text))
            && !holds_secret(&self.with_folder(&self.below(&target)?)))
        .then_some(target)
    }

    /// What writing `text` is, by the name asked for and by where it leads.
    fn write_level(&self, base: &Path, text: &str) -> Risk {
        let Some(target) = self.resolve(base, text) else {
            return Risk::High;
        };
        // The folder itself, and on Windows a `name:stream` that writes `name`.
        let stream = Path::new(text)
            .components()
            .any(|part| matches!(part, Component::Normal(n) if n.to_string_lossy().contains(':')));
        match self.below(&target) {
            Some(below) if !self.broad && !stream && !below.is_empty() => {
                name_level(&self.asked(text)).max(name_level(&self.with_folder(&below)))
            }
            _ => Risk::High,
        }
    }
}

/// Medium when there is at least one path and all may be read, else high.
fn reads(paths: &[&str], cwd: &Path) -> Risk {
    match Scope::new(cwd) {
        Some(scope)
            if !paths.is_empty()
                && paths
                    .iter()
                    .all(|path| scope.readable(&scope.root, path).is_some()) =>
        {
            Risk::Medium
        }
        _ => Risk::High,
    }
}

/// The highest level of writing any of `paths`, and at least `least`; high for none.
fn writes(least: Risk, paths: &[&str], cwd: &Path) -> Risk {
    match Scope::new(cwd) {
        Some(scope) if !paths.is_empty() => paths
            .iter()
            .map(|path| scope.write_level(&scope.root, path))
            .fold(least, Risk::max),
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
    if !reached.is_empty() && reads(&reached, cwd) == Risk::High {
        return Risk::High;
    }
    let edit = |key| text(key).map_or(Risk::High, |path| writes(Risk::Low, &[path], cwd));
    let read = |key| text(key).map_or(Risk::High, |path| reads(&[path], cwd));
    match tool {
        "Edit" | "Write" | "MultiEdit" => edit("file_path"),
        "NotebookEdit" => edit("notebook_path"),
        "Read" => read("file_path"),
        "LS" => read("path"),
        "Glob" | "Grep" => {
            let risky = if tool == "Glob" {
                text("pattern").is_some_and(risky_pattern)
            } else {
                text("glob").is_some_and(risky_filter)
            };
            if risky {
                Risk::High
            } else {
                reads(&[text("path").unwrap_or(".")], cwd)
            }
        }
        "Bash" if input["dangerouslyDisableSandbox"] != true => {
            text("command").map_or(Risk::High, |line| command(line, cwd))
        }
        _ => Risk::High,
    }
}

/// A search pattern that can reach outside the folder or a credential. `.e*` matches `.env`.
fn risky_pattern(pattern: &str) -> bool {
    pattern.starts_with(['/', '~'])
        || pattern.contains("..")
        || pattern.contains('{')
        || holds_secret(pattern)
        || pattern
            .split(['/', '\\'])
            .any(|part| part.starts_with(['.', '?', '[']) && part.contains(['*', '?', '[']))
}

/// Extensions of source files, none of which a credential file commonly has.
const SOURCE: [&str; 26] = [
    "c", "cc", "cjs", "cpp", "cs", "css", "go", "h", "hpp", "html", "java", "js", "jsx", "kt",
    "md", "mjs", "php", "py", "rb", "rs", "scss", "svelte", "swift", "ts", "tsx", "vue",
];

/// A filter on the files a search reads. Past a plain name, only `*.ext` of a source file is
/// taken; a space or comma may make it several filters, and a backslash escapes.
fn risky_filter(filter: &str) -> bool {
    let name = filter.rsplit(['/', '\\']).next().unwrap_or(filter);
    let by_extension = name
        .strip_prefix("*.")
        .is_some_and(|ext| SOURCE.contains(&ext));
    risky_pattern(filter)
        || filter.contains(|c: char| c.is_whitespace() || matches!(c, ',' | '\\'))
        || (name.contains(['*', '?', '[']) && !by_extension)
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
            writes(level, &paths, cwd)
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
            writes(level, &paths, cwd)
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
                reads(&paths, cwd)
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
        Some("edit") if commands.is_empty() => writes(Risk::Low, &paths, cwd),
        // Removing a folder is `rm -r`.
        Some("delete") if commands.is_empty() => {
            let folder = Scope::new(cwd).is_some_and(|scope| {
                paths.iter().any(|path| {
                    scope
                        .resolve(&scope.root, path)
                        .is_some_and(|path| path.is_dir())
                })
            });
            if folder {
                Risk::High
            } else {
                writes(Risk::Medium, &paths, cwd)
            }
        }
        Some("read" | "search") if commands.is_empty() => {
            let filtered = inputs.iter().any(|input| {
                ["glob", "include"]
                    .iter()
                    .filter_map(|key| input.get(*key))
                    .any(|filter| filter.as_str().is_none_or(risky_filter))
            });
            if filtered {
                Risk::High
            } else {
                reads(&paths, cwd)
            }
        }
        _ => Risk::High,
    }
}

/// The folders a tool's arguments say it runs in; `None` for one that is not text.
fn working_dirs(input: &Value) -> impl Iterator<Item = Option<&str>> {
    [
        "workdir",
        "working_dir",
        "working_directory",
        "workingDirectory",
        "cwd",
        "dir",
        "dir_path",
        "directory",
    ]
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
            writes(level, &paths, cwd)
        }
        "read" | "list" => {
            paths.extend(patterns);
            reads(&paths, cwd)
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
