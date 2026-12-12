//! AdvancedPage: experimental switches, platform rows and the Monoptah import. The rows lived on
//! Providers and Appearance, and the import had a page of its own.
use crate::settings::SettingsView;
use gpui::{AnyElement, Context};

impl SettingsView {
    pub(super) fn advanced_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = self.prefs.clone();
        let experimental = vec![
            self.row(Some("claude-entrypoint"),true,"Identify as zptah to Claude (experimental)",Some("Report zptah as the client instead of the default sdk-cli, which community tests show uses the 5-hour limit up to ~2x faster. Anthropic hasn't confirmed this or whether relabeling is allowed. Applies to new sessions.".into()),vec![self.toggle("claude-entrypoint","Identify as zptah to Claude",p.claude_entrypoint,false,cx,|this,on,cx|this.update(cx,|p|p.claude_entrypoint=on))]),
            self.row(Some("claude-hooks"),false,"Claude Code hooks",Some("Run your configured Claude Code hooks. Off disables all of them, including project hooks, in chat sessions and in the cloud. It applies on the next turn.".into()),vec![self.toggle("claude-hooks","Claude Code hooks",p.claude_hooks,false,cx,|this,on,cx|this.update(cx,|p|p.claude_hooks=on))]),
            self.row(Some("compact-window"),false,"Claude auto-compact window",Some("Where Claude Code compacts a conversation: near 400K tokens (its own default on 1M models) or only near the full 1M window. A session or a Mono can pick its own. It applies on the next turn.".into()),vec![self.segmented("compact-window","Claude auto-compact window",p.compact_window.id(),&[("standard","400K"),("full","1M")],cx,|this,value,cx|if let Some(value)=monocode_core::context::CompactWindow::from_id(value){this.update(cx,|p|p.compact_window=value)})]),
            self.row(Some("idle-agents"),false,"Keep idle agents ready",Some("Keep up to this many idle agents running for faster follow-ups. Uses additional memory.".into()),vec![self.segmented("idle-agents","Keep idle agents ready",&p.idle_agents.to_string(),&[("0","None"),("1","1"),("2","2"),("3","3"),("5","5")],cx,|this,value,cx|if let Ok(value)=value.parse(){this.update(cx,|p|p.idle_agents=value)})]),
        ];
        let mut page = vec![
            self.group(
                Some("experimental"),
                true,
                "Experimental",
                Some(
                    "Switches that change how zptah talks to agents. They may change or go away."
                        .into(),
                ),
                None,
                experimental,
            ),
            self.hooks_group(),
        ];
        #[allow(unused_mut)]
        let mut platform = Vec::new();
        #[cfg(target_os = "linux")]
        if cx.compositor_name() == "Wayland" {
            platform.push(self.row(
                Some("wayland-window-decorations"),
                true,
                "Wayland window decorations",
                Some("Show compositor decorations. zptah's title bar stays visible.".into()),
                vec![self.toggle(
                    "wayland-window-decorations",
                    "Wayland window decorations",
                    p.wayland_window_decorations,
                    false,
                    cx,
                    |this, on, cx| this.update(cx, |p| p.wayland_window_decorations = on),
                )],
            ));
        }
        if !platform.is_empty() {
            page.push(self.group(Some("platform"), false, "Platform", None, None, platform));
        }
        // The Monoptah import is offered while there is data to import (or an import waits for the
        // restart), as the rail page was.
        if self.import.visible() {
            page.extend(self.import_page(cx));
        }
        page
    }

    /// Read-only list of the hooks Claude Code would run for the selected project and account.
    fn hooks_group(&self) -> AnyElement {
        let hooks = &self.discovery.hooks;
        let rows: Vec<AnyElement> = if hooks.is_empty() {
            vec![self.row(
                None,
                true,
                if self.discovery_loading {
                    "Loading hooks"
                } else {
                    "No hooks found"
                },
                None,
                vec![],
            )]
        } else {
            hooks
                .iter()
                .enumerate()
                .map(|(ix, hook)| {
                    let label = match &hook.matcher {
                        Some(matcher) => format!("{} · {matcher}", hook.event),
                        None => hook.event.clone(),
                    };
                    let scope = hook_scope_label(hook);
                    let detail = if hook.command.is_empty() {
                        format!("{scope} · {}", hook.kind)
                    } else {
                        format!("{scope} · {}", hook.command)
                    };
                    self.row(None, ix == 0, label, Some(detail.into()), vec![])
                })
                .collect()
        };
        self.group(
            Some("claude-hooks-list"),
            false,
            "Claude Code hooks in use",
            Some("Read-only. Turning off Claude Code hooks above disables all of these. Edit them in the files named here.".into()),
            None,
            rows,
        )
    }
}

fn hook_scope_label(hook: &monocode_core::claude_hooks::HookEntry) -> String {
    match hook.scope.as_str() {
        "managed" => "Managed".into(),
        "account" => "Account settings".into(),
        "project" => "Project .claude/settings.json".into(),
        "local" => "Project .claude/settings.local.json".into(),
        "plugin" => format!("Plugin {}", hook.plugin.as_deref().unwrap_or("hooks")),
        other => other.into(),
    }
}
