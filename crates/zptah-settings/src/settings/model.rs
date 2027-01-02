//! Port of src/features/settings/model/settings.ts: the pages, their rail
//! groups and the index Settings search jumps through.
pub use crate::prefs::Section;

pub(crate) const GROUPS: [(&str, &[Section]); 7] = [
    (
        "General",
        &[
            Section::General,
            Section::Appearance,
            Section::Keybindings,
            Section::Privacy,
        ],
    ),
    (
        "Agents & models",
        &[
            Section::Providers,
            Section::Chat,
            Section::Mcp,
            Section::Skills,
        ],
    ),
    ("Monos", &[Section::Monos, Section::Chief, Section::Vault]),
    ("Browser", &[Section::SiteAdapters, Section::TrustedSites]),
    (
        "Workspace & projects",
        &[Section::Editor, Section::Projects],
    ),
    (
        "Connect",
        &[Section::Remote, Section::Devices, Section::Integrations],
    ),
    ("Advanced", &[Section::Advanced]),
];

/// SETTINGS_INDEX: (id, section, label, keywords).
pub(crate) const INDEX: &[(&str, Section, &str, &str)] = &[
    (
        "usage-stats",
        Section::Privacy,
        "Share anonymous usage",
        "privacy statistics analytics telemetry tracking opt in",
    ),
    (
        "usage-preview",
        Section::Privacy,
        "See what is sent",
        "privacy payload data pending events",
    ),
    (
        "remote-machines",
        Section::Remote,
        "My machines",
        "your machines connections ssh remote connect host server environment",
    ),
    (
        "web-app",
        Section::Devices,
        "Web app",
        "browser pair paired devices passkey phone remote control web link",
    ),
    (
        "desktop-peers",
        Section::Devices,
        "Desktop peers",
        "another desktop computer read status commands pair sync peer",
    ),
    (
        "docker-sandbox",
        Section::Remote,
        "Docker Sandbox",
        "sbx sandbox docker accounts auto-stop cost idle backend",
    ),
    (
        "codespaces",
        Section::Remote,
        "GitHub Codespaces",
        "codespace github gh auto-stop cost idle backend",
    ),
    (
        "cloud-backends",
        Section::Remote,
        "Cloud sign-ins",
        "cloud codespace sandbox docker account token gh backend workspaces",
    ),
    (
        "cloud-kit",
        Section::Remote,
        "Cloud defaults",
        "claude setup cloud kit copy skills mcp plugins instructions secrets new workspaces",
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
        "project-settings",
        Section::Projects,
        "Project settings",
        "project appearance cloud git identity theme dialog open each project",
    ),
    (
        "project-worktrees",
        Section::Projects,
        "Worktrees",
        "worktree git branch working copy create delete manage project",
    ),
    (
        "archive",
        Section::Projects,
        "Archive",
        "archived conversations projects unarchive restore delete hidden",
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
        Section::Editor,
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
        "search-panel",
        Section::General,
        "Search as command panel",
        "floating panel palette spotlight page tab command search",
    ),
    (
        "close-to-tray",
        Section::General,
        "Close to tray",
        "windows system tray hide window quit background keep running",
    ),
    (
        "today-rollover",
        Section::General,
        "Work day starts at",
        "today day rollover midnight morning late night",
    ),
    (
        "working-agents",
        Section::Editor,
        "Working agents",
        "live running sessions rail card",
    ),
    (
        "action-opens-terminal",
        Section::Editor,
        "Show terminal for actions",
        "terminal actions commands run script dock background",
    ),
    (
        "terminal-placement",
        Section::Editor,
        "Terminal placement",
        "terminal placement dock bottom side right panel title bar tab shell focused layout",
    ),
    (
        "file-tabs",
        Section::Editor,
        "File tabs",
        "editor open top workspace normal session pane beside chat",
    ),
    (
        "file-word-wrap",
        Section::Editor,
        "Word wrap",
        "files editor long lines horizontal scroll wrapping",
    ),
    (
        "tab-animations",
        Section::Appearance,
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
        Section::Advanced,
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
        Section::Editor,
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
        Section::Appearance,
        "Composer mascot",
        "runner animation coin fun",
    ),
    (
        "format-on-save",
        Section::Editor,
        "Format on save",
        "prettier quotes editor files save format",
    ),
    (
        "inline-blame",
        Section::Editor,
        "Inline blame",
        "git blame author line editor code review annotation history",
    ),
    (
        "diff-view",
        Section::Editor,
        "Diff view",
        "unified editor review code review changes working tree",
    ),
    (
        "empty-session",
        Section::Appearance,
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
        Section::Advanced,
        "Claude Code hooks",
        "pretooluse settings.json block command notification",
    ),
    (
        "claude-entrypoint",
        Section::Advanced,
        "Identify as zptah to Claude",
        "entrypoint sdk-cli label usage limit 5-hour window rate experimental",
    ),
    (
        "compact-window",
        Section::Advanced,
        "Claude auto-compact window",
        "context compact compaction 400k 1m threshold tokens meter",
    ),
    (
        "idle-agents",
        Section::Advanced,
        "Keep idle agents ready",
        "memory ram cpu performance process warm park background",
    ),
    (
        "project-notifications",
        Section::General,
        "Project notifications",
        "inbox mute resume sounds banners reminders categories per project notifications",
    ),
    (
        "github",
        Section::Integrations,
        "GitHub",
        "gh cli connect pull request sign in",
    ),
    (
        "gitlab",
        Section::Integrations,
        "GitLab",
        "token self-managed merge request connect",
    ),
    (
        "azuredevops",
        Section::Integrations,
        "ADO",
        "azure devops boards repos pull request pat organization connect",
    ),
    (
        "jira",
        Section::Integrations,
        "Jira",
        "atlassian cloud site email api token issues projects connect",
    ),
    (
        "clickup",
        Section::Integrations,
        "ClickUp",
        "api token tasks spaces workspace connect",
    ),
    (
        "linear",
        Section::Integrations,
        "Linear",
        "api key issues teams connect",
    ),
    (
        "slack",
        Section::Integrations,
        "Slack",
        "slack bot token socket mode dot chatgpt messages threads watches connect",
    ),
    (
        "mono-menu-bar-icon",
        Section::Monos,
        "Menu bar icon",
        "macos menu bar tray status icon quick composer chat mono",
    ),
    (
        "agent-dock",
        Section::Monos,
        "Show Agent Dock",
        "dock seats monos edge tray menu bar floating",
    ),
    (
        "agent-dock-display",
        Section::Monos,
        "Agent Dock display",
        "dock screen monitor main window follow",
    ),
    (
        "agent-dock-edge",
        Section::Monos,
        "Agent Dock edge",
        "dock side left right screen",
    ),
    (
        "agent-dock-size",
        Section::Monos,
        "Agent Dock size",
        "dock scale bigger smaller seats",
    ),
    (
        "agent-dock-autohide",
        Section::Monos,
        "Agent Dock auto-hide",
        "dock hide tuck edge hover pointer away",
    ),
    (
        "agent-dock-reset",
        Section::Monos,
        "Reset Agent Dock position",
        "reset position dock move drag default middle",
    ),
    (
        "agent-dock-monos",
        Section::Monos,
        "Agent Dock seats",
        "seats seat monos mono list sidebar",
    ),
    (
        "show-archived",
        Section::Projects,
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
/// `import` is whether Monoptah data can be imported now: the Import card of Advanced exists
/// only then.
pub(crate) fn search(query: &str, compositor: &str, import: bool) -> Vec<SearchResult> {
    search_with(
        query,
        compositor,
        crate::prefs::dock::window_layer_supported(),
        std::env::consts::OS,
        import,
    )
}

/// Rows that exist on one operating system only.
fn row_hidden_on(id: &str, os: &str) -> bool {
    match id {
        "close-to-tray" => os != "windows",
        "mono-menu-bar-icon" => os != "macos",
        _ => false,
    }
}

/// The rows of the Agent Dock card of Monos: they exist only where the dock does.
fn is_dock_row(id: &str) -> bool {
    id.starts_with("agent-dock")
}

/// What finds the Monos page for the dock, on a system that has one.
const DOCK_WORDS: &str = "agent dock edge seats floating beta tray menu bar";

/// What finds Advanced for the Monoptah import, while there is data to import.
const IMPORT_WORDS: &str = "import monoptah migrate copy move transfer data";

/// `search_with` as tests ask it: nothing to import.
#[cfg(test)]
pub(crate) fn search_on(query: &str, compositor: &str, dock: bool, os: &str) -> Vec<SearchResult> {
    search_with(query, compositor, dock, os, false)
}

/// `search` with the Agent Dock gate and the operating system given, so Linux tests can see
/// every answer: the dock card exists only where the dock does, and a few rows on one system.
pub(crate) fn search_with(
    query: &str,
    compositor: &str,
    dock: bool,
    os: &str,
    import: bool,
) -> Vec<SearchResult> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(f32, SearchResult)> = Vec::new();
    for &(id, section, label, keywords) in INDEX {
        if id == "wayland-window-decorations" && compositor != "Wayland" {
            continue;
        }
        if (is_dock_row(id) && !dock) || row_hidden_on(id, os) {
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
        // The Agent Dock is a card of Monos, so its words belong to the page only where it exists.
        let dock_words = if section == Section::Monos && dock {
            DOCK_WORDS
        } else {
            ""
        };
        let import_words = if section == Section::Advanced && import {
            IMPORT_WORDS
        } else {
            ""
        };
        let keywords = format!(
            "{} {} {dock_words} {import_words}",
            section.description(),
            section.keywords()
        );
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
    fn the_agent_dock_card_is_searchable_only_where_the_dock_exists() {
        let dock_rows = |found: &[SearchResult]| {
            found
                .iter()
                .any(|r| r.section == Section::Monos && r.setting.is_some_and(is_dock_row))
        };
        for query in ["agent dock", "dock edge", "reset position", "size"] {
            let on = search_on(query, "X11", true, "macos");
            assert!(dock_rows(&on), "{query}: found where the dock exists");
            assert!(
                !dock_rows(&search_on(query, "X11", false, "macos")),
                "{query}: hidden where it does not"
            );
        }
        // The Seats row is found by its own name and its words, and only where
        // the dock exists.
        for query in ["seats", "seat", "agent dock seats"] {
            let found = search_on(query, "X11", true, "macos");
            assert!(
                found
                    .iter()
                    .any(|r| r.section == Section::Monos && r.setting == Some("agent-dock-monos")),
                "{query}: {found:?}"
            );
            assert!(
                search_on(query, "X11", false, "macos")
                    .iter()
                    .all(|r| r.setting != Some("agent-dock-monos")),
                "{query}: hidden where the dock does not exist"
            );
        }
        // The Monos page itself answers "agent dock" only where the dock exists.
        let page = |dock: bool| {
            search_on("agent dock", "X11", dock, "macos")
                .into_iter()
                .any(|r| r.setting.is_none() && r.section == Section::Monos)
        };
        assert!(page(true));
        assert!(!page(false));
        // No dock row is left on a page of its own.
        for (id, section, ..) in INDEX {
            if is_dock_row(id) {
                assert_eq!(*section, Section::Monos, "{id}");
            }
        }
        // The test platform has no dock window layer, like Windows and Linux.
        assert_eq!(
            dock_rows(&search("agent dock", "X11", false)),
            crate::prefs::dock::window_layer_supported()
        );
    }
    #[test]
    fn projects_advanced_and_integrations_hold_the_rows_that_moved() {
        let row = |id: &str| INDEX.iter().find(|(row, ..)| *row == id).unwrap().1;
        for (id, section) in [
            ("project-settings", Section::Projects),
            ("project-worktrees", Section::Projects),
            ("archive", Section::Projects),
            ("show-archived", Section::Projects),
            ("claude-hooks", Section::Advanced),
            ("claude-entrypoint", Section::Advanced),
            ("idle-agents", Section::Advanced),
            ("compact-window", Section::Advanced),
            ("wayland-window-decorations", Section::Advanced),
            ("project-notifications", Section::General),
            ("github", Section::Integrations),
            ("linear", Section::Integrations),
        ] {
            assert_eq!(row(id), section, "{id}");
        }
        let hit = |query: &str, section: Section, setting: Option<&str>| {
            let found = search_on(query, "Wayland", true, "macos");
            assert!(
                found
                    .iter()
                    .any(|r| r.section == section && r.setting == setting),
                "{query}: {found:?}"
            );
        };
        // The old page names find the new pages and rows.
        hit("inbox", Section::Integrations, None);
        hit("inbox", Section::General, Some("project-notifications"));
        hit("archive", Section::Projects, Some("archive"));
        hit("worktrees", Section::Projects, Some("project-worktrees"));
        // The import words find Advanced only while Monoptah data can be imported.
        let import_hit = |import: bool| {
            search_with("monoptah", "X11", true, "macos", import)
                .iter()
                .any(|r| r.section == Section::Advanced && r.setting.is_none())
        };
        assert!(import_hit(true));
        assert!(!import_hit(false));
        hit("experimental", Section::Advanced, None);
        hit("integrations", Section::Integrations, None);
        hit(
            "project settings",
            Section::Projects,
            Some("project-settings"),
        );
        hit("hooks", Section::Advanced, Some("claude-hooks"));
        hit("idle agents", Section::Advanced, Some("idle-agents"));
        assert_eq!(Section::Integrations.label(), "Integrations");
        assert_eq!(Section::Integrations.id(), "integrations");
    }
    #[test]
    fn editor_and_terminal_rows_are_found_on_their_new_page() {
        let hit = |query: &str, section: Section, setting: Option<&str>| {
            let found = search(query, "X11", false);
            assert!(
                found
                    .iter()
                    .any(|r| r.section == section && r.setting == setting),
                "{query}: {found:?}"
            );
        };
        hit("editor", Section::Editor, None);
        hit("terminal", Section::Editor, None);
        hit("code review", Section::Editor, Some("diff-view"));
        hit("diff", Section::Editor, Some("diff-view"));
        hit("files", Section::Editor, Some("format-on-save"));
        hit("blame", Section::Editor, Some("inline-blame"));
        hit(
            "terminal placement",
            Section::Editor,
            Some("terminal-placement"),
        );
        hit("excluded", Section::Editor, Some("show-excluded-files"));
        hit("word wrap", Section::Editor, Some("file-word-wrap"));
        hit("notes", Section::Editor, Some("notes"));
        hit("working agents", Section::Editor, Some("working-agents"));
        hit(
            "tab animations",
            Section::Appearance,
            Some("tab-animations"),
        );
        hit("mascot", Section::Appearance, Some("composer-mascot"));
        hit("empty session", Section::Appearance, Some("empty-session"));
        // The rows left their old pages.
        for (id, old) in [
            ("format-on-save", Section::Chat),
            ("diff-view", Section::Chat),
            ("file-tabs", Section::General),
            ("notes", Section::General),
            ("show-excluded-files", Section::Appearance),
            ("composer-mascot", Section::Chat),
        ] {
            let row = INDEX.iter().find(|(row, ..)| *row == id).unwrap();
            assert_ne!(row.1, old, "{id}");
        }
        assert_eq!(Section::Keybindings.label(), "Keyboard shortcuts");
        assert_eq!(Section::Keybindings.id(), "keybindings");
        hit("keyboard shortcuts", Section::Keybindings, None);
    }

    #[test]
    fn providers_is_labelled_providers_and_accounts_and_found_by_its_old_name() {
        assert_eq!(Section::Providers.label(), "Providers & accounts");
        assert_eq!(Section::Providers.id(), "providers");
        for query in ["providers", "providers & accounts"] {
            assert!(
                search(query, "X11", false)
                    .iter()
                    .any(|r| r.section == Section::Providers && r.setting.is_none()),
                "{query}"
            );
        }
    }

    #[test]
    fn auto_resume_is_a_chat_setting_found_by_its_words() {
        for query in ["auto resume", "usage limit", "resume"] {
            assert!(
                search(query, "Wayland", false)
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
            let results = search(query, "Wayland", false);
            let result = results
                .iter()
                .find(|r| r.setting == Some("wayland-window-decorations"))
                .unwrap();
            assert_eq!(result.section, Section::Advanced);
            for compositor in ["X11", "Headless", ""] {
                assert!(
                    search(query, compositor, false)
                        .iter()
                        .all(|r| r.setting != Some("wayland-window-decorations"))
                );
            }
        }
    }

    #[test]
    fn rows_win_their_own_name_and_shared_appearance_rows_are_searchable() {
        let results = search("theme", "Wayland", false);
        assert_eq!(results[0].setting, Some("theme"));
        assert_eq!(results[1].setting, Some("workspace-theme"));
        assert!(
            search("hue", "Wayland", false)
                .iter()
                .any(|r| r.setting == Some("hue"))
        );
        assert!(
            search("workspace theme", "Wayland", false)
                .iter()
                .any(|r| r.setting == Some("workspace-theme"))
        );
        let clickup = search("clickup", "Wayland", false);
        assert!(
            clickup
                .iter()
                .any(|r| r.section == Section::Integrations && r.setting == Some("clickup")),
            "{clickup:?}"
        );
        assert!(
            search("spaces", "Wayland", false)
                .iter()
                .any(|r| r.setting == Some("clickup"))
        );
        assert!(
            Section::Integrations.keywords().contains("jira"),
            "section keywords"
        );
        // The removed terminal mode leaves no search entry behind.
        for query in ["session surface", "tui"] {
            assert!(
                !search(query, "Wayland", false)
                    .iter()
                    .any(|r| r.section == Section::Providers),
                "{query}"
            );
        }
        let pages = search("archive", "Wayland", false);
        assert!(
            pages
                .iter()
                .any(|r| r.section == Section::Projects && r.setting.is_none())
        );
    }

    #[test]
    fn connect_and_cloud_settings_are_searchable() {
        let hit = |query: &str, section: Section, setting: Option<&str>| {
            let found = search_on(query, "X11", true, "macos");
            assert!(
                found
                    .iter()
                    .any(|r| r.section == section && r.setting == setting),
                "{query}: {found:?}"
            );
        };
        hit("cloud", Section::Remote, None);
        hit("claude setup", Section::Remote, Some("cloud-kit"));
        hit("cloud sign-ins", Section::Remote, Some("cloud-backends"));
        hit("docker sandbox", Section::Remote, Some("docker-sandbox"));
        hit("codespace", Section::Remote, Some("codespaces"));
        hit("cloud defaults", Section::Remote, Some("cloud-kit"));
        hit("web app", Section::Devices, Some("web-app"));
        hit("desktop peers", Section::Devices, Some("desktop-peers"));
        hit("connections", Section::Remote, None);
        hit("connections", Section::Devices, None);
        hit("command panel", Section::General, Some("search-panel"));
        // The old page names still find their pages and rows.
        hit("integrations", Section::Integrations, None);
        hit("remote", Section::Remote, None);
    }

    #[test]
    fn cloud_and_connections_are_not_pages_and_the_rail_has_seven_groups() {
        let names: Vec<_> = GROUPS.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                "General",
                "Agents & models",
                "Monos",
                "Browser",
                "Workspace & projects",
                "Connect",
                "Advanced"
            ]
        );
        let group = |name: &str| GROUPS.iter().find(|(n, _)| *n == name).unwrap().1;
        assert_eq!(
            group("Connect"),
            [Section::Remote, Section::Devices, Section::Integrations]
        );
        assert_eq!(
            group("Monos"),
            [Section::Monos, Section::Chief, Section::Vault]
        );
        assert_eq!(
            group("Browser"),
            [Section::SiteAdapters, Section::TrustedSites]
        );
        assert_eq!(
            group("Workspace & projects"),
            [Section::Editor, Section::Projects]
        );
        assert_eq!(group("Advanced"), [Section::Advanced]);
        for old in ["connections", "cloud"] {
            assert_eq!(Section::resolve(old).unwrap().section, Section::Remote);
        }
        // Every page sits in exactly one rail group.
        for section in Section::ALL {
            let groups = GROUPS
                .iter()
                .filter(|(_, sections)| sections.contains(&section))
                .count();
            assert_eq!(groups, 1, "{section:?}");
        }
    }

    #[test]
    fn platform_rows_are_searchable_only_on_their_system() {
        let find = |query: &str, os: &str, id: &str| {
            search_on(query, "X11", true, os)
                .iter()
                .any(|r| r.setting == Some(id))
        };
        assert!(find("close to tray", "windows", "close-to-tray"));
        assert!(!find("close to tray", "macos", "close-to-tray"));
        assert!(!find("close to tray", "linux", "close-to-tray"));
        assert!(find("menu bar icon", "macos", "mono-menu-bar-icon"));
        assert!(!find("menu bar icon", "windows", "mono-menu-bar-icon"));
    }
}
