//! One file per Settings page, each a port of its SettingsView.tsx function.
mod agent_dock;
mod appearance;
mod archive;
mod chat;
mod chief;
mod cloud;
mod cloud_auto_stop;
pub(super) mod cloud_backends;
pub(super) mod cloud_docker;
mod connections;
mod desktop_peers;
mod general;
mod import;
mod inbox;
mod keybindings;
pub(super) mod mcp;
pub(super) mod mcp_row;
pub(super) mod mobile;
mod monos;
mod providers;
mod skills;
mod ticket_scoring;
mod web_activity;
pub(super) mod web_app;
mod worktrees;

pub(super) use appearance::parse_hex;
pub(crate) use appearance::{ACCENTS, swatch};
pub(super) use cloud::CloudState;
#[cfg(test)]
pub(super) use cloud::Load as CloudLoad;
pub(super) use connections::ConnectionsState;
pub(super) use desktop_peers::PeersState;
pub(super) use import::ImportState;
pub(crate) use keybindings::command_shortcut;
pub(super) use mobile::MobileState;
pub(super) use monos::EMOJI_LIBRARY;
pub(super) use ticket_scoring::ScoringState;
pub(super) use web_app::WebAppState;

use super::{Section, SettingsView};
use gpui::{AnyElement, Context, Window};

impl SettingsView {
    pub(super) fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match self.section {
            Section::General => self.general_page(cx),
            Section::Connections => {
                // Settings → Connections holds the machines and the web app.
                let mut page = self.connections_page(cx);
                page.extend(self.web_app_page(cx));
                page.extend(self.desktop_peers_page(cx));
                page
            }
            Section::Appearance => self.appearance_page(window, cx),
            Section::Keybindings => self.keybindings_page(cx),
            Section::Chat => self.chat_page(cx),
            Section::Providers => self.providers_page(cx),
            Section::Mcp => self.mcp_page(cx),
            Section::Skills => self.skills_page(cx),
            Section::Monos => self.monos_page(cx),
            Section::Chief => self.chief_page(cx),
            Section::Inbox => self.inbox_page(cx),
            Section::Archive => self.archive_page(cx),
            Section::Worktrees => self.worktrees_page(cx),
            Section::Cloud => self.cloud_page(cx),
            Section::AgentDock => self.agent_dock_page(window, cx),
            Section::Import => self.import_page(cx),
        }
    }
}
