//! The Settings pages, as plain data the low layers can name (the Settings view and its rail
//! groups stay in `settings`).
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    #[default]
    General,
    /// Anonymous usage statistics: the switch and what is waiting to be sent.
    Privacy,
    Remote,
    Devices,
    Appearance,
    Keybindings,
    Chat,
    /// Files, code review, the terminal and the panels: rows that lived on General, Chat and
    /// Appearance.
    Editor,
    Providers,
    Mcp,
    Skills,
    Monos,
    Chief,
    /// The zptah Vault: passwords, codes and other secrets every Mono can use.
    Vault,
    /// Settings > Browser > Site adapters: which structured site reads (`site_read`) run for all
    /// Monos. A Mono's own page holds only its exceptions.
    #[serde(rename = "site-adapters")]
    SiteAdapters,
    /// Settings > Browser > Trusted sites: the sites where every Mono's browser is fully automatic
    /// (only a payment asks). A Mono's own page adds its own.
    #[serde(rename = "trusted-sites")]
    TrustedSites,
    /// The services that feed the Inbox (it was the Inbox page).
    Integrations,
    /// Project settings, worktrees and the archive.
    Projects,
    /// Experimental and platform rows, and the Monoptah import while there is data to import.
    Advanced,
}

/// What [`Section::resolve`] found: the page and the row to land on, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub section: Section,
    pub row: Option<String>,
}

/// Old page names and the page (and row) that holds them now. A page that moves gets its id
/// here, pointing at its new home, so links, commands and saved values keep working. Connections
/// and Cloud became Remote (the web app and desktop peers rows are on Devices), Inbox became
/// Integrations, and Archive, Worktrees, Agent Dock and Import became cards of Projects, Monos
/// and Advanced.
const ALIASES: &[(&str, Section, Option<&str>)] = &[
    ("connections", Section::Remote, None),
    ("cloud", Section::Remote, Some("cloud-kit")),
    ("agent-dock", Section::Monos, Some("agent-dock")),
    ("inbox", Section::Integrations, None),
    ("archive", Section::Projects, Some("archive")),
    ("worktrees", Section::Projects, Some("worktrees")),
    ("import", Section::Advanced, Some("import")),
];

/// Rows of an old page that moved to a different page than the page's own alias: the web app
/// and desktop peers rows of Connections are on Devices, and the editor, terminal and panel rows
/// of General, Chat and Appearance are on Editor (tab animations, the mascot and the empty
/// session are on Appearance). The per-project notifications of Inbox are on General, and the
/// Claude, Wayland and idle agent rows of Providers and Appearance are on Advanced.
const ROW_ALIASES: &[(&str, &str, Section)] = &[
    ("connections", "web-app", Section::Devices),
    ("connections", "desktop-peers", Section::Devices),
    ("general", "file-tabs", Section::Editor),
    ("general", "file-word-wrap", Section::Editor),
    ("general", "notes", Section::Editor),
    ("general", "working-agents", Section::Editor),
    ("general", "action-opens-terminal", Section::Editor),
    ("general", "terminal-placement", Section::Editor),
    ("chat", "format-on-save", Section::Editor),
    ("chat", "inline-blame", Section::Editor),
    ("chat", "diff-view", Section::Editor),
    ("appearance", "show-excluded-files", Section::Editor),
    ("general", "tab-animations", Section::Appearance),
    ("chat", "composer-mascot", Section::Appearance),
    ("chat", "empty-session", Section::Appearance),
    ("inbox", "project-notifications", Section::General),
    ("providers", "claude-hooks", Section::Advanced),
    ("providers", "claude-hooks-list", Section::Advanced),
    ("providers", "claude-entrypoint", Section::Advanced),
    ("providers", "idle-agents", Section::Advanced),
    (
        "appearance",
        "wayland-window-decorations",
        Section::Advanced,
    ),
];

/// A saved value may name a page that moved ("connections", "cloud"), so it reads through
/// [`Section::resolve`]. The row an alias carries is dropped: a saved page has no row.
impl<'de> Deserialize<'de> for Section {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let found = Section::resolve(&text).or(
            // The derived `Serialize` writes the variant name in lowercase.
            // The dock page was saved as "agentdock" before it joined Monos.
            (text == "agentdock").then_some(Resolved {
                section: Section::Monos,
                row: None,
            }),
        );
        found
            .map(|found| found.section)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown settings page: {text}")))
    }
}

impl Section {
    /// Every page, in search order.
    pub const ALL: [Section; 19] = [
        Section::General,
        Section::Privacy,
        Section::Remote,
        Section::Devices,
        Section::Appearance,
        Section::Keybindings,
        Section::Chat,
        Section::Editor,
        Section::Providers,
        Section::Mcp,
        Section::Skills,
        Section::Monos,
        Section::Integrations,
        Section::Projects,
        Section::Chief,
        Section::Vault,
        Section::SiteAdapters,
        Section::TrustedSites,
        Section::Advanced,
    ];
    /// Opens a Settings page by the id a link, command or saved value carries: a page id or an
    /// old name, optionally followed by `#row` to land on a row. The rows `ALIASES` names win
    /// unless the id carries its own. An unknown id is `None`, so the caller does what it did
    /// before.
    pub fn resolve(id: &str) -> Option<Resolved> {
        let (name, row) = match id.split_once('#') {
            Some((name, row)) => (name, Some(row).filter(|row| !row.is_empty())),
            None => (id, None),
        };
        let name = name.trim().to_ascii_lowercase();
        let (section, alias_row) = ALIASES
            .iter()
            .find(|(alias, _, _)| *alias == name)
            .map(|&(_, section, row)| (section, row))
            .or_else(|| {
                Self::ALL
                    .into_iter()
                    .find(|section| section.id() == name)
                    .map(|section| (section, None))
            })?;
        let section = row
            .and_then(|row| {
                ROW_ALIASES
                    .iter()
                    .find(|(alias, alias_row, _)| *alias == name && *alias_row == row)
                    .map(|&(_, _, section)| section)
            })
            .unwrap_or(section);
        Some(Resolved {
            section,
            row: row.map(str::to_owned).or(alias_row.map(str::to_owned)),
        })
    }
    pub fn id(self) -> &'static str {
        match self {
            Section::General => "general",
            Section::Privacy => "privacy",
            Section::Remote => "remote",
            Section::Devices => "devices",
            Section::Appearance => "appearance",
            Section::Keybindings => "keybindings",
            Section::Chat => "chat",
            Section::Editor => "editor",
            Section::Providers => "providers",
            Section::Mcp => "mcp",
            Section::Skills => "skills",
            Section::Monos => "monos",
            Section::Chief => "chief",
            Section::Vault => "vault",
            Section::SiteAdapters => "site-adapters",
            Section::TrustedSites => "trusted-sites",
            Section::Integrations => "integrations",
            Section::Projects => "projects",
            Section::Advanced => "advanced",
        }
    }
    /// Whether the page's title carries the Beta badge.
    pub fn is_beta(self) -> bool {
        matches!(self, Section::Chief)
    }
    pub fn label(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Privacy => "Privacy",
            Section::Remote => "Remote",
            Section::Devices => "Devices",
            Section::Appearance => "Appearance",
            Section::Keybindings => "Keyboard shortcuts",
            Section::Chat => "Chat",
            Section::Editor => "Editor & terminal",
            Section::Providers => "Providers & accounts",
            Section::Mcp => "MCP",
            Section::Skills => "Skills",
            Section::Monos => "Monos",
            Section::Chief => "Chief",
            Section::Vault => "Vault",
            Section::SiteAdapters => "Site adapters",
            Section::TrustedSites => "Trusted sites",
            Section::Integrations => "Integrations",
            Section::Projects => "Projects",
            Section::Advanced => "Advanced",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Section::General => {
                "The build you are running, how zptah reaches you, and how its window behaves."
            }
            Section::Privacy => "What zptah may send about how it is used.",
            Section::Remote => {
                "Where agents run besides this computer: your machines, Docker Sandbox and Codespaces."
            }
            Section::Devices => {
                "Other screens that reach this desktop: the web app and your other desktops."
            }
            Section::Appearance => {
                "Theme, tint, translucency, workspace layout, and conversation backgrounds."
            }
            Section::Editor => "Files, code review, the terminal and the panels.",
            Section::Keybindings => {
                "Every shortcut the workspace handles, from the app menu and the key handler."
            }
            Section::Chat => "How transcripts read and what the composer does with a follow-up.",
            Section::Providers => {
                "Provider accounts, agent CLIs zptah can drive, and the model new sessions start with."
            }
            Section::Mcp => "Find MCP servers across providers and manage their connections.",
            Section::Skills => {
                "Discover and manage file skills from project, personal, and harness folders."
            }
            Section::Monos => "The resident agent beside your tabs, and which projects have one.",
            Section::Chief => {
                "Experimental. An assistant above your Monos that proposes commands for your sessions."
            }
            Section::Vault => {
                "Passwords, codes and other secrets every Mono can use. Monos type them into pages without seeing them; only you can reveal a value."
            }
            Section::SiteAdapters => {
                "The reads a Mono can make in one call from common sites, for all Monos: which adapters and public channels run, their defaults and their health."
            }
            Section::TrustedSites => {
                "Sites where every Mono's browser is fully automatic: no approval card, except a payment."
            }
            Section::Integrations => {
                "Services that feed the Inbox: connect GitHub, GitLab, Jira and more."
            }
            Section::Projects => {
                "Each project's own settings, its worktrees, and the projects and conversations you have archived."
            }
            Section::Advanced => {
                "Experimental and platform-specific settings. Most people never need these."
            }
        }
    }
    pub fn keywords(self) -> &'static str {
        match self {
            Section::General => "version update sounds notifications rail",
            Section::Privacy => {
                "privacy anonymous usage statistics analytics telemetry data share tracking"
            }
            Section::Remote => {
                "connections cloud ssh remote host machine server environment always on codespace sandbox docker account token gh backend kit claude setup secrets sign in copy cost"
            }
            Section::Devices => {
                "connections web app browser desktop peers pair paired phone another desktop"
            }
            Section::Appearance => {
                "theme dark light color accent glass blur zoom scale wallpaper rail sidebar tab animations mascot empty session games"
            }
            Section::Keybindings => "shortcut hotkey keyboard binding keybindings",
            Section::Chat => {
                "transcript composer prompt message follow-up autocorrect model controls"
            }
            Section::Editor => {
                "editor terminal files file tabs word wrap format save diff code review blame notes working agents panels excluded"
            }
            Section::Providers => {
                "providers account sign in login model harness claude codex gemini cli default hooks"
            }
            Section::Mcp => {
                "tools servers connections oauth authenticate login claude codex cursor opencode"
            }
            Section::Skills => "skill instructions prompt",
            Section::Monos => "mono resident agent mascot claim project title bar emoji library",
            Section::Chief => "chief assistant commands send propose soul memory experimental",
            Section::Vault => {
                "vault password passwords secret secrets code codes login credential credentials username otp key"
            }
            Section::SiteAdapters => {
                "browser site read adapters structured github hacker news arxiv youtube reddit wikipedia stack overflow npm pypi crates lobsters dev.to bluesky v2ex public channel health check ardia"
            }
            Section::TrustedSites => {
                "browser trusted sites fully automatic approval card ask allow chatgpt prompt injection full auto"
            }
            Section::Integrations => {
                "inbox github gitlab linear jira clickup atlassian azure devops connect token integration sources"
            }
            Section::Projects => {
                "project settings archive archived restore delete hidden worktrees worktree git branch working copy create"
            }
            Section::Advanced => {
                "experimental platform claude hooks identify entrypoint idle agents wayland decorations"
            }
        }
    }
    /// SettingsRail.tsx's SECTION_ICONS.
    pub fn icon(self) -> &'static str {
        match self {
            Section::General => "sliders",
            Section::Privacy => "lock",
            Section::Remote => "cloud-upload",
            Section::Devices => "internet",
            Section::Appearance => "palette",
            Section::Keybindings => "keyboard",
            Section::Chat => "message-square",
            Section::Editor => "terminal",
            Section::Providers => "bot",
            Section::Mcp => "globe",
            Section::Skills => "sparkles",
            Section::Monos => "ghost",
            Section::Chief => "sparkles",
            Section::Vault => "lock",
            Section::SiteAdapters => "globe",
            Section::TrustedSites => "globe",
            Section::Integrations => "inbox-hi",
            Section::Projects => "folder-tree",
            Section::Advanced => "settings",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_id_resolves_to_its_page() {
        for section in Section::ALL {
            let found = Section::resolve(section.id()).unwrap();
            assert_eq!((found.section, found.row), (section, None));
        }
    }

    #[test]
    fn every_page_but_the_browser_and_vault_ones_can_be_counted() {
        for section in Section::ALL {
            let left_out = matches!(
                section,
                Section::Vault | Section::SiteAdapters | Section::TrustedSites
            );
            let name = monocode_core::usage_stats::Name::page(section.id());
            assert_eq!(name.is_none(), left_out, "{section:?}");
        }
    }

    #[test]
    fn old_names_resolve_through_the_alias_table() {
        for (alias, _, _) in ALIASES {
            assert!(Section::resolve(alias).is_some(), "{alias}");
        }
        let found = Section::resolve("Agent-Dock").unwrap();
        assert_eq!(found.section, Section::Monos);
        assert_eq!(found.row.as_deref(), Some("agent-dock"));
    }

    #[test]
    fn a_row_after_the_hash_wins_and_unknown_ids_are_none() {
        let found = Section::resolve("cloud#cloud-kit").unwrap();
        assert_eq!(found.section, Section::Remote);
        assert_eq!(found.row.as_deref(), Some("cloud-kit"));
        let found = Section::resolve("cloud#cloud-backends").unwrap();
        assert_eq!(found.row.as_deref(), Some("cloud-backends"));
        assert_eq!(Section::resolve("general#").unwrap().row, None);
        assert_eq!(Section::resolve("nope"), None);
        assert_eq!(Section::resolve(""), None);
        assert_eq!(Section::resolve("#cloud-kit"), None);
    }

    #[test]
    fn old_connections_and_cloud_pages_map_to_remote() {
        let found = Section::resolve("connections").unwrap();
        assert_eq!((found.section, found.row), (Section::Remote, None));
        let found = Section::resolve("cloud").unwrap();
        assert_eq!(found.section, Section::Remote);
        assert_eq!(found.row.as_deref(), Some("cloud-kit"));
    }

    #[test]
    fn old_connections_rows_land_on_devices() {
        for row in ["web-app", "desktop-peers"] {
            let found = Section::resolve(&format!("connections#{row}")).unwrap();
            assert_eq!(found.section, Section::Devices, "{row}");
            assert_eq!(found.row.as_deref(), Some(row));
        }
        let found = Section::resolve("connections#remote-machines").unwrap();
        assert_eq!(found.section, Section::Remote);
    }

    #[test]
    fn moved_editor_rows_resolve_to_their_new_page() {
        for (old, row, section) in [
            ("general", "file-tabs", Section::Editor),
            ("general", "terminal-placement", Section::Editor),
            ("chat", "diff-view", Section::Editor),
            ("chat", "format-on-save", Section::Editor),
            ("appearance", "show-excluded-files", Section::Editor),
            ("general", "tab-animations", Section::Appearance),
            ("chat", "empty-session", Section::Appearance),
        ] {
            let found = Section::resolve(&format!("{old}#{row}")).unwrap();
            assert_eq!(found.section, section, "{old}#{row}");
            assert_eq!(found.row.as_deref(), Some(row));
        }
        let found = Section::resolve("general#sounds").unwrap();
        assert_eq!(found.section, Section::General);
        assert_eq!(Section::resolve("editor").unwrap().section, Section::Editor);
    }

    #[test]
    fn merged_pages_resolve_to_a_card_of_their_new_page() {
        for (old, section, row) in [
            ("inbox", Section::Integrations, None),
            ("archive", Section::Projects, Some("archive")),
            ("worktrees", Section::Projects, Some("worktrees")),
            ("agent-dock", Section::Monos, Some("agent-dock")),
            ("import", Section::Advanced, Some("import")),
            (
                "archive#show-archived",
                Section::Projects,
                Some("show-archived"),
            ),
            (
                "worktrees#project-worktrees",
                Section::Projects,
                Some("project-worktrees"),
            ),
            (
                "agent-dock#agent-dock-edge",
                Section::Monos,
                Some("agent-dock-edge"),
            ),
            ("inbox#github", Section::Integrations, Some("github")),
            (
                "inbox#project-notifications",
                Section::General,
                Some("project-notifications"),
            ),
            (
                "providers#claude-hooks",
                Section::Advanced,
                Some("claude-hooks"),
            ),
            (
                "providers#claude-entrypoint",
                Section::Advanced,
                Some("claude-entrypoint"),
            ),
            (
                "providers#idle-agents",
                Section::Advanced,
                Some("idle-agents"),
            ),
            (
                "providers#agent-clis",
                Section::Providers,
                Some("agent-clis"),
            ),
            (
                "appearance#wayland-window-decorations",
                Section::Advanced,
                Some("wayland-window-decorations"),
            ),
        ] {
            let found = Section::resolve(old).unwrap();
            assert_eq!(found.section, section, "{old}");
            assert_eq!(found.row.as_deref(), row, "{old}");
        }
    }

    #[test]
    fn saved_values_deserialize_through_resolve() {
        let read = |text: &str| serde_json::from_str::<Section>(text).ok();
        assert_eq!(read("\"connections\""), Some(Section::Remote));
        assert_eq!(read("\"cloud\""), Some(Section::Remote));
        assert_eq!(read("\"devices\""), Some(Section::Devices));
        assert_eq!(read("\"agentdock\""), Some(Section::Monos));
        assert_eq!(read("\"agent-dock\""), Some(Section::Monos));
        assert_eq!(read("\"inbox\""), Some(Section::Integrations));
        assert_eq!(read("\"archive\""), Some(Section::Projects));
        assert_eq!(read("\"worktrees\""), Some(Section::Projects));
        assert_eq!(read("\"import\""), Some(Section::Advanced));
        assert_eq!(read("\"nope\""), None);
        assert_eq!(
            serde_json::to_string(&Section::Remote).unwrap(),
            "\"remote\""
        );
    }
}
