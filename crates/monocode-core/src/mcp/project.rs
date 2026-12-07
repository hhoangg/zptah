//! Project-scope (`.mcp.json`) servers: which folder defines one, and whether Claude Code has
//! approved it, read from the settings files Claude Code itself reads.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::read_json;
use crate::accounts::Profile;
use crate::provider::Kind;
use crate::scm::shell::dirs_home;

/// What the settings say about a `.mcp.json` server, before Claude Code reports live status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Approval {
    Approved,
    Denied,
    Pending,
}

/// The folder at or above `cwd` whose `.mcp.json` defines `name`. Walks like discovery does: it
/// stops at the home folder and at the repository root.
pub fn project_dir_with_server(cwd: &Path, home: &Path, name: &str) -> Option<PathBuf> {
    for directory in cwd.ancestors() {
        if directory == home {
            break;
        }
        let defined = read_json(&directory.join(".mcp.json"))
            .is_some_and(|config| config.get("mcpServers").and_then(|s| s.get(name)).is_some());
        if defined {
            return Some(directory.to_path_buf());
        }
        if directory.join(".git").exists() {
            break;
        }
    }
    None
}

/// Claude's user settings file for the account (`<config dir>/settings.json`).
pub fn user_settings_file(account: Option<&Profile>) -> Option<PathBuf> {
    match account.and_then(|profile| profile.directory(Kind::Claude).ok().flatten()) {
        Some(dir) => Some(dir.join("settings.json")),
        None => dirs_home().map(|home| PathBuf::from(home).join(".claude/settings.json")),
    }
}

/// Whether `name` from the `.mcp.json` in `dir` is approved, denied or still waiting, from the
/// project's local and shared settings and the account's user settings. A denial wins.
pub fn approval(dir: &Path, name: &str, user_settings: Option<&Path>) -> Approval {
    let files = [
        Some(dir.join(".claude/settings.local.json")),
        Some(dir.join(".claude/settings.json")),
        user_settings.map(Path::to_path_buf),
    ];
    let mut approved = false;
    for settings in files.iter().flatten().filter_map(|path| read_json(path)) {
        let listed = |key: &str| {
            settings
                .get(key)
                .and_then(Value::as_array)
                .is_some_and(|list| list.iter().any(|v| v.as_str() == Some(name)))
        };
        if listed("disabledMcpjsonServers") {
            return Approval::Denied;
        }
        approved |= listed("enabledMcpjsonServers")
            || settings
                .get("enableAllProjectMcpServers")
                .and_then(Value::as_bool)
                == Some(true);
    }
    if approved {
        Approval::Approved
    } else {
        Approval::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn finds_the_parent_folder_that_defines_the_server() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home");
        let repo = root.path().join("repo");
        write(
            &repo.join(".mcp.json"),
            r#"{"mcpServers":{"db":{"url":"x"}}}"#,
        );
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let nested = repo.join("a/b");
        std::fs::create_dir_all(&nested).unwrap();
        assert_eq!(project_dir_with_server(&nested, &home, "db"), Some(repo));
        assert_eq!(project_dir_with_server(&nested, &home, "other"), None);
    }

    #[test]
    fn approval_reads_local_project_and_user_settings() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("repo");
        let user = root.path().join("user.json");
        assert_eq!(approval(&dir, "db", Some(&user)), Approval::Pending);
        write(&user, r#"{"enableAllProjectMcpServers":true}"#);
        assert_eq!(approval(&dir, "db", Some(&user)), Approval::Approved);
        write(
            &dir.join(".claude/settings.json"),
            r#"{"disabledMcpjsonServers":["db"]}"#,
        );
        assert_eq!(approval(&dir, "db", Some(&user)), Approval::Denied);
        assert_eq!(approval(&dir, "web", Some(&user)), Approval::Approved);
        write(
            &dir.join(".claude/settings.local.json"),
            r#"{"enabledMcpjsonServers":["web"]}"#,
        );
        let none = root.path().join("none.json");
        assert_eq!(approval(&dir, "web", Some(&none)), Approval::Approved);
        assert_eq!(approval(&dir, "other", Some(&none)), Approval::Pending);
    }
}
