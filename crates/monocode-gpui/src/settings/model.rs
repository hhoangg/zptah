//! Port of src/features/settings/model/settings.ts: the pages, their rail
//! groups and the index Settings search jumps through.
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

pub(crate) const GROUPS: [(&str, &[Section]); 3] = [
    (
        "App",
        &[
            Section::General,
            Section::Connections,
            Section::Appearance,
            Section::Keybindings,
        ],
    ),
    (
        "Agents",
        &[
            Section::Chat,
            Section::Providers,
            Section::Mcp,
            Section::Skills,
            Section::Monos,
            Section::Chief,
        ],
    ),
    (
        "Workspace",
        &[Section::Inbox, Section::Archive, Section::Worktrees],
    ),
];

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
    fn keywords(self) -> &'static str {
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

/// SETTINGS_INDEX: (id, section, label, keywords).
pub(crate) const INDEX: &[(&str, Section, &str, &str)] = &[
    (
        "remote-machines",
        Section::Connections,
        "Your machines",
        "ssh remote connect host server environment",
    ),
    (
        "mcp-servers",
        Section::Mcp,
        "MCP servers",
        "claude tools connections oauth authenticate login add remove",
    ),
    (
        "monos-enabled",
        Section::Monos,
        "Show monos",
        "mono agent rail hide",
    ),
    (
        "rail-monos-pinned",
        Section::Monos,
        "Pin monos to the icon rail",
        "mono rail compact collapsed icons top divider project picker",
    ),
    (
        "mono-list",
        Section::Monos,
        "Your monos",
        "mono reset soul name projects sessions sidebar visibility hidden show",
    ),
    (
        "chief-enabled",
        Section::Chief,
        "Turn the Chief on",
        "chief assistant experimental enable",
    ),
    (
        "chief-allow-web-send",
        Section::Chief,
        "Allow Send from web devices",
        "chief web device send control",
    ),
    (
        "project-worktrees",
        Section::Worktrees,
        "Project worktrees",
        "git branch working copy create delete manage",
    ),
    (
        "update",
        Section::General,
        "Version",
        "update upgrade release what's new build changelog",
    ),
    (
        "sounds",
        Section::General,
        "Sounds",
        "audio cue chime mute volume",
    ),
    (
        "notifications",
        Section::General,
        "Notifications",
        "notify alert toast permission reminder background",
    ),
    (
        "notes",
        Section::General,
        "Notes",
        "notebook markdown rail scratchpad",
    ),
    (
        "quick-composer",
        Section::General,
        "Quick composer",
        "spotlight global shortcut hotkey floating prompt anywhere",
    ),
    (
        "today-rollover",
        Section::General,
        "Work day starts at",
        "today day rollover midnight morning late night",
    ),
    (
        "working-agents",
        Section::General,
        "Working agents",
        "live running sessions rail card",
    ),
    (
        "action-opens-terminal",
        Section::General,
        "Show terminal for actions",
        "actions commands run script dock background",
    ),
    (
        "terminal-placement",
        Section::General,
        "Terminal",
        "terminal placement dock bottom side right panel title bar tab shell focused layout",
    ),
    (
        "file-tabs",
        Section::General,
        "File tabs",
        "editor open top workspace normal session pane beside chat",
    ),
    (
        "file-word-wrap",
        Section::General,
        "Word wrap",
        "files editor long lines horizontal scroll wrapping",
    ),
    (
        "tab-animations",
        Section::General,
        "Tab animations",
        "motion open close resize transition",
    ),
    (
        "theme",
        Section::Appearance,
        "Theme",
        "dark light system appearance mode",
    ),
    (
        "wayland-window-decorations",
        Section::Appearance,
        "Wayland window decorations",
        "wayland linux compositor title bar titlebar border decorations minimize maximize close",
    ),
    (
        "workspace-theme",
        Section::Appearance,
        "Workspace theme",
        "workspace theme color colour text accent syntax scheme preset harbor moss ember orchid",
    ),
    (
        "accent-color",
        Section::Appearance,
        "Accent color",
        "highlight bubble send button tint",
    ),
    (
        "diff-colors",
        Section::Appearance,
        "Diff colors",
        "colorblind color blind accessibility added removed red green blue orange high contrast changes",
    ),
    ("hue", Section::Appearance, "Hue", "tint color chrome"),
    (
        "saturation",
        Section::Appearance,
        "Saturation",
        "tint color neutral grey gray",
    ),
    (
        "dark-lightness",
        Section::Appearance,
        "Dark-mode lightness",
        "black brightness contrast background",
    ),
    (
        "sidebar-opacity",
        Section::Appearance,
        "Sidebar opacity",
        "glass translucent transparency vibrancy",
    ),
    (
        "main-pane-glass",
        Section::Appearance,
        "Main pane glass",
        "translucent transparency body window",
    ),
    (
        "inset-layout",
        Section::Appearance,
        "Layout",
        "classic focused new preview sidebar navigation tabs inset workspace card rounded floating linear frame",
    ),
    (
        "interface-scale",
        Section::Appearance,
        "Interface scale",
        "zoom font size bigger smaller ui",
    ),
    (
        "collapsed-project-rail",
        Section::Appearance,
        "Collapsed project rail",
        "sidebar compact icons hidden navigation layout",
    ),
    (
        "show-excluded-files",
        Section::Appearance,
        "Show excluded files",
        "explorer gitignore ignored hidden files tree",
    ),
    (
        "chat-background",
        Section::Appearance,
        "Chat background",
        "wallpaper image picture opacity backdrop",
    ),
    (
        "transcript-layout",
        Section::Chat,
        "Transcript layout",
        "full width chat bubble message",
    ),
    (
        "anchor-prompts",
        Section::Chat,
        "Anchor prompts to top",
        "scroll position sticky message",
    ),
    (
        "paced-reveal",
        Section::Chat,
        "Smooth text reveal",
        "streaming pacing immediate latency performance animation",
    ),
    (
        "collapse-tool-groups",
        Section::Chat,
        "Collapse tool groups",
        "tool calls commands steps expand closed mobile compact activity",
    ),
    (
        "fold-finished-work",
        Section::Chat,
        "Fold finished work",
        "worked for collapse tool calls reply inline expanded history turns",
    ),
    (
        "follow-up",
        Section::Chat,
        "Follow-up behavior",
        "queue steer interrupt send while running",
    ),
    (
        "auto-resume-usage-limit",
        Section::Chat,
        "Auto resume at usage limit reset",
        "usage limit rate limit resume continue automatically reset session quota",
    ),
    (
        "model-controls",
        Section::Chat,
        "Model controls",
        "effort thinking reasoning fast service tier model picker composer",
    ),
    (
        "composer-autocorrect",
        Section::Chat,
        "Autocorrect",
        "spelling spell check autocorrect typo macos composer",
    ),
    (
        "composer-mascot",
        Section::Chat,
        "Composer mascot",
        "runner animation coin fun",
    ),
    (
        "format-on-save",
        Section::Chat,
        "Format on save",
        "prettier quotes editor save format",
    ),
    (
        "inline-blame",
        Section::Chat,
        "Inline blame",
        "git blame author line editor annotation history",
    ),
    (
        "diff-view",
        Section::Chat,
        "Diff view",
        "unified editor review changes working tree",
    ),
    (
        "empty-session",
        Section::Chat,
        "Empty session",
        "ink dither trails ripple games pacman snake arcade fun",
    ),
    (
        "agent-clis",
        Section::Providers,
        "Agent CLIs",
        "codex opencode cursor grok pi omp fx hermes antigravity devin binary path",
    ),
    (
        "session-surface",
        Section::Providers,
        "Session surface",
        "chat tui terminal interactive cli surface",
    ),
    (
        "background-model",
        Section::Providers,
        "Background model",
        "title generation commit message branch worktree name pull request haiku fast small",
    ),
    (
        "provider-accounts",
        Section::Providers,
        "Provider accounts",
        "account sign in login rename remove delete credentials profile usage limit quota exhausted",
    ),
    (
        "show-remaining-usage",
        Section::Providers,
        "Show remaining usage",
        "usage limit meter bar left used quota percent",
    ),
    (
        "mask-emails",
        Section::Providers,
        "Mask account emails",
        "email privacy blur hide screenshot account",
    ),
    (
        "claude-hooks",
        Section::Providers,
        "Claude Code hooks",
        "pretooluse settings.json block command notification",
    ),
    (
        "claude-entrypoint",
        Section::Providers,
        "Identify as zptah to Claude",
        "entrypoint sdk-cli label usage limit 5-hour window rate experimental",
    ),
    (
        "idle-agents",
        Section::Providers,
        "Keep idle agents ready",
        "memory ram cpu performance process warm park background",
    ),
    (
        "project-notifications",
        Section::Inbox,
        "Project notifications",
        "mute resume sounds banners reminders categories",
    ),
    (
        "github",
        Section::Inbox,
        "GitHub",
        "gh cli connect pull request sign in",
    ),
    (
        "gitlab",
        Section::Inbox,
        "GitLab",
        "token self-managed merge request connect",
    ),
    (
        "azuredevops",
        Section::Inbox,
        "ADO",
        "azure devops boards repos pull request pat organization connect",
    ),
    (
        "jira",
        Section::Inbox,
        "Jira",
        "atlassian cloud site email api token issues projects connect",
    ),
    (
        "clickup",
        Section::Inbox,
        "ClickUp",
        "api token tasks spaces workspace connect",
    ),
    (
        "ticket-scoring",
        Section::Inbox,
        "Ticket scoring",
        "contributors leaderboard clickup ai runner claude code anthropic api key model haiku opus",
    ),
    (
        "linear",
        Section::Inbox,
        "Linear",
        "api key issues teams connect",
    ),
    (
        "agent-dock",
        Section::AgentDock,
        "Show Agent Dock",
        "dock seats monos edge tray menu bar floating",
    ),
    (
        "agent-dock-display",
        Section::AgentDock,
        "Agent Dock display",
        "dock screen monitor main window follow",
    ),
    (
        "agent-dock-edge",
        Section::AgentDock,
        "Agent Dock edge",
        "dock side left right screen",
    ),
    (
        "agent-dock-size",
        Section::AgentDock,
        "Agent Dock size",
        "dock scale bigger smaller seats",
    ),
    (
        "agent-dock-autohide",
        Section::AgentDock,
        "Agent Dock auto-hide",
        "dock hide tuck edge strip hover pointer away",
    ),
    (
        "agent-dock-edge-strip",
        Section::AgentDock,
        "Agent Dock edge strip",
        "dock hidden tucked strip edge show reveal",
    ),
    (
        "agent-dock-reset",
        Section::AgentDock,
        "Reset Agent Dock position",
        "reset position dock move drag default middle",
    ),
    (
        "agent-dock-monos",
        Section::AgentDock,
        "Agent Dock seats",
        "seats seat monos mono list sidebar",
    ),
    (
        "show-archived",
        Section::Archive,
        "Show archived in the sidebar",
        "hidden conversations list",
    ),
];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SearchResult {
    pub section: Section,
    pub setting: Option<&'static str>,
    pub label: &'static str,
}

fn score(needle: &str, label: &str, keywords: &str) -> Option<f32> {
    let lower = label.to_lowercase();
    if lower.starts_with(needle) {
        Some(0.)
    } else if lower.contains(needle) {
        Some(1.)
    } else if keywords.to_lowercase().contains(needle) {
        Some(2.)
    } else {
        None
    }
}

/// searchSettings: individual settings first, then whole sections.
pub(crate) fn search(query: &str, compositor: &str) -> Vec<SearchResult> {
    search_on(
        query,
        compositor,
        crate::agent_dock::platform::platform().supported(),
    )
}

/// `search` with the Agent Dock gate given, so Linux tests can see both
/// answers: the page and its settings exist only where the dock does.
pub(crate) fn search_on(query: &str, compositor: &str, dock: bool) -> Vec<SearchResult> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(f32, SearchResult)> = Vec::new();
    for &(id, section, label, keywords) in INDEX {
        if id == "wayland-window-decorations" && compositor != "Wayland" {
            continue;
        }
        if section == Section::AgentDock && !dock {
            continue;
        }
        if let Some(s) = score(&needle, label, keywords) {
            scored.push((
                s,
                SearchResult {
                    section,
                    setting: Some(id),
                    label,
                },
            ));
        }
    }
    for section in Section::ALL {
        if section == Section::AgentDock && !dock {
            continue;
        }
        let keywords = format!("{} {}", section.description(), section.keywords());
        if let Some(s) = score(&needle, section.label(), &keywords) {
            scored.push((
                s + 0.5,
                SearchResult {
                    section,
                    setting: None,
                    label: section.label(),
                },
            ));
        }
    }
    scored.sort_by(|a, b| {
        a.0.total_cmp(&b.0)
            .then_with(|| a.1.label.to_lowercase().cmp(&b.1.label.to_lowercase()))
    });
    scored.into_iter().take(8).map(|(_, r)| r).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_dock_page_is_searchable_only_where_the_dock_exists() {
        for query in ["agent dock", "dock edge", "reset position", "size"] {
            let on = search_on(query, "X11", true);
            assert!(
                on.iter().any(|r| r.section == Section::AgentDock),
                "{query}: found where the dock exists"
            );
            assert!(
                search_on(query, "X11", false)
                    .iter()
                    .all(|r| r.section != Section::AgentDock),
                "{query}: hidden where it does not"
            );
        }
        // The Seats row is found by its own name and its words, and only where
        // the dock exists.
        for query in ["seats", "seat", "agent dock seats"] {
            let found = search_on(query, "X11", true);
            assert!(
                found
                    .iter()
                    .any(|r| r.section == Section::AgentDock
                        && r.setting == Some("agent-dock-monos")),
                "{query}: {found:?}"
            );
            assert!(
                search_on(query, "X11", false)
                    .iter()
                    .all(|r| r.setting != Some("agent-dock-monos")),
                "{query}: hidden where the dock does not exist"
            );
        }
        let page = search_on("agent dock", "X11", true)
            .into_iter()
            .find(|r| r.setting.is_none() && r.section == Section::AgentDock)
            .expect("the page itself");
        assert_eq!(page.label, "Agent Dock");
        // The test platform has no dock window layer, like Windows and Linux.
        assert_eq!(
            search("agent dock", "X11")
                .iter()
                .any(|r| r.section == Section::AgentDock),
            crate::agent_dock::platform::platform().supported()
        );
    }
    #[test]
    fn auto_resume_is_a_chat_setting_found_by_its_words() {
        for query in ["auto resume", "usage limit", "resume"] {
            assert!(
                search(query, "Wayland")
                    .iter()
                    .any(|r| r.section == Section::Chat
                        && r.setting == Some("auto-resume-usage-limit")),
                "{query}"
            );
        }
    }

    #[test]
    fn wayland_decorations_are_searchable_only_on_wayland() {
        for query in ["Wayland", "window decorations", "compositor", "title bar"] {
            let results = search(query, "Wayland");
            let result = results
                .iter()
                .find(|r| r.setting == Some("wayland-window-decorations"))
                .unwrap();
            assert_eq!(result.section, Section::Appearance);
            for compositor in ["X11", "Headless", ""] {
                assert!(
                    search(query, compositor)
                        .iter()
                        .all(|r| r.setting != Some("wayland-window-decorations"))
                );
            }
        }
    }

    #[test]
    fn rows_win_their_own_name_and_shared_appearance_rows_are_searchable() {
        let results = search("theme", "Wayland");
        assert_eq!(results[0].setting, Some("theme"));
        assert_eq!(results[1].setting, Some("workspace-theme"));
        assert!(
            search("hue", "Wayland")
                .iter()
                .any(|r| r.setting == Some("hue"))
        );
        assert!(
            search("workspace theme", "Wayland")
                .iter()
                .any(|r| r.setting == Some("workspace-theme"))
        );
        let clickup = search("clickup", "Wayland");
        assert!(
            clickup
                .iter()
                .any(|r| r.section == Section::Inbox && r.setting == Some("clickup")),
            "{clickup:?}"
        );
        assert!(
            search("spaces", "Wayland")
                .iter()
                .any(|r| r.setting == Some("clickup"))
        );
        assert!(
            Section::Inbox.keywords().contains("clickup"),
            "section keywords"
        );
        for query in ["session surface", "terminal", "tui"] {
            assert!(
                search(query, "Wayland").iter().any(
                    |r| r.section == Section::Providers && r.setting == Some("session-surface")
                ),
                "{query}"
            );
        }
        let pages = search("archive", "Wayland");
        assert!(
            pages
                .iter()
                .any(|r| r.section == Section::Archive && r.setting.is_none())
        );
    }
}
