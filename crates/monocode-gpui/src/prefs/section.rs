//! The Settings pages, as plain data the low layers can name (the Settings view and its rail
//! groups stay in `settings`).
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Section {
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
    /// Not in [`Section::ALL`] (so Settings search does not list it yet); the rail adds it.
    Cloud,
    /// In [`Section::ALL`], but search and the rail list it only where
    /// `agent_dock::platform::platform().supported()` is true.
    AgentDock,
    /// Not in [`Section::ALL`]: the rail adds it while Monoptah data can be imported.
    Import,
}

impl Section {
    /// The searchable pages. [`Section::Cloud`] is added by the rail.
    pub(crate) const ALL: [Section; 14] = [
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
        Section::AgentDock,
    ];
    pub(crate) fn id(self) -> &'static str {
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
    pub(crate) fn is_beta(self) -> bool {
        matches!(self, Section::Chief | Section::AgentDock)
    }
    pub(crate) fn label(self) -> &'static str {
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
    pub(crate) fn description(self) -> &'static str {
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
    pub(crate) fn keywords(self) -> &'static str {
        match self {
            Section::General => "version update sounds notifications notes rail",
            Section::Connections => "ssh remote host machine server environment always on",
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
                "github gitlab linear jira clickup atlassian azure devops connect token integration"
            }
            Section::Archive => "archived restore delete hidden",
            Section::Worktrees => "git branch worktree working copy project create delete",
            Section::Cloud => {
                "codespace sandbox docker account token gh backend ssh kit claude setup secrets sign in copy"
            }
            Section::AgentDock => "dock edge seats monos floating beta tray menu bar",
            Section::Import => "monoptah migrate copy move transfer data",
        }
    }
    /// SettingsRail.tsx's SECTION_ICONS.
    pub(crate) fn icon(self) -> &'static str {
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
