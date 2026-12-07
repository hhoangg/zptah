//! The Settings pages, as plain data the low layers can name (the Settings view and its rail
//! groups stay in `settings`).
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    #[default]
    General,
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
    Inbox,
    Archive,
    Worktrees,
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
/// here, pointing at its new home, so links, commands and saved values keep working. Connections
/// and Cloud became Remote (the web app and desktop peers rows are on Devices).
const ALIASES: &[(&str, Section, Option<&str>)] = &[
    ("connections", Section::Remote, None),
    ("cloud", Section::Remote, Some("cloud-kit")),
    ("agent-dock", Section::AgentDock, None),
    ("inbox", Section::Inbox, None),
    ("archive", Section::Archive, None),
    ("worktrees", Section::Worktrees, None),
    ("import", Section::Import, None),
];

/// Rows of an old page that moved to a different page than the page's own alias: the web app
/// and desktop peers rows of Connections are on Devices, and the editor, terminal and panel rows
/// of General, Chat and Appearance are on Editor (tab animations, the mascot and the empty
/// session are on Appearance).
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
];

/// A saved value may name a page that moved ("connections", "cloud"), so it reads through
/// [`Section::resolve`]. The row an alias carries is dropped: a saved page has no row.
impl<'de> Deserialize<'de> for Section {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let found = Section::resolve(&text).map(|found| found.section).or(
            // The derived `Serialize` writes the variant name in lowercase.
            (text == "agentdock").then_some(Section::AgentDock),
        );
        found.ok_or_else(|| serde::de::Error::custom(format!("unknown settings page: {text}")))
    }
}

impl Section {
    /// The searchable pages.
    pub const ALL: [Section; 16] = [
        Section::General,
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
        Section::Inbox,
        Section::Archive,
        Section::Worktrees,
        Section::Chief,
        Section::AgentDock,
    ];
    /// Every page, including those [`Section::ALL`] leaves out.
    const EVERY: [Section; 17] = [
        Section::General,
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
        Section::Chief,
        Section::Inbox,
        Section::Archive,
        Section::Worktrees,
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
            Section::Inbox => "inbox",
            Section::Archive => "archive",
            Section::Worktrees => "worktrees",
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
            Section::Remote => "Remote",
            Section::Devices => "Devices",
            Section::Appearance => "Appearance",
            Section::Keybindings => "Keyboard shortcuts",
            Section::Chat => "Chat",
            Section::Editor => "Editor & terminal",
            Section::Providers => "Providers",
            Section::Mcp => "MCP",
            Section::Skills => "Skills",
            Section::Monos => "Monos",
            Section::Chief => "Chief",
            Section::Inbox => "Inbox",
            Section::Archive => "Archive",
            Section::Worktrees => "Worktrees",
            Section::AgentDock => "Agent Dock",
            Section::Import => "Import from Monoptah",
        }
    }
    pub fn description(self) -> &'static str {
        match self {
            Section::General => {
                "The build you are running, how zptah reaches you, and how its window behaves."
            }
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
            Section::Inbox => {
                "Manage Inbox services and notification preferences for each project."
            }
            Section::Archive => "Projects and conversations you have archived.",
            Section::Worktrees => "Manage additional worktrees for each project.",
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
            Section::General => "version update sounds notifications rail",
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
            Section::AgentDock => "agent dock edge seats monos floating beta tray menu bar icon",
            Section::Import => "monoptah migrate copy move transfer data",
        }
    }
    /// SettingsRail.tsx's SECTION_ICONS.
    pub fn icon(self) -> &'static str {
        match self {
            Section::General => "sliders",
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
            Section::Inbox => "inbox-hi",
            Section::Archive => "archive",
            Section::Worktrees => "folder-tree",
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
    fn saved_values_deserialize_through_resolve() {
        let read = |text: &str| serde_json::from_str::<Section>(text).ok();
        assert_eq!(read("\"connections\""), Some(Section::Remote));
        assert_eq!(read("\"cloud\""), Some(Section::Remote));
        assert_eq!(read("\"devices\""), Some(Section::Devices));
        assert_eq!(read("\"agentdock\""), Some(Section::AgentDock));
        assert_eq!(read("\"agent-dock\""), Some(Section::AgentDock));
        assert_eq!(read("\"nope\""), None);
        assert_eq!(
            serde_json::to_string(&Section::Remote).unwrap(),
            "\"remote\""
        );
    }
}
