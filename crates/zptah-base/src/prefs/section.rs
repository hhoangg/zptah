//! The Settings pages, as plain data the low layers can name (the Settings view and its rail
//! groups stay in `settings`).
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    #[default]
    General,
    Connections,
    Appearance,
    Keybindings,
    Chat,
    Providers,
    Mcp,
    Skills,
    Monos,
    Chief,
    Inbox,
    Archive,
    Worktrees,
    /// In [`Section::ALL`], but the rail lists it itself, outside its groups.
    Cloud,
    /// In [`Section::ALL`], but search and the rail list it only where
    /// `agent_dock::platform::platform().supported()` is true.
    AgentDock,
    /// Not in [`Section::ALL`]: the rail adds it while Monoptah data can be imported.
    Import,
}

/// What [`Section::resolve`] found: the page and the row to land on, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub section: Section,
    pub row: Option<String>,
}

/// Old page names and the page (and row) that holds them now. A page that moves gets its id
/// here, pointing at its new home, so links, commands and saved values keep working. Today every
/// page is still where its id says, so these point at the page itself.
const ALIASES: &[(&str, Section, Option<&str>)] = &[
    ("connections", Section::Connections, None),
    ("cloud", Section::Cloud, None),
    ("agent-dock", Section::AgentDock, None),
    ("inbox", Section::Inbox, None),
    ("archive", Section::Archive, None),
    ("worktrees", Section::Worktrees, None),
    ("import", Section::Import, None),
];

impl Section {
    /// The searchable pages. The rail lists [`Section::Cloud`] itself, outside its groups.
    pub const ALL: [Section; 15] = [
        Section::General,
        Section::Connections,
        Section::Appearance,
        Section::Keybindings,
        Section::Chat,
        Section::Providers,
        Section::Mcp,
        Section::Skills,
        Section::Monos,
        Section::Inbox,
        Section::Archive,
        Section::Worktrees,
        Section::Chief,
        Section::Cloud,
        Section::AgentDock,
    ];
    /// Every page, including those [`Section::ALL`] leaves out.
    const EVERY: [Section; 16] = [
        Section::General,
        Section::Connections,
        Section::Appearance,
        Section::Keybindings,
        Section::Chat,
        Section::Providers,
        Section::Mcp,
        Section::Skills,
        Section::Monos,
        Section::Chief,
        Section::Inbox,
        Section::Archive,
        Section::Worktrees,
        Section::Cloud,
        Section::AgentDock,
        Section::Import,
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
                Self::EVERY
                    .into_iter()
                    .find(|section| section.id() == name)
                    .map(|section| (section, None))
            })?;
        Some(Resolved {
            section,
            row: row.map(str::to_owned).or(alias_row.map(str::to_owned)),
        })
    }
    pub fn id(self) -> &'static str {
        match self {
            Section::General => "general",
            Section::Connections => "connections",
            Section::Appearance => "appearance",
            Section::Keybindings => "keybindings",
            Section::Chat => "chat",
            Section::Providers => "providers",
            Section::Mcp => "mcp",
            Section::Skills => "skills",
            Section::Monos => "monos",
            Section::Chief => "chief",
            Section::Inbox => "inbox",
            Section::Archive => "archive",
            Section::Worktrees => "worktrees",
            Section::Cloud => "cloud",
            Section::AgentDock => "agent-dock",
            Section::Import => "import",
        }
    }
    /// Whether the page's title carries the Beta badge.
    pub fn is_beta(self) -> bool {
        matches!(self, Section::Chief | Section::AgentDock)
    }
    pub fn label(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Connections => "Connections",
            Section::Appearance => "Appearance",
            Section::Keybindings => "Keybindings",
            Section::Chat => "Chat",
            Section::Providers => "Providers",
            Section::Mcp => "MCP",
            Section::Skills => "Skills",
            Section::Monos => "Monos",
            Section::Chief => "Chief",
            Section::Inbox => "Inbox",
            Section::Archive => "Archive",
            Section::Worktrees => "Worktrees",
            Section::Cloud => "Cloud",
            Section::AgentDock => "Agent Dock",
            Section::Import => "Import from Monoptah",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Section::General => {
                "The build you are running, how zptah reaches you, and the panels it shows."
            }
            Section::Connections => "Connect your machines and run agents remotely through SSH.",
            Section::Appearance => {
                "Theme, tint, translucency, workspace layout, and conversation backgrounds."
            }
            Section::Keybindings => {
                "Every shortcut the workspace handles, from the app menu and the key handler."
            }
            Section::Chat => {
                "How transcripts read, what the composer does with a follow-up, how files save, and how diffs open."
            }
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
            Section::Inbox => {
                "Manage Inbox services and notification preferences for each project."
            }
            Section::Archive => "Projects and conversations you have archived.",
            Section::Worktrees => "Manage additional worktrees for each project.",
            Section::Cloud => {
                "Applies to every project. Repository, machine and credentials of each project live in its Cloud settings dialog."
            }
            Section::AgentDock => {
                "An always-visible dock at the screen edge with one seat for each of your Monos."
            }
            Section::Import => {
                "Bring your conversations, settings and sign-ins over from Monoptah, once."
            }
        }
    }
    pub fn keywords(self) -> &'static str {
        match self {
            Section::General => "version update sounds notifications notes rail",
            Section::Connections => {
                "ssh remote host machine server environment always on devices web app browser desktop peers pair"
            }
            Section::Appearance => {
                "theme dark light color accent glass blur zoom scale wallpaper rail sidebar"
            }
            Section::Keybindings => "shortcut hotkey keyboard binding",
            Section::Chat => {
                "transcript composer prompt message diff review layout format save editor"
            }
            Section::Providers => {
                "account sign in login model harness claude codex gemini cli default hooks"
            }
            Section::Mcp => {
                "tools servers connections oauth authenticate login claude codex cursor opencode"
            }
            Section::Skills => "skill instructions prompt",
            Section::Monos => "mono resident agent mascot claim project title bar",
            Section::Chief => "chief assistant commands send propose soul memory experimental",
            Section::Inbox => {
                "github gitlab linear jira clickup atlassian azure devops connect token integration integrations"
            }
            Section::Archive => "archived restore delete hidden projects",
            Section::Worktrees => "git branch worktree working copy project projects create delete",
            Section::Cloud => {
                "cloud codespace sandbox docker account token gh backend ssh kit claude setup secrets sign in copy remote"
            }
            Section::AgentDock => "agent dock edge seats monos floating beta tray menu bar icon",
            Section::Import => "monoptah migrate copy move transfer data",
        }
    }
    /// SettingsRail.tsx's SECTION_ICONS.
    pub fn icon(self) -> &'static str {
        match self {
            Section::General => "sliders",
            Section::Connections => "internet",
            Section::Appearance => "palette",
            Section::Keybindings => "keyboard",
            Section::Chat => "message-square",
            Section::Providers => "bot",
            Section::Mcp => "globe",
            Section::Skills => "sparkles",
            Section::Monos => "ghost",
            Section::Chief => "sparkles",
            Section::Inbox => "inbox-hi",
            Section::Archive => "archive",
            Section::Worktrees => "folder-tree",
            Section::Cloud => "cloud-upload",
            Section::AgentDock => "ghost",
            Section::Import => "archive",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_id_resolves_to_its_page() {
        for section in Section::EVERY {
            let found = Section::resolve(section.id()).unwrap();
            assert_eq!((found.section, found.row), (section, None));
        }
        assert!(Section::EVERY.len() >= Section::ALL.len());
        for section in Section::ALL {
            assert!(Section::EVERY.contains(&section));
        }
    }

    #[test]
    fn old_names_resolve_through_the_alias_table() {
        for (alias, _, _) in ALIASES {
            assert!(Section::resolve(alias).is_some(), "{alias}");
        }
        let found = Section::resolve("Agent-Dock").unwrap();
        assert_eq!(found.section, Section::AgentDock);
    }

    #[test]
    fn a_row_after_the_hash_wins_and_unknown_ids_are_none() {
        let found = Section::resolve("cloud#cloud-kit").unwrap();
        assert_eq!(found.section, Section::Cloud);
        assert_eq!(found.row.as_deref(), Some("cloud-kit"));
        assert_eq!(Section::resolve("general#").unwrap().row, None);
        assert_eq!(Section::resolve("nope"), None);
        assert_eq!(Section::resolve(""), None);
        assert_eq!(Section::resolve("#cloud-kit"), None);
    }
}
