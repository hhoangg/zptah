//! Skill discovery ported from the retired Tauri backend. No UI or transport dependencies.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::scm::shell::dirs_home;
fn expand_home(path: &str) -> PathBuf {
    crate::scm::expand_home(Path::new(path))
}

const MAX_SKILLS: usize = 5_000;
const MAX_FRONTMATTER_BYTES: usize = 16 * 1024;

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredSkill {
    pub name: String,
    pub description: String,
    pub path: String,
    pub scope: String,
    pub source: String,
}

struct DisabledFilter {
    normalized: HashSet<String>,
    canonical: HashSet<PathBuf>,
}

impl DisabledFilter {
    fn new(paths: Option<&[String]>) -> Option<Self> {
        let paths = paths?;
        if paths.is_empty() {
            return None;
        }
        let normalized = paths
            .iter()
            .map(|p| normalize_path_for_compare(p))
            .collect();
        let canonical = paths
            .iter()
            .filter_map(|p| std::fs::canonicalize(expand_home(p)).ok())
            .collect();
        Some(Self {
            normalized,
            canonical,
        })
    }

    fn is_disabled(&self, path: &str) -> bool {
        let normalized = normalize_path_for_compare(path);
        if self.normalized.contains(&normalized) {
            return true;
        }
        if !self.canonical.is_empty() {
            if let Ok(canon) = std::fs::canonicalize(path) {
                if self.canonical.contains(&canon) {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(windows)]
fn normalize_path_for_compare(path: &str) -> String {
    let mut s = path.replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("//?/") {
        s = stripped.to_string();
    }
    while s.contains("//") {
        s = s.replace("//", "/");
    }
    s.to_lowercase()
}

#[cfg(not(windows))]
fn normalize_path_for_compare(path: &str) -> String {
    path.to_string()
}

static DISABLED_PATHS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// The skill files switched off in Settings, kept here so a send (which runs away from the UI
/// thread) hides them as well. The app refreshes it whenever preferences change.
pub fn set_disabled_paths(paths: &[String]) {
    if let Ok(mut current) = DISABLED_PATHS.write() {
        current.clear();
        current.extend_from_slice(paths);
    }
}

/// The paths last given to [`set_disabled_paths`].
pub fn disabled_paths() -> Vec<String> {
    DISABLED_PATHS
        .read()
        .map(|paths| paths.clone())
        .unwrap_or_default()
}

/// Skills visible for the open project: `.agents/skills` first, then native
/// harness folders. Same name: earlier roots win.
/// Excludes disabled paths before deduplication so lower-priority enabled
/// same-name files can fall through.
pub fn list_skills(
    cwd: String,
    disabled_paths: Option<Vec<String>>,
) -> Result<Vec<DiscoveredSkill>, String> {
    list_skills_for(cwd, disabled_paths, None)
}

/// Same as [`list_skills`] for one Claude account: its skills folder, plugin registry and
/// `enabledPlugins` come from the account's config dir (see [`crate::accounts::claude_home`]).
/// `None` is the CLI login (`CLAUDE_CONFIG_DIR`, else `~/.claude`). An account whose directory
/// cannot be resolved lists no Claude user skills or plugins rather than another account's.
pub fn list_skills_for(
    cwd: String,
    disabled_paths: Option<Vec<String>>,
    account: Option<&crate::accounts::Profile>,
) -> Result<Vec<DiscoveredSkill>, String> {
    let project = expand_home(&cwd);
    let home = dirs_home().map(PathBuf::from);
    let claude_home = account_claude_home(account);
    let mut skills = list_skills_in(
        &project,
        home.as_deref(),
        claude_home.as_deref(),
        disabled_paths.as_deref(),
    );
    let disabled = DisabledFilter::new(disabled_paths.as_deref());
    let codex_home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(".codex")));
    if let Some(codex_home) = codex_home {
        let mut seen: HashSet<_> = skills.iter().map(|s| s.name.clone()).collect();
        for root in [codex_home.join("skills"), codex_home.join("skills/.system")] {
            for skill in scan_root(&root, "user", "codex") {
                if skills.len() >= MAX_SKILLS {
                    break;
                }
                if !disabled
                    .as_ref()
                    .is_some_and(|f| f.is_disabled(&skill.path))
                    && seen.insert(skill.name.clone())
                {
                    skills.push(skill);
                }
            }
        }
        skills.sort_by(|a, b| a.name.cmp(&b.name));
    }
    Ok(skills)
}

fn account_claude_home(account: Option<&crate::accounts::Profile>) -> Option<PathBuf> {
    match account {
        Some(profile) => crate::accounts::claude_home(profile),
        None => crate::accounts::claude_home(&crate::accounts::Profile::default()),
    }
}

/// The files and folders whose change alters [`list_skills_for`] for this project and account:
/// the skill and command folders, the plugin registry and the settings that enable plugins.
/// Some may not exist yet; a watcher on them also sees them appear.
pub fn watch_targets(cwd: &str, account: Option<&crate::accounts::Profile>) -> Vec<PathBuf> {
    watch_targets_in(
        &expand_home(cwd),
        dirs_home().map(PathBuf::from).as_deref(),
        account_claude_home(account).as_deref(),
    )
}

fn watch_targets_in(
    project: &Path,
    home: Option<&Path>,
    claude_home: Option<&Path>,
) -> Vec<PathBuf> {
    let mut targets: Vec<PathBuf> = [
        ".agents/skills",
        ".claude/skills",
        ".claude/commands",
        ".claude/settings.json",
        ".claude/settings.local.json",
    ]
    .iter()
    .map(|path| project.join(path))
    .collect();
    if let Some(home) = home {
        targets.push(home.join(".agents/skills"));
    }
    if let Some(claude_home) = claude_home {
        targets.extend(
            [
                "skills",
                "commands",
                "settings.json",
                "plugins/installed_plugins.json",
            ]
            .iter()
            .map(|path| claude_home.join(path)),
        );
    }
    targets
}

#[cfg(test)]
pub(crate) fn list_skills_from(
    project: &Path,
    home: Option<&Path>,
    disabled_paths: Option<&[String]>,
) -> Vec<DiscoveredSkill> {
    let claude_home = home.map(|home| home.join(".claude"));
    list_skills_in(project, home, claude_home.as_deref(), disabled_paths)
}

pub(crate) fn list_skills_in(
    project: &Path,
    home: Option<&Path>,
    claude_home: Option<&Path>,
    disabled_paths: Option<&[String]>,
) -> Vec<DiscoveredSkill> {
    let disabled_filter = DisabledFilter::new(disabled_paths);
    let mut by_name: HashMap<String, DiscoveredSkill> = HashMap::new();
    let mut seen_roots: HashSet<PathBuf> = HashSet::new();

    let mut add_root = |root: PathBuf, scope: &str, source: &str| {
        if by_name.len() >= MAX_SKILLS {
            return;
        }
        let key = std::fs::canonicalize(&root).unwrap_or(root.clone());
        if !seen_roots.insert(key) {
            return;
        }
        for skill in scan_root(&root, scope, source) {
            if disabled_filter
                .as_ref()
                .is_some_and(|f| f.is_disabled(&skill.path))
            {
                continue;
            }
            if by_name.len() >= MAX_SKILLS {
                break;
            }
            by_name.entry(skill.name.clone()).or_insert(skill);
        }
    };

    // Highest priority first so later roots cannot replace a name.
    add_root(project.join(".agents/skills"), "project", "agents");
    if let Some(home) = home {
        add_root(home.join(".agents/skills"), "user", "agents");
    }

    add_root(project.join(".claude/skills"), "project", "claude");
    if let Some(claude_home) = claude_home {
        add_root(claude_home.join("skills"), "user", "claude");
    }
    for (dir, source) in [
        (".cursor/skills", "cursor"),
        (".codex/skills", "codex"),
        (".opencode/skills", "opencode"),
        (".pi/skills", "pi"),
        (".omp/skills", "omp"),
        (".fx/skills", "fx"),
        (".grok/skills", "grok"),
        (".hermes/skills", "hermes"),
    ] {
        add_root(project.join(dir), "project", source);
        if let Some(home) = home {
            add_root(home.join(dir), "user", source);
        }
    }
    if let Some(home) = home {
        add_root(home.join(".pi/agent/skills"), "user", "pi");
        add_root(home.join(".omp/agent/skills"), "user", "omp");
        // New-provider roots come after every pre-existing root so an
        // identically named skill can never shadow an established provider.
        let root = home.join(".gemini/antigravity/skills");
        if root.is_dir() {
            add_root(root, "user", "antigravity");
        }
        add_root(home.join(".config/devin/skills"), "user", "devin");
        // Windows keeps Devin's user config under %APPDATA% instead.
        #[cfg(windows)]
        add_root(
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData/Roaming"))
                .join("devin/skills"),
            "user",
            "devin",
        );
        add_root(project.join(".devin/skills"), "project", "devin");
    }
    // Slash commands are plain markdown files, so the `/` menu lists them before Claude's
    // first turn has reported them, and for harnesses that never report any.
    add_markdown_root(
        &mut by_name,
        project.join(".claude/commands"),
        ("project", COMMAND_SOURCE),
        None,
        disabled_filter.as_ref(),
    );
    if let Some(claude_home) = claude_home {
        add_markdown_root(
            &mut by_name,
            claude_home.join("commands"),
            ("user", COMMAND_SOURCE),
            None,
            disabled_filter.as_ref(),
        );
    }
    if let Some(claude_home) = claude_home {
        let home = home.unwrap_or(claude_home);
        let mut plugins = claude_plugins(claude_home, home, project);
        plugins.sort_by_key(|plugin| plugin.scope != "project");
        for ClaudePlugin {
            name: namespace,
            scope,
            install_path: install,
        } in plugins
        {
            add_namespaced_root(
                &mut by_name,
                install.join("skills"),
                scope,
                "claude",
                &namespace,
                disabled_filter.as_ref(),
            );
            // A plugin's `agents/` are subagent prompts, not slash commands (Claude has no
            // `/plugin:agent`), so they are not listed in the `/` menu.
            add_markdown_root(
                &mut by_name,
                install.join("commands"),
                (scope, COMMAND_SOURCE),
                Some(&namespace),
                disabled_filter.as_ref(),
            );
        }
    }

    let mut out: Vec<DiscoveredSkill> = by_name.into_values().collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn add_namespaced_root(
    by_name: &mut HashMap<String, DiscoveredSkill>,
    root: PathBuf,
    scope: &str,
    source: &str,
    namespace: &str,
    disabled_filter: Option<&DisabledFilter>,
) {
    if by_name.len() >= MAX_SKILLS {
        return;
    }
    for mut skill in scan_root(&root, scope, source) {
        if disabled_filter.is_some_and(|f| f.is_disabled(&skill.path)) {
            continue;
        }
        if by_name.len() >= MAX_SKILLS {
            break;
        }
        skill.name = format!("{namespace}:{}", skill.name);
        by_name.entry(skill.name.clone()).or_insert(skill);
    }
}

/// `source` of a skill entry that is a Claude slash command file.
pub const COMMAND_SOURCE: &str = "claude-command";

/// Whether a session of `provider` can use `skill` from its `/` menu. zptah expands a skill for
/// any harness, but a Claude command file ([`COMMAND_SOURCE`]) is sent as typed and only Claude
/// Code runs it: anywhere else it would send `/name` to a CLI that does not know it.
pub fn usable_by(skill: &DiscoveredSkill, provider: crate::provider::Kind) -> bool {
    skill.source != COMMAND_SOURCE || provider == crate::provider::Kind::Claude
}

/// Folders nested deeper than this under a commands folder are not read.
const MAX_MARKDOWN_DEPTH: usize = 3;

/// Lists the `*.md` files of a commands folder. A file in a subfolder is named
/// `folder:file`, as Claude does; `namespace` (a plugin's name) goes in front of all of them.
fn add_markdown_root(
    by_name: &mut HashMap<String, DiscoveredSkill>,
    root: PathBuf,
    (scope, source): (&str, &str),
    namespace: Option<&str>,
    disabled_filter: Option<&DisabledFilter>,
) {
    let mut found = Vec::new();
    scan_markdown_dir(&root, "", 0, scope, source, &mut found);
    found.sort_by(|a, b| a.name.cmp(&b.name));
    for mut entry in found {
        if disabled_filter.is_some_and(|f| f.is_disabled(&entry.path)) {
            continue;
        }
        if by_name.len() >= MAX_SKILLS {
            break;
        }
        if let Some(namespace) = namespace {
            entry.name = format!("{namespace}:{}", entry.name);
        }
        by_name.entry(entry.name.clone()).or_insert(entry);
    }
}

fn scan_markdown_dir(
    dir: &Path,
    prefix: &str,
    depth: usize,
    scope: &str,
    source: &str,
    out: &mut Vec<DiscoveredSkill>,
) {
    let Ok(reader) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in reader.flatten() {
        if out.len() >= MAX_SKILLS {
            return;
        }
        let path = ent.path();
        let Some(file) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if file.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if depth + 1 < MAX_MARKDOWN_DEPTH {
                scan_markdown_dir(
                    &path,
                    &format!("{prefix}{file}:"),
                    depth + 1,
                    scope,
                    source,
                    out,
                );
            }
            continue;
        }
        let Some(stem) = file.strip_suffix(".md") else {
            continue;
        };
        if stem.is_empty()
            || !stem
                .chars()
                .all(|c| c.is_alphanumeric() || "-_.".contains(c))
        {
            continue;
        }
        let Some(text) = read_prefix(&path, MAX_FRONTMATTER_BYTES)
            .ok()
            .and_then(utf8_prefix)
        else {
            continue;
        };
        // A command or agent is named by its file, not by a `name:` line.
        let (_, mut description) = parse_frontmatter(&text, stem);
        if description.is_empty() {
            description = first_body_line(&text);
        }
        out.push(DiscoveredSkill {
            name: format!("{prefix}{stem}"),
            description,
            path: crate::scm::path_to_js(&path),
            scope: scope.to_string(),
            source: source.to_string(),
        });
    }
}

/// What Claude shows for a command with no `description:`: the first line of its text.
fn first_body_line(text: &str) -> String {
    let trimmed = text.trim_start_matches('\u{feff}');
    let body = match trimmed.strip_prefix("---") {
        Some(rest) => rest.find("\n---").map_or("", |end| &rest[end + 4..]),
        None => trimmed,
    };
    body.lines()
        .map(|line| line.trim().trim_start_matches('#').trim())
        .find(|line| !line.is_empty() && *line != "---")
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect()
}

/// A Claude Code plugin that is installed and enabled for a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaudePlugin {
    /// The plugin name, the part of its id before `@marketplace`.
    pub name: String,
    /// "user", or "project" for a plugin installed for this project only.
    pub scope: &'static str,
    pub install_path: PathBuf,
}

/// The plugins enabled for `project` in the Claude config dir `config_dir` (`~/.claude` for the
/// default account, the account's own dir otherwise): `<config_dir>/plugins/installed_plugins.json`
/// filtered by `enabledPlugins` from managed, project local, project and `<config_dir>/settings.json`
/// settings, in that order. A plugin no setting names counts as enabled, as Claude Code does.
pub fn claude_plugins(config_dir: &Path, home: &Path, project: &Path) -> Vec<ClaudePlugin> {
    let registry = config_dir.join("plugins/installed_plugins.json");
    let Ok(raw) = std::fs::read_to_string(registry) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return Vec::new();
    };
    let Some(plugins) = value.get("plugins").and_then(|value| value.as_object()) else {
        return Vec::new();
    };

    let mut found = Vec::new();
    for (plugin_id, installed) in plugins {
        if !claude_plugin_enabled_in(config_dir, project, plugin_id) {
            continue;
        }
        let namespace = plugin_id
            .rsplit_once('@')
            .map(|(name, _)| name)
            .unwrap_or(plugin_id);
        if !is_valid_skill_name(namespace) {
            continue;
        }
        let entries: Vec<&serde_json::Value> = match installed.as_array() {
            Some(entries) => entries.iter().collect(),
            None if installed.is_object() => vec![installed],
            None => continue,
        };
        for entry in entries {
            let Some(install_path) = entry.get("installPath").and_then(|value| value.as_str())
            else {
                continue;
            };
            let scope = match entry.get("scope").and_then(|value| value.as_str()) {
                Some("project" | "local") => {
                    let Some(project_path) =
                        entry.get("projectPath").and_then(|value| value.as_str())
                    else {
                        continue;
                    };
                    if !path_is_within(project, &resolve_home_path(project_path, home)) {
                        continue;
                    }
                    "project"
                }
                Some("user") | None => "user",
                Some(_) => continue,
            };
            found.push(ClaudePlugin {
                name: namespace.to_string(),
                scope,
                install_path: resolve_home_path(install_path, home),
            });
        }
    }
    found
}

fn resolve_home_path(raw: &str, home: &Path) -> PathBuf {
    if raw == "~" {
        return home.to_path_buf();
    }
    if let Some(rest) = raw.strip_prefix("~/") {
        return home.join(rest);
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        path
    } else {
        home.join(path)
    }
}

fn claude_plugin_enabled_in(config_dir: &Path, project: &Path, plugin_id: &str) -> bool {
    if let Some(enabled) = managed_plugin_setting(plugin_id) {
        return enabled;
    }
    let project_root = claude_settings_project_root(project);
    for settings in [
        project_root.join(".claude/settings.local.json"),
        project_root.join(".claude/settings.json"),
        config_dir.join("settings.json"),
    ] {
        if let Some(enabled) = plugin_setting(&settings, plugin_id) {
            return enabled;
        }
    }
    true
}

pub(crate) fn claude_settings_project_root(project: &Path) -> PathBuf {
    for candidate in project.ancestors() {
        let claude = candidate.join(".claude");
        if claude.join("settings.local.json").is_file() || claude.join("settings.json").is_file() {
            return candidate.to_path_buf();
        }
    }
    project.to_path_buf()
}

fn plugin_setting(path: &Path, plugin_id: &str) -> Option<bool> {
    let raw = std::fs::read_to_string(path).ok()?;
    let value = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    value.get("enabledPlugins")?.get(plugin_id)?.as_bool()
}

fn managed_plugin_setting(plugin_id: &str) -> Option<bool> {
    let root = managed_settings_root()?;
    managed_plugin_setting_from_root(&root, plugin_id)
}

fn managed_plugin_setting_from_root(root: &Path, plugin_id: &str) -> Option<bool> {
    let mut value = plugin_setting(&root.join("managed-settings.json"), plugin_id);
    let dir = root.join("managed-settings.d");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().and_then(|ext| ext.to_str()) == Some("json")
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| !name.starts_with('.'))
        })
        .collect();
    files.sort();
    for file in files {
        if let Some(enabled) = plugin_setting(&file, plugin_id) {
            value = Some(enabled);
        }
    }
    value
}

pub(crate) fn managed_settings_root() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        return Some(PathBuf::from("/Library/Application Support/ClaudeCode"));
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        return Some(PathBuf::from("/etc/claude-code"));
    }
    #[cfg(target_os = "windows")]
    {
        return Some(PathBuf::from(r"C:\Program Files\ClaudeCode"));
    }
    #[allow(unreachable_code)]
    None
}

fn path_is_within(path: &Path, root: &Path) -> bool {
    let Ok(path) = std::fs::canonicalize(path) else {
        return false;
    };
    let Ok(root) = std::fs::canonicalize(root) else {
        return false;
    };
    path == root || path.starts_with(root)
}

fn scan_root(root: &Path, scope: &str, source: &str) -> Vec<DiscoveredSkill> {
    let Ok(reader) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for ent in reader.flatten() {
        let dir = ent.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(folder) = dir.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if folder.starts_with('.') || folder == "skills-cursor" {
            continue;
        }
        let skill_md = skill_md_path(&dir);
        let Some(skill_md) = skill_md else { continue };
        let Ok(bytes) = read_prefix(&skill_md, MAX_FRONTMATTER_BYTES) else {
            continue;
        };
        let Some(text) = utf8_prefix(bytes) else {
            continue;
        };
        let fallback = slug_name(folder);
        if fallback.is_empty() {
            continue;
        }
        let (name, description) = parse_frontmatter(&text, &fallback);
        if name.is_empty() {
            continue;
        }
        out.push(DiscoveredSkill {
            name,
            description,
            path: crate::scm::path_to_js(&skill_md),
            scope: scope.to_string(),
            source: source.to_string(),
        });
    }
    out
}

fn skill_md_path(dir: &Path) -> Option<PathBuf> {
    let upper = dir.join("SKILL.md");
    if upper.is_file() {
        return Some(upper);
    }
    let lower = dir.join("skill.md");
    if lower.is_file() {
        return Some(lower);
    }
    None
}

fn read_prefix(path: &Path, max: usize) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::with_capacity(max.min(4096));
    file.take(max as u64).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Decodes the bytes from `read_prefix`, which can stop in the middle of a
/// multi-byte character. Removes an incomplete character at the end.
/// Rejects other invalid UTF-8.
fn utf8_prefix(bytes: Vec<u8>) -> Option<String> {
    match String::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(err) if err.utf8_error().error_len().is_none() => {
            let valid = err.utf8_error().valid_up_to();
            let mut bytes = err.into_bytes();
            bytes.truncate(valid);
            String::from_utf8(bytes).ok()
        }
        Err(_) => None,
    }
}

fn parse_frontmatter(text: &str, fallback: &str) -> (String, String) {
    let trimmed = text.trim_start_matches('\u{feff}');
    let Some(rest) = trimmed.strip_prefix("---") else {
        return (fallback.to_string(), String::new());
    };
    let rest = rest.strip_prefix('\r').unwrap_or(rest);
    let rest = rest.strip_prefix('\n').unwrap_or(rest);
    let end = rest
        .find("\n---")
        .or_else(|| rest.find("\r\n---"))
        .unwrap_or(rest.len());
    let yaml = &rest[..end];

    let mut name: Option<String> = None;
    let mut description = String::new();
    let mut in_desc = false;
    let mut fold_desc = false;

    for raw in yaml.lines() {
        if in_desc {
            if is_yaml_indent(raw) {
                let piece = raw.trim();
                if piece.is_empty() {
                    continue;
                }
                if !description.is_empty() {
                    description.push(if fold_desc { ' ' } else { '\n' });
                }
                description.push_str(piece);
                continue;
            }
            in_desc = false;
        }

        let line = raw.trim_end();
        if let Some(value) = yaml_value(line, "name") {
            name = Some(unquote(&value));
        } else if let Some(value) = yaml_value(line, "description") {
            let value = value.trim();
            if is_folded_scalar(value) {
                in_desc = true;
                fold_desc = value.starts_with('>');
                description.clear();
            } else {
                description = unquote(value);
            }
        }
    }

    let folder = fallback.to_string();
    let name = name.filter(|n| is_valid_skill_name(n)).unwrap_or(folder);
    (name, description.trim().to_string())
}

fn yaml_value(line: &str, key: &str) -> Option<String> {
    let line = line.trim_start();
    let prefix = format!("{key}:");
    line.strip_prefix(&prefix)
        .map(|rest| rest.trim().to_string())
}

fn is_folded_scalar(value: &str) -> bool {
    value.starts_with('>') || value.starts_with('|')
}

fn is_yaml_indent(line: &str) -> bool {
    line.starts_with(' ') || line.starts_with('\t')
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    let bytes = value.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return value[1..value.len() - 1].to_string();
        }
    }
    value.to_string()
}

pub fn is_valid_skill_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 64 {
        return false;
    }
    let mut prev_dash = true;
    for (i, ch) in name.chars().enumerate() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            prev_dash = false;
            continue;
        }
        if ch == '-' && i > 0 && !prev_dash {
            prev_dash = true;
            continue;
        }
        return false;
    }
    !prev_dash
}

pub fn slug_name(raw: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !out.is_empty() && !dash {
            out.push('-');
            dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > 64 {
        out.truncate(64);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

/// Create the same starter SKILL.md as React. Existing skills are never overwritten.
pub fn create_blank(cwd: &str, raw: &str, personal: bool) -> Result<PathBuf, String> {
    let name = slug_name(raw)
        .chars()
        .take(64)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned();
    if !is_valid_skill_name(&name) {
        return Err("Use a lowercase name with letters, numbers, and hyphens.".into());
    }
    let root = if personal || cwd.is_empty() || cwd == "~" {
        PathBuf::from(dirs_home().ok_or("Home directory not found")?)
    } else {
        expand_home(cwd)
    };
    let folder = root.join(".agents/skills").join(&name);
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let path = folder.join("SKILL.md");
    let title = name
        .split('-')
        .map(|s| {
            let mut chars = s.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ");
    let body = format!("---\nname: {name}\ndescription: {title}. Use when the user asks to {}.\n---\n\n# {title}\n\n## Instructions\n\n",name.replace('-'," "));
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("Could not create skill: {e}"))?;
    file.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    #[test]
    fn starter_skills_validate_and_never_replace_existing_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = super::create_blank(dir.path().to_str().unwrap(), "My Skill", false).unwrap();
        assert!(path.ends_with(".agents/skills/my-skill/SKILL.md"));
        let before = std::fs::read_to_string(&path).unwrap();
        assert!(before.contains("description: My Skill. Use when the user asks to my skill."));
        assert!(super::create_blank(dir.path().to_str().unwrap(), "my-skill", false).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        assert!(super::create_blank(dir.path().to_str().unwrap(), "!!!", false).is_err());
    }

    use super::*;
    use std::io::ErrorKind;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct Tmp(PathBuf);
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn tmp(label: &str) -> Tmp {
        loop {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "monocode-skills-{label}-{}-{stamp}-{seq}",
                std::process::id()
            ));
            match std::fs::create_dir(&dir) {
                Ok(()) => return Tmp(dir),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("{}", error),
            }
        }
    }

    fn write_skill(root: &Path, folder: &str, body: &str) {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), body).unwrap();
    }

    fn write_plugin_setting(root: &Path, file: &str, plugin_id: &str, enabled: bool) {
        let dir = root.join(".claude");
        std::fs::create_dir_all(&dir).unwrap();
        let settings = serde_json::json!({
            "enabledPlugins": { plugin_id: enabled }
        });
        std::fs::write(dir.join(file), serde_json::to_vec(&settings).unwrap()).unwrap();
    }

    #[test]
    fn parse_frontmatter_reads_name_and_folded_description() {
        let (name, desc) = parse_frontmatter(
            "---\nname: review-pr\ndescription: >\n  Review pull requests.\n  Use when asked to review.\n---\n\n# hi\n",
            "fallback",
        );
        assert_eq!(name, "review-pr");
        assert_eq!(desc, "Review pull requests. Use when asked to review.");
    }

    #[test]
    fn parse_frontmatter_falls_back_to_folder_name() {
        let (name, desc) = parse_frontmatter("# no yaml\n", "create-skill");
        assert_eq!(name, "create-skill");
        assert_eq!(desc, "");
    }

    #[test]
    fn utf8_prefix_drops_only_a_cut_character() {
        // 2-byte, 3-byte and 4-byte characters, with each possible cut.
        for text in ["abж", "ab€", "ab😀"] {
            let bytes = text.as_bytes();
            let last = text.chars().last().unwrap().len_utf8();
            for removed in 1..last {
                let cut = bytes[..bytes.len() - removed].to_vec();
                assert_eq!(utf8_prefix(cut).as_deref(), Some("ab"));
            }
            assert_eq!(utf8_prefix(bytes.to_vec()).as_deref(), Some(text));
        }
        assert_eq!(utf8_prefix(vec![b'a', 0xff, b'b']), None);
    }

    #[test]
    fn lists_large_skill_when_prefix_cuts_a_character() {
        let project = tmp("proj");
        let home = tmp("home");
        let mut body = String::from("---\nname: big-cyrillic\ndescription: Big skill\n---\n");
        // Put the first byte of a 2-byte character at the last byte of the prefix.
        while body.len() < MAX_FRONTMATTER_BYTES - 1 {
            body.push('x');
        }
        body.push_str(&"ж".repeat(1_000));
        write_skill(&home.0.join(".agents/skills"), "big-cyrillic", &body);

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let skill = skills.iter().find(|s| s.name == "big-cyrillic").unwrap();
        assert_eq!(skill.description, "Big skill");
    }

    #[test]
    fn agents_skills_win_over_provider_dirs() {
        let project = tmp("proj");
        let home = tmp("home");
        write_skill(
            &project.0.join(".agents/skills"),
            "ship",
            "---\nname: ship\ndescription: MonoCode ship\n---\n",
        );
        write_skill(
            &project.0.join(".claude/skills"),
            "ship",
            "---\nname: ship\ndescription: Claude ship\n---\n",
        );
        write_skill(
            &home.0.join(".agents/skills"),
            "greet",
            "---\nname: greet\ndescription: Hello\n---\n",
        );
        write_skill(
            &project.0.join(".cursor/skills"),
            "cursor-only",
            "---\nname: cursor-only\ndescription: Cursor native\n---\n",
        );

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let ship = skills.iter().find(|s| s.name == "ship").unwrap();
        assert_eq!(ship.description, "MonoCode ship");
        assert_eq!(ship.source, "agents");
        assert_eq!(ship.scope, "project");

        let greet = skills.iter().find(|s| s.name == "greet").unwrap();
        assert_eq!(greet.scope, "user");
        assert_eq!(greet.source, "agents");

        let native = skills.iter().find(|s| s.name == "cursor-only").unwrap();
        assert_eq!(native.source, "cursor");
        assert_eq!(native.scope, "project");
    }

    #[test]
    fn lists_large_catalogs_from_every_root() {
        let project = tmp("proj");
        let home = tmp("home");
        for index in 0..1_400 {
            let name = format!("shared-{index:04}");
            write_skill(
                &home.0.join(".agents/skills"),
                &name,
                &format!("---\nname: {name}\ndescription: Shared skill {index}\n---\n"),
            );
        }
        write_skill(
            &home.0.join(".codex/skills"),
            "codex-only",
            "---\nname: codex-only\ndescription: Codex native\n---\n",
        );

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        assert_eq!(skills.len(), 1_401);
        assert!(skills.iter().any(|s| s.name == "shared-1399"));
        let codex = skills.iter().find(|s| s.name == "codex-only").unwrap();
        assert_eq!(codex.source, "codex");
    }

    #[test]
    fn discovers_pi_project_and_user_skills() {
        let project = tmp("proj-pi");
        let home = tmp("home-pi");
        write_skill(
            &project.0.join(".pi/skills"),
            "pi-review",
            "---\nname: pi-review\ndescription: Pi project skill\n---\n",
        );
        write_skill(
            &home.0.join(".pi/agent/skills"),
            "pi-global",
            "---\nname: pi-global\ndescription: Pi user skill\n---\n",
        );

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let project_skill = skills.iter().find(|s| s.name == "pi-review").unwrap();
        assert_eq!(project_skill.source, "pi");
        assert_eq!(project_skill.scope, "project");
        let user_skill = skills.iter().find(|s| s.name == "pi-global").unwrap();
        assert_eq!(user_skill.source, "pi");
        assert_eq!(user_skill.scope, "user");
    }

    #[test]
    fn discovers_fx_project_and_user_skills() {
        let project = tmp("proj-fx");
        let home = tmp("home-fx");
        write_skill(
            &project.0.join(".fx/skills"),
            "fx-review",
            "---\nname: fx-review\ndescription: fx project skill\n---\n",
        );
        write_skill(
            &home.0.join(".fx/skills"),
            "fx-global",
            "---\nname: fx-global\ndescription: fx user skill\n---\n",
        );

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let project_skill = skills.iter().find(|s| s.name == "fx-review").unwrap();
        assert_eq!(project_skill.source, "fx");
        assert_eq!(project_skill.scope, "project");
        let user_skill = skills.iter().find(|s| s.name == "fx-global").unwrap();
        assert_eq!(user_skill.source, "fx");
        assert_eq!(user_skill.scope, "user");
    }

    #[test]
    fn discovers_grok_project_and_user_skills() {
        let project = tmp("proj-grok");
        let home = tmp("home-grok");
        write_skill(
            &project.0.join(".grok/skills"),
            "grok-review",
            "---\nname: grok-review\ndescription: grok project skill\n---\n",
        );
        write_skill(
            &home.0.join(".grok/skills"),
            "grok-global",
            "---\nname: grok-global\ndescription: grok user skill\n---\n",
        );

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let project_skill = skills.iter().find(|s| s.name == "grok-review").unwrap();
        assert_eq!(project_skill.source, "grok");
        assert_eq!(project_skill.scope, "project");
        let user_skill = skills.iter().find(|s| s.name == "grok-global").unwrap();
        assert_eq!(user_skill.source, "grok");
        assert_eq!(user_skill.scope, "user");
    }

    #[test]
    fn discovers_hermes_project_and_user_skills() {
        let project = tmp("proj-hermes");
        let home = tmp("home-hermes");
        write_skill(
            &project.0.join(".hermes/skills"),
            "hermes-review",
            "---\nname: hermes-review\ndescription: Hermes project skill\n---\n",
        );
        write_skill(
            &home.0.join(".hermes/skills"),
            "hermes-global",
            "---\nname: hermes-global\ndescription: Hermes user skill\n---\n",
        );

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let project_skill = skills.iter().find(|s| s.name == "hermes-review").unwrap();
        assert_eq!(project_skill.source, "hermes");
        assert_eq!(project_skill.scope, "project");
        let user_skill = skills.iter().find(|s| s.name == "hermes-global").unwrap();
        assert_eq!(user_skill.source, "hermes");
        assert_eq!(user_skill.scope, "user");
    }

    #[test]
    fn discovers_devin_project_and_user_skills() {
        let project = tmp("proj-devin");
        let home = tmp("home-devin");
        write_skill(
            &project.0.join(".devin/skills"),
            "devin-review",
            "---\nname: devin-review\ndescription: Devin project skill\n---\n",
        );
        write_skill(
            &home.0.join(".config/devin/skills"),
            "devin-global",
            "---\nname: devin-global\ndescription: Devin user skill\n---\n",
        );

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let project_skill = skills.iter().find(|s| s.name == "devin-review").unwrap();
        assert_eq!(project_skill.source, "devin");
        assert_eq!(project_skill.scope, "project");
        let user_skill = skills.iter().find(|s| s.name == "devin-global").unwrap();
        assert_eq!(user_skill.source, "devin");
        assert_eq!(user_skill.scope, "user");
    }

    #[test]
    fn discovers_antigravity_user_skills() {
        let project = tmp("proj-agy");
        let home = tmp("home-agy");
        write_skill(
            &home.0.join(".gemini/antigravity/skills"),
            "agy-review",
            "---\nname: agy-review\ndescription: Antigravity user skill\n---\n",
        );
        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let agy = skills.iter().find(|s| s.name == "agy-review").unwrap();
        assert_eq!(agy.source, "antigravity");
        assert_eq!(agy.scope, "user");
    }

    #[test]
    fn antigravity_skills_do_not_shadow_existing_providers() {
        let project = tmp("proj-agy-shadow");
        let home = tmp("home-agy-shadow");
        for (root, desc) in [
            (home.0.join(".omp/agent/skills"), "OMP agent skill"),
            (
                home.0.join(".gemini/antigravity/skills"),
                "Antigravity user skill",
            ),
        ] {
            write_skill(
                &root,
                "shared-name",
                &format!("---\nname: shared-name\ndescription: {desc}\n---\n"),
            );
        }
        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let skill = skills.iter().find(|s| s.name == "shared-name").unwrap();
        assert_eq!(skill.description, "OMP agent skill");
        assert_eq!(skill.source, "omp");
    }

    #[test]
    fn a_claude_account_lists_its_own_skills_and_plugins_not_the_default_ones() {
        let project = tmp("proj-account");
        let home = tmp("home-account");
        let storage = tmp("storage-account");
        let work = crate::accounts::Profile::new("work", &storage.0);
        let account_home = crate::accounts::claude_home(&work).unwrap();
        assert_eq!(
            account_home,
            storage.0.join("provider-accounts/claude/work")
        );
        write_skill(
            &home.0.join(".claude/skills"),
            "default-only",
            "---\nname: default-only\ndescription: Default account\n---\n",
        );
        write_skill(
            &account_home.join("skills"),
            "work-only",
            "---\nname: work-only\ndescription: Work account\n---\n",
        );
        let plugin = account_home.join("plugins/cache/community/kit/1.0.0");
        write_skill(
            &plugin.join("skills"),
            "plan",
            "---\nname: plan\ndescription: Work plugin\n---\n",
        );
        std::fs::write(
            account_home.join("plugins/installed_plugins.json"),
            serde_json::json!({"version":2,"plugins":{
                "kit@community":[{"scope":"user","installPath":plugin}],
                "off@community":[{"scope":"user","installPath":plugin}]
            }})
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            account_home.join("settings.json"),
            r#"{"enabledPlugins":{"off@community":false}}"#,
        )
        .unwrap();

        let skills = list_skills_in(&project.0, Some(&home.0), Some(&account_home), None);
        let names: Vec<_> = skills.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["kit:plan", "work-only"]);

        let default = list_skills_from(&project.0, Some(&home.0), None);
        let names: Vec<_> = default.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["default-only"]);
    }

    #[test]
    fn an_account_without_storage_lists_no_claude_user_skills() {
        let project = tmp("proj-no-storage");
        let home = tmp("home-no-storage");
        write_skill(
            &home.0.join(".claude/skills"),
            "default-only",
            "---\nname: default-only\ndescription: Default account\n---\n",
        );
        let orphan = crate::accounts::Profile {
            id: "work".into(),
            root: None,
        };
        assert_eq!(crate::accounts::claude_home(&orphan), None);
        let skills = list_skills_in(&project.0, Some(&home.0), None, None);
        assert!(skills.is_empty());
    }

    #[test]
    fn discovers_installed_claude_plugin_skills() {
        let project = tmp("proj-claude-plugin");
        let home = tmp("home-claude-plugin");
        let plugin = home
            .0
            .join(".claude/plugins/cache/community/workflow-kit/1.2.3");
        write_skill(
            &plugin.join("skills"),
            "quick-plan",
            "---\nname: quick-plan\ndescription: Plan from plugin\n---\n",
        );
        write_skill(
            &home.0.join(".claude/skills"),
            "quick-plan",
            "---\nname: quick-plan\ndescription: Personal plan\n---\n",
        );
        std::fs::create_dir_all(home.0.join(".claude/plugins")).unwrap();
        std::fs::write(
            home.0.join(".claude/plugins/installed_plugins.json"),
            r#"{"version":2,"plugins":{"workflow-kit@community":[{"scope":"user","installPath":"~/.claude/plugins/cache/community/workflow-kit/1.2.3","version":"1.2.3"}]}}"#,
        )
        .unwrap();

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let skill = skills
            .iter()
            .find(|skill| skill.name == "workflow-kit:quick-plan")
            .unwrap();
        assert_eq!(skill.description, "Plan from plugin");
        assert_eq!(skill.source, "claude");
        assert_eq!(skill.scope, "user");
        assert!(skill
            .path
            .ends_with("workflow-kit/1.2.3/skills/quick-plan/SKILL.md"));
        assert!(skills.iter().any(|skill| skill.name == "quick-plan"));
    }

    #[test]
    fn claude_project_plugins_only_apply_to_their_project() {
        let project = tmp("proj-claude-scoped");
        let other = tmp("other-claude-scoped");
        let home = tmp("home-claude-scoped");
        let plugin = home
            .0
            .join(".claude/plugins/cache/community/workflow-kit/2.0.0");
        write_skill(
            &plugin.join("skills"),
            "feature-delivery",
            "---\nname: feature-delivery\ndescription: Deliver feature\n---\n",
        );
        std::fs::create_dir_all(home.0.join(".claude/plugins")).unwrap();
        let registry = serde_json::json!({
            "version": 2,
            "plugins": {
                "workflow-kit@community": [{
                    "scope": "project",
                    "projectPath": project.0.to_string_lossy(),
                    "installPath": plugin.to_string_lossy(),
                    "version": "2.0.0"
                }]
            }
        });
        std::fs::write(
            home.0.join(".claude/plugins/installed_plugins.json"),
            serde_json::to_vec(&registry).unwrap(),
        )
        .unwrap();

        let nested = project.0.join("src");
        std::fs::create_dir_all(&nested).unwrap();
        let matching = list_skills_from(&nested, Some(&home.0), None);
        let skill = matching
            .iter()
            .find(|skill| skill.name == "workflow-kit:feature-delivery")
            .unwrap();
        assert_eq!(skill.scope, "project");

        let unrelated = list_skills_from(&other.0, Some(&home.0), None);
        assert!(!unrelated
            .iter()
            .any(|skill| skill.name == "workflow-kit:feature-delivery"));
    }

    #[test]
    fn disabled_claude_plugin_skills_are_hidden() {
        let project = tmp("proj-claude-disabled");
        let home = tmp("home-claude-disabled");
        let plugin = home
            .0
            .join(".claude/plugins/cache/community/workflow-kit/1.2.3");
        write_skill(
            &plugin.join("skills"),
            "quick-plan",
            "---\nname: quick-plan\ndescription: Plan from plugin\n---\n",
        );
        std::fs::create_dir_all(home.0.join(".claude/plugins")).unwrap();
        std::fs::write(
            home.0.join(".claude/plugins/installed_plugins.json"),
            r#"{"version":2,"plugins":{"workflow-kit@community":[{"scope":"user","installPath":"~/.claude/plugins/cache/community/workflow-kit/1.2.3","version":"1.2.3"}]}}"#,
        )
        .unwrap();
        write_plugin_setting(&home.0, "settings.json", "workflow-kit@community", false);

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        assert!(!skills
            .iter()
            .any(|skill| skill.name == "workflow-kit:quick-plan"));
    }

    #[test]
    fn claude_plugin_enablement_uses_local_project_user_precedence() {
        let project = tmp("proj-claude-precedence");
        let nested = project.0.join("src");
        let home = tmp("home-claude-precedence");
        std::fs::create_dir_all(&nested).unwrap();
        write_plugin_setting(&home.0, "settings.json", "workflow-kit@community", false);
        write_plugin_setting(&project.0, "settings.json", "workflow-kit@community", true);
        assert!(claude_plugin_enabled_in(
            &home.0.join(".claude"),
            &nested,
            "workflow-kit@community"
        ));
        write_plugin_setting(
            &project.0,
            "settings.local.json",
            "workflow-kit@community",
            false,
        );
        assert!(!claude_plugin_enabled_in(
            &home.0.join(".claude"),
            &nested,
            "workflow-kit@community"
        ));
    }

    #[test]
    fn managed_plugin_settings_apply_dropins_in_order() {
        let root = tmp("managed-settings");
        let plugin_id = "workflow-kit@community";
        let base = serde_json::json!({ "enabledPlugins": { plugin_id: true } });
        std::fs::write(
            root.0.join("managed-settings.json"),
            serde_json::to_vec(&base).unwrap(),
        )
        .unwrap();
        let dropins = root.0.join("managed-settings.d");
        std::fs::create_dir_all(&dropins).unwrap();
        let earlier = serde_json::json!({ "enabledPlugins": { plugin_id: true } });
        let later = serde_json::json!({ "enabledPlugins": { plugin_id: false } });
        std::fs::write(
            dropins.join("10-enable.json"),
            serde_json::to_vec(&earlier).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dropins.join("20-disable.json"),
            serde_json::to_vec(&later).unwrap(),
        )
        .unwrap();

        assert_eq!(
            managed_plugin_setting_from_root(&root.0, plugin_id),
            Some(false)
        );
    }

    #[test]
    fn path_is_within_fails_closed_when_either_path_is_missing() {
        let root = tmp("path-root");
        let nested = root.0.join("src");
        std::fs::create_dir_all(&nested).unwrap();
        assert!(path_is_within(&nested, &root.0));
        assert!(!path_is_within(&root.0.join("missing"), &root.0));
        assert!(!path_is_within(&nested, &root.0.join("missing")));
    }

    #[test]
    fn ignores_unregistered_claude_plugin_cache_versions() {
        let project = tmp("proj-claude-stale");
        let home = tmp("home-claude-stale");
        let stale = home
            .0
            .join(".claude/plugins/cache/community/workflow-kit/0.9.0");
        write_skill(
            &stale.join("skills"),
            "stale-skill",
            "---\nname: stale-skill\ndescription: Old cached skill\n---\n",
        );
        std::fs::create_dir_all(home.0.join(".claude/plugins")).unwrap();
        std::fs::write(
            home.0.join(".claude/plugins/installed_plugins.json"),
            r#"{"version":2,"plugins":{}}"#,
        )
        .unwrap();

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        assert!(!skills.iter().any(|skill| skill.name == "stale-skill"));
    }

    #[test]
    fn skips_dirs_without_skill_md() {
        let project = tmp("empty");
        std::fs::create_dir_all(project.0.join(".agents/skills/nope")).unwrap();
        let skills = list_skills_from(&project.0, None, None);
        assert!(skills.is_empty());
    }
    #[test]
    fn disabled_project_skill_falls_back_to_same_name_personal_skill() {
        let project = tmp("proj-fallback");
        let home = tmp("home-fallback");
        write_skill(
            &project.0.join(".agents/skills"),
            "review",
            "---\nname: review\ndescription: Project review\n---\n",
        );
        write_skill(
            &home.0.join(".agents/skills"),
            "review",
            "---\nname: review\ndescription: Personal review\n---\n",
        );

        let project_skill_path =
            crate::scm::path_to_js(&project.0.join(".agents/skills/review/SKILL.md"));
        let personal_skill_path =
            crate::scm::path_to_js(&home.0.join(".agents/skills/review/SKILL.md"));

        // 1. When neither is disabled, project skill wins.
        let enabled_skills = list_skills_from(&project.0, Some(&home.0), None);
        let review = enabled_skills.iter().find(|s| s.name == "review").unwrap();
        assert_eq!(review.description, "Project review");
        assert_eq!(review.path, project_skill_path);
        assert_eq!(review.scope, "project");

        // 2. When only project skill is disabled, personal skill is active fallback.
        let fallback_skills = list_skills_from(
            &project.0,
            Some(&home.0),
            Some(std::slice::from_ref(&project_skill_path)),
        );
        let review = fallback_skills.iter().find(|s| s.name == "review").unwrap();
        assert_eq!(review.description, "Personal review");
        assert_eq!(review.path, personal_skill_path);
        assert_eq!(review.scope, "user");

        // 3. When project skill is re-enabled, project skill wins again.
        let restored_skills = list_skills_from(&project.0, Some(&home.0), Some(&[]));
        let review = restored_skills.iter().find(|s| s.name == "review").unwrap();
        assert_eq!(review.description, "Project review");
        assert_eq!(review.path, project_skill_path);

        // 4. When both are disabled, skill is omitted from catalog.
        let none_skills = list_skills_from(
            &project.0,
            Some(&home.0),
            Some(&[project_skill_path.clone(), personal_skill_path.clone()]),
        );
        assert!(none_skills.iter().all(|s| s.name != "review"));

        // 5. When lower-priority personal skill is disabled, project winner is unaffected.
        let winner_skills = list_skills_from(
            &project.0,
            Some(&home.0),
            Some(std::slice::from_ref(&personal_skill_path)),
        );
        let review = winner_skills.iter().find(|s| s.name == "review").unwrap();
        assert_eq!(review.description, "Project review");
        assert_eq!(review.path, project_skill_path);
    }

    #[cfg(windows)]
    #[test]
    fn disabled_skill_matching_handles_windows_separators_and_case() {
        let project = tmp("proj-sep");
        let home = tmp("home-sep");
        write_skill(
            &project.0.join(".agents/skills"),
            "fmt",
            "---\nname: fmt\ndescription: Project fmt\n---\n",
        );
        write_skill(
            &home.0.join(".agents/skills"),
            "fmt",
            "---\nname: fmt\ndescription: Personal fmt\n---\n",
        );

        // Windows: verify both backslash separator handling and case-insensitivity
        let raw_project_path = project
            .0
            .join(".agents/skills/fmt/SKILL.md")
            .to_string_lossy()
            .replace('/', "\\")
            .to_uppercase();
        let skills = list_skills_from(&project.0, Some(&home.0), Some(&[raw_project_path]));
        let fmt = skills.iter().find(|s| s.name == "fmt").unwrap();
        assert_eq!(fmt.description, "Personal fmt");
        assert_eq!(fmt.scope, "user");
    }

    #[cfg(unix)]
    #[test]
    fn disabled_skill_matching_preserves_distinct_unix_paths_with_backslashes() {
        let project = tmp("proj-unix-bs");
        let skill_with_bs_dir = project.0.join(".agents/skills/a\\b");
        write_skill(
            skill_with_bs_dir.parent().unwrap(),
            "a\\b",
            "---\nname: slash-skill\ndescription: Slash skill\n---\n",
        );
        let nested_file = project.0.join(".agents/skills/a/b/SKILL.md");
        std::fs::create_dir_all(nested_file.parent().unwrap()).unwrap();
        std::fs::write(
            &nested_file,
            "---\nname: nested-skill\ndescription: Nested\n---\n",
        )
        .unwrap();

        assert!(skill_with_bs_dir.join("SKILL.md").exists());
        assert!(nested_file.exists());

        let nested_path = crate::scm::path_to_js(&nested_file);
        let skills = list_skills_from(&project.0, None, Some(&[nested_path]));
        let slash_skill = skills.iter().find(|s| s.name == "slash-skill");
        assert!(
            slash_skill.is_some(),
            "distinct backslash path on Unix must not be disabled by colliding slash path"
        );
    }

    fn write_md(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    fn install_plugin(home: &Path, id: &str, install: &str) {
        std::fs::create_dir_all(home.join(".claude/plugins")).unwrap();
        std::fs::write(
            home.join(".claude/plugins/installed_plugins.json"),
            format!(
                r#"{{"version":2,"plugins":{{"{id}":[{{"scope":"user","installPath":"{install}"}}]}}}}"#
            ),
        )
        .unwrap();
    }

    fn named<'a>(skills: &'a [DiscoveredSkill], name: &str) -> &'a DiscoveredSkill {
        skills
            .iter()
            .find(|skill| skill.name == name)
            .unwrap_or_else(|| panic!("{name} not listed in {skills:?}"))
    }

    #[test]
    fn lists_project_and_account_slash_commands_from_disk() {
        let project = tmp("proj-commands");
        let home = tmp("home-commands");
        write_md(
            &project.0.join(".claude/commands/ship.md"),
            "---\ndescription: Ship it\nname: ignored\n---\nbody",
        );
        write_md(
            &project.0.join(".claude/commands/team/review.md"),
            "# Review the diff\n\nLook closely.",
        );
        write_md(&home.0.join(".claude/commands/notes.md"), "Take notes");
        write_md(&home.0.join(".claude/commands/readme.txt"), "not markdown");
        write_md(&home.0.join(".claude/commands/.hidden.md"), "hidden");

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        let ship = named(&skills, "ship");
        assert_eq!(
            (
                ship.description.as_str(),
                ship.scope.as_str(),
                ship.source.as_str()
            ),
            ("Ship it", "project", COMMAND_SOURCE)
        );
        let review = named(&skills, "team:review");
        assert_eq!(review.description, "Review the diff");
        let notes = named(&skills, "notes");
        assert_eq!(
            (notes.scope.as_str(), notes.description.as_str()),
            ("user", "Take notes")
        );
        assert!(!skills
            .iter()
            .any(|skill| skill.name == "readme" || skill.name == ".hidden"));
    }

    #[test]
    fn a_project_command_wins_over_an_account_command_of_the_same_name() {
        let project = tmp("proj-commands-win");
        let home = tmp("home-commands-win");
        write_md(&project.0.join(".claude/commands/deploy.md"), "project one");
        write_md(&home.0.join(".claude/commands/deploy.md"), "account one");
        let skills = list_skills_from(&project.0, Some(&home.0), None);
        assert_eq!(named(&skills, "deploy").scope, "project");
    }

    #[test]
    fn lists_commands_of_enabled_plugins_only_and_never_their_agents() {
        let project = tmp("proj-plugin-md");
        let home = tmp("home-plugin-md");
        let kit = home.0.join(".claude/plugins/cache/community/kit/1.0.0");
        write_md(
            &kit.join("commands/lint.md"),
            "---\ndescription: Lint\n---\n",
        );
        write_md(
            &kit.join("agents/reviewer.md"),
            "---\ndescription: Reviews\n---\n",
        );
        install_plugin(
            &home.0,
            "kit@community",
            "~/.claude/plugins/cache/community/kit/1.0.0",
        );
        write_plugin_setting(&home.0, "settings.json", "kit@community", true);

        let skills = list_skills_from(&project.0, Some(&home.0), None);
        assert_eq!(named(&skills, "kit:lint").source, COMMAND_SOURCE);
        assert!(!skills.iter().any(|skill| skill.name == "kit:reviewer"));

        write_plugin_setting(&home.0, "settings.json", "kit@community", false);
        let skills = list_skills_from(&project.0, Some(&home.0), None);
        assert!(!skills.iter().any(|skill| skill.name.starts_with("kit:")));
    }

    #[test]
    fn a_disabled_command_is_not_listed() {
        let project = tmp("proj-commands-off");
        let command = project.0.join(".claude/commands/ship.md");
        write_md(&command, "ship");
        let off = [crate::scm::path_to_js(&command)];
        assert!(list_skills_from(&project.0, None, Some(&off)).is_empty());
    }

    #[test]
    fn watch_targets_cover_the_folders_the_list_reads() {
        let project = Path::new("/work/app");
        let targets = watch_targets_in(
            project,
            Some(Path::new("/home/me")),
            Some(Path::new("/home/me/.claude-work")),
        );
        let account = Path::new("/home/me/.claude-work");
        for expected in [
            project.join(".claude/commands"),
            project.join(".claude/skills"),
            account.join("commands"),
            account.join("settings.json"),
            account.join("plugins/installed_plugins.json"),
        ] {
            assert!(targets.contains(&expected), "{expected:?}");
        }
        assert!(!targets.contains(&Path::new("/home/me").join(".claude/commands")));
    }
}
