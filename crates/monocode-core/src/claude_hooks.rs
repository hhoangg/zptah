//! Read-only listing of the Claude Code hooks that apply to a project and a Claude account, for
//! display in Settings. Nothing here edits a file, and nothing returns an `env` or `headers` value.
//!
//! Scopes, in the order Claude Code reads them: managed settings, the account's `settings.json`
//! (see [`crate::accounts::claude_home`]), the project's `.claude/settings.json` and
//! `.claude/settings.local.json`, and `hooks/hooks.json` of every enabled plugin.
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::skills::{
    claude_plugin_skill_roots, claude_settings_project_root, managed_settings_root,
};

/// Longest command shown, in characters.
pub const MAX_COMMAND_CHARS: usize = 200;
const MAX_HOOKS: usize = 500;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MASK: &str = "***";

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HookEntry {
    /// `managed`, `account`, `project`, `local` or `plugin`.
    pub scope: String,
    /// The file the hook is declared in.
    pub source: String,
    /// The plugin id for scope `plugin`.
    pub plugin: Option<String>,
    pub event: String,
    pub matcher: Option<String>,
    /// `command`, `http`, `prompt`, `agent`, ...
    pub kind: String,
    /// The command (or URL, or prompt start), secrets masked and truncated.
    pub command: String,
}

/// Hooks of one Claude account for the project at `cwd`. `None` is the CLI login.
pub fn list_hooks_for(cwd: &str, account: Option<&crate::accounts::Profile>) -> Vec<HookEntry> {
    let project = crate::scm::expand_home(Path::new(cwd));
    let claude_home = match account {
        Some(profile) => crate::accounts::claude_home(profile),
        None => crate::accounts::claude_home(&crate::accounts::Profile::default()),
    };
    let home = crate::scm::shell::dirs_home().map(PathBuf::from);
    list_hooks_in(
        &project,
        home.as_deref(),
        claude_home.as_deref(),
        managed_settings_root().as_deref(),
    )
}

pub(crate) fn list_hooks_in(
    project: &Path,
    home: Option<&Path>,
    claude_home: Option<&Path>,
    managed_root: Option<&Path>,
) -> Vec<HookEntry> {
    let mut out = Vec::new();
    if let Some(root) = managed_root {
        let mut files = vec![root.join("managed-settings.json")];
        let mut dropins: Vec<PathBuf> = std::fs::read_dir(root.join("managed-settings.d"))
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
        dropins.sort();
        files.extend(dropins);
        for file in files {
            add_file(&mut out, &file, "managed", None);
        }
    }
    if let Some(claude_home) = claude_home {
        add_file(
            &mut out,
            &claude_home.join("settings.json"),
            "account",
            None,
        );
    }
    let project_root = claude_settings_project_root(project);
    add_file(
        &mut out,
        &project_root.join(".claude/settings.json"),
        "project",
        None,
    );
    add_file(
        &mut out,
        &project_root.join(".claude/settings.local.json"),
        "local",
        None,
    );
    if let Some(claude_home) = claude_home {
        let home = home.unwrap_or(claude_home);
        let mut seen = std::collections::HashSet::new();
        for (skills_root, _, _) in claude_plugin_skill_roots(home, claude_home, project) {
            let Some(install) = skills_root.parent() else {
                continue;
            };
            if !seen.insert(install.to_path_buf()) {
                continue;
            }
            let plugin = plugin_id_for(claude_home, install);
            add_file(
                &mut out,
                &install.join("hooks/hooks.json"),
                "plugin",
                plugin,
            );
        }
    }
    out.truncate(MAX_HOOKS);
    out
}

/// The registry key whose `installPath` is `install`, for the label of a plugin hook.
fn plugin_id_for(claude_home: &Path, install: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(claude_home.join("plugins/installed_plugins.json")).ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    let home = crate::scm::shell::dirs_home().map(PathBuf::from)?;
    for (id, installed) in value.get("plugins")?.as_object()? {
        let entries: Vec<&Value> = match installed.as_array() {
            Some(list) => list.iter().collect(),
            None => vec![installed],
        };
        for entry in entries {
            let path = entry.get("installPath").and_then(Value::as_str)?;
            let path = if let Some(rest) = path.strip_prefix("~/") {
                home.join(rest)
            } else {
                PathBuf::from(path)
            };
            if path == install {
                return Some(id.clone());
            }
        }
    }
    None
}

fn add_file(out: &mut Vec<HookEntry>, file: &Path, scope: &str, plugin: Option<String>) {
    let Ok(meta) = std::fs::metadata(file) else {
        return;
    };
    if !meta.is_file() || meta.len() > MAX_FILE_BYTES {
        return;
    }
    let Ok(raw) = std::fs::read_to_string(file) else {
        return;
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    // settings.json keeps hooks under `hooks`; a plugin's hooks.json does too (older ones put the
    // events at the top level).
    let hooks = value.get("hooks").unwrap_or(&value);
    let Some(events) = hooks.as_object() else {
        return;
    };
    let source = file.display().to_string();
    for (event, groups) in events {
        let Some(groups) = groups.as_array() else {
            continue;
        };
        for group in groups {
            let matcher = group
                .get("matcher")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
                .map(|m| truncate(&mask(m)));
            let Some(list) = group.get("hooks").and_then(Value::as_array) else {
                continue;
            };
            for hook in list {
                let kind = hook
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("command");
                let text = ["command", "url", "prompt"]
                    .iter()
                    .find_map(|key| hook.get(*key).and_then(Value::as_str))
                    .unwrap_or("");
                out.push(HookEntry {
                    scope: scope.into(),
                    source: source.clone(),
                    plugin: plugin.clone(),
                    event: truncate(event),
                    matcher: matcher.clone(),
                    kind: truncate(kind),
                    command: truncate(&mask(text)),
                });
            }
        }
    }
}

fn truncate(text: &str) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= MAX_COMMAND_CHARS {
        return one_line;
    }
    let mut cut: String = one_line.chars().take(MAX_COMMAND_CHARS).collect();
    cut.push('…');
    cut
}

/// Masks anything that could be a secret in a hook command: every `NAME=value` assignment (an
/// environment value is never shown), the value after a `--token`-like flag, URL userinfo, bearer
/// tokens and known token prefixes (via [`crate::sandboxes::redact`]), and long random-looking words.
pub fn mask(text: &str) -> String {
    let redacted = crate::sandboxes::redact(text);
    let mut hide_next = false;
    let words: Vec<String> = redacted
        .split(' ')
        .map(|word| {
            if hide_next && !word.is_empty() {
                hide_next = false;
                return MASK.to_string();
            }
            if let Some((name, value)) = word.split_once('=') {
                let name_part = name.trim_start_matches('-');
                let is_assignment = !name_part.is_empty()
                    && name_part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
                if is_assignment && !value.is_empty() && !value.starts_with("[redacted]") {
                    return format!("{name}={MASK}");
                }
            }
            if secret_flag(word) {
                hide_next = true;
            }
            if looks_random(word) {
                return MASK.to_string();
            }
            word.to_string()
        })
        .collect();
    words.join(" ")
}

fn secret_flag(word: &str) -> bool {
    let Some(flag) = word.strip_prefix("--") else {
        return false;
    };
    let flag = flag.to_ascii_lowercase();
    [
        "token",
        "secret",
        "password",
        "passwd",
        "key",
        "auth",
        "credential",
    ]
    .iter()
    .any(|k| flag.contains(k))
}

/// A word of 24 or more token characters that mixes letters and digits, which is how keys look and
/// how file paths and command names do not.
fn looks_random(word: &str) -> bool {
    let word = word.trim_matches(|c: char| c == '"' || c == '\'');
    word.len() >= 24
        && !word.contains('/')
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+' | '='))
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests;
