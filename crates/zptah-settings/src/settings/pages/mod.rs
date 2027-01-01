//! One file per Settings page, each a port of its SettingsView.tsx function.
mod advanced;
mod appearance;
mod archive;
mod chat;
mod cloud;
mod cloud_auto_stop;
pub(super) mod cloud_backends;
pub(super) mod cloud_docker;
mod connections;
mod desktop_peers;
mod editor;
mod general;
mod import;
mod inbox;
mod keybindings;
pub(super) mod mcp;
pub(super) mod mcp_row;
pub(super) mod mobile;
mod privacy;
mod projects;
mod providers;
mod registered;
mod skills;
pub(super) mod slack;
pub(super) mod vault;
mod web_activity;
pub(super) mod web_app;
mod worktrees;

pub(super) use appearance::parse_hex;
pub(super) use cloud::CloudState;
#[cfg(test)]
pub(super) use cloud::Load as CloudLoad;
pub(super) use connections::ConnectionsState;
pub(super) use desktop_peers::PeersState;
pub(super) use import::ImportState;
pub use keybindings::command_shortcut;
pub(super) use mobile::MobileState;
pub(super) use slack::SlackState;
pub(super) use vault::VaultState;
pub(super) use web_app::WebAppState;

use super::{Section, SettingsView};
use gpui::{AnyElement, Context, Window};

impl SettingsView {
    pub(super) fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match self.section {
            Section::General => self.general_page(cx),
            Section::Privacy => self.privacy_page(cx),
            // Settings > Remote holds the machines, then what used to be the Cloud page.
            Section::Remote => {
                let mut page = self.connections_page(cx);
                page.extend(self.cloud_page(cx));
                page
            }
            // Settings > Devices holds the screens that reach this desktop.
            Section::Devices => {
                let mut page = self.web_app_page(cx);
                page.extend(self.desktop_peers_page(cx));
                page
            }
            Section::Appearance => self.appearance_page(window, cx),
            Section::Keybindings => self.keybindings_page(cx),
            Section::Chat => self.chat_page(cx),
            Section::Editor => self.editor_page(cx),
            Section::Providers => self.providers_page(cx),
            Section::Mcp => self.mcp_page(cx),
            Section::Skills => self.skills_page(cx),
            Section::Vault => self.vault_page(cx),
            // These pages are drawn by zptah-monos and registered with `SettingsPages`. The Agent
            // Dock is a card of the Monos page, and Site adapters is the page of Browser.
            Section::Monos | Section::Chief | Section::SiteAdapters | Section::TrustedSites => {
                self.registered_page(cx)
            }
            Section::Integrations => self.integrations_page(cx),
            // Settings > Projects holds project settings, worktrees and the archive.
            Section::Projects => self.projects_page(cx),
            // Settings > Advanced holds the experimental rows, platform rows and the import.
            Section::Advanced => self.advanced_page(cx),
        }
    }
}
