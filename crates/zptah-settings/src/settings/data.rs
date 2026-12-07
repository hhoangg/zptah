//! Settings discovery runs on a worker; rendering never probes CLIs or Git.
use monocode_core::{
    git,
    provider::{self, Kind},
};
use std::path::{Path, PathBuf};
#[derive(Clone, Debug)]
pub(super) struct Skill {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub scope: String,
    pub provider: String,
}
#[derive(Clone, Debug)]
pub(super) struct McpServer {
    pub name: String,
    pub provider: String,
    pub scope: String,
    pub path: PathBuf,
    pub transport: String,
    pub status: String,
    /// How the server signs in (the kind only, never a credential).
    pub auth: monocode_core::mcp::AuthKind,
    /// The server exists in the CLI login but not in the account the page shows.
    pub only_cli: bool,
}
impl McpServer {
    /// The Claude Code plugin that provides this server, if any. Such a server is read-only here.
    pub fn plugin(&self) -> Option<&str> {
        if self.provider == "claude" {
            monocode_core::mcp::plugin_of(&self.name)
        } else {
            None
        }
    }
}
#[derive(Default)]
pub(super) struct Discovery {
    pub binaries: Vec<(Kind, Option<PathBuf>)>,
    pub skills: Vec<Skill>,
    pub mcp: Vec<McpServer>,
    /// Claude Code hooks that apply to the project and account (read-only, secrets masked).
    pub hooks: Vec<monocode_core::claude_hooks::HookEntry>,
    pub mcp_error: Option<String>,
    pub worktrees: ResultTrees,
}
#[derive(Clone, Debug)]
pub(super) struct Tree {
    pub tree: git::Worktree,
    pub locked: bool,
    pub dirty: Option<bool>,
    pub unpushed: usize,
}
#[derive(Default)]
pub(super) struct ResultTrees {
    pub trees: Vec<Tree>,
    pub branches: Vec<git::Branch>,
    pub default_root: PathBuf,
    pub main: String,
    pub error: Option<String>,
}
/// `account` is the Claude account whose servers, skills and plugins are listed (the one sessions
/// use, or the one the page selector chose); `None` reads the CLI login's config. `codex_home` is
/// the selected Codex account's home; `None` reads the app's own `CODEX_HOME` / `~/.codex`.
pub(super) fn discover(
    cwd: &str,
    account: Option<&monocode_core::accounts::Profile>,
    codex_home: Option<&std::path::Path>,
) -> Discovery {
    let mut data = Discovery {
        binaries: Kind::ALL
            .into_iter()
            .map(|k| (k, provider::resolve(k)))
            .collect(),
        ..Default::default()
    };
    data.skills = monocode_core::skills::list_skills_for(cwd.into(), None, account)
        .unwrap_or_default()
        .into_iter()
        .map(|s| {
            let path = PathBuf::from(s.path);

            Skill {
                name: s.name,
                description: s.description,
                path,
                scope: s.scope,
                provider: s.source,
            }
        })
        .collect();
    data.hooks = monocode_core::claude_hooks::list_hooks_for(cwd, account);
    match monocode_core::mcp::mcp_discover_for(cwd.into(), account, codex_home) {
        Ok(servers) => {
            data.mcp = servers
                .into_iter()
                .map(|s| McpServer {
                    status: project_status(&s, account).into(),
                    name: s.name,
                    provider: s.provider,
                    scope: s.scope,
                    path: s.config_path.into(),
                    transport: s.transport,
                    auth: s.auth,
                    only_cli: false,
                })
                .collect()
        }
        Err(e) => data.mcp_error = Some(e),
    }
    if let Some(account) = account {
        let cli_config =
            monocode_core::mcp::config_file(&monocode_core::accounts::Profile::default())
                .unwrap_or_default();
        data.mcp.extend(
            monocode_core::mcp::only_in_cli_login_for(cwd, account)
                .into_iter()
                .map(|s| McpServer {
                    name: s.name,
                    provider: "claude".into(),
                    scope: s.scope,
                    path: cli_config.clone(),
                    transport: s.transport,
                    status: crate::settings::pages::mcp_row::STATUS_ONLY_CLI.into(),
                    auth: s.auth,
                    only_cli: true,
                }),
        );
    }
    if !cwd.is_empty() {
        match git::snapshot(Path::new(cwd)) {
            Ok(s) => {
                if let Some(main) = s.worktrees.first() {
                    data.worktrees.main = main.path.clone();
                    data.worktrees.default_root =
                        monocode_core::worktree_management::default_root(Path::new(&main.path));
                }
                data.worktrees.branches = s.branches;
                data.worktrees.trees = s
                    .worktrees
                    .into_iter()
                    .filter(|t| !t.main)
                    .map(|tree| {
                        let status =
                            monocode_core::worktree_management::status(Path::new(cwd), &tree);
                        Tree {
                            tree,
                            locked: status.0,
                            dirty: status.1,
                            unpushed: status.2,
                        }
                    })
                    .collect();
            }
            Err(e) => data.worktrees.error = Some(e),
        }
    }
    data
}

/// Status before Claude reports a live one. A `.mcp.json` server shows what the settings say
/// about its approval.
fn project_status(
    server: &monocode_core::mcp::McpConnection,
    account: Option<&monocode_core::accounts::Profile>,
) -> &'static str {
    use monocode_core::mcp::Approval;
    if !server.enabled {
        return "Disabled";
    }
    if server.provider != "claude" || server.scope != "project" {
        return "Configured";
    }
    let Some(dir) = Path::new(&server.config_path).parent() else {
        return "Configured";
    };
    // The folder Approve writes to, so the row follows what Approve just did (worktrees too).
    let dir = monocode_core::mcp::approval_folder(dir);
    let user = monocode_core::mcp::user_settings_file(account);
    match monocode_core::mcp::approval(&dir, &server.name, user.as_deref()) {
        Approval::Approved => "Configured",
        Approval::Denied => crate::settings::pages::mcp_row::STATUS_REJECTED,
        Approval::Pending => crate::settings::pages::mcp_row::STATUS_NEEDS_APPROVAL,
    }
}

#[cfg(test)]
mod project_status_tests {
    use super::*;
    use monocode_core::mcp::McpConnection;

    fn server(config_path: &Path) -> McpConnection {
        McpConnection {
            provider: "claude".into(),
            name: "db".into(),
            scope: "project".into(),
            config_path: config_path.to_string_lossy().into_owned(),
            transport: "http".into(),
            enabled: true,
            auth: monocode_core::mcp::AuthKind::None,
        }
    }

    fn settings(folder: &Path, text: &str) {
        let file = folder.join(".claude/settings.local.json");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    #[test]
    fn project_status_reads_the_folder_approve_writes() {
        let temp = std::env::temp_dir().join(format!("zptah-status-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        std::fs::create_dir_all(&temp).unwrap();
        // Git gets the plain path (it cannot take the `\\?\` form `canonicalize` returns on Windows).
        let repo = temp.join("repo");
        let tree = repo.join(".claude/worktrees/x");
        std::fs::create_dir_all(&repo).unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(dir)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
        };
        git(&repo, &["init", "-q"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
        git(
            &repo,
            &["worktree", "add", "-q", tree.to_str().unwrap(), "-b", "x"],
        );
        // An account whose own settings are empty, so only the project files decide.
        let account = monocode_core::accounts::Profile::new("t", &temp);
        let status = |config: &Path| project_status(&server(config), Some(&account));
        let config = tree.join(".mcp.json");

        assert_eq!(
            status(&config),
            crate::settings::pages::mcp_row::STATUS_NEEDS_APPROVAL
        );
        // Approve writes the main working tree's settings; the worktree row follows it.
        settings(&repo, r#"{"enabledMcpjsonServers":["db"]}"#);
        assert_eq!(status(&config), "Configured");
        settings(&repo, r#"{"disabledMcpjsonServers":["db"]}"#);
        assert_eq!(
            status(&config),
            crate::settings::pages::mcp_row::STATUS_REJECTED
        );
        // A settings file inside the worktree itself is not where Claude reads approval.
        settings(&repo, "{}");
        settings(&tree, r#"{"enabledMcpjsonServers":["db"]}"#);
        assert_eq!(
            status(&config),
            crate::settings::pages::mcp_row::STATUS_NEEDS_APPROVAL
        );
        let _ = std::fs::remove_dir_all(&temp);
    }
}
