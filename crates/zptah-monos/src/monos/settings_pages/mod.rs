//! The Monos, Chief and Agent Dock pages of Settings. `zptah-settings` is a sibling of this crate,
//! so it cannot call them: `register` hands each page to the `SettingsPages` registry in the base
//! layer and Settings looks it up by section when the page is shown.
mod chief;
mod monos;

use crate::settings_pages::{SettingsPage, SettingsPages};
use gpui::App;

/// Registers the three pages. The shell calls it before Settings can open; a second call just
/// replaces the same entries.
pub fn register(cx: &mut App) {
    use crate::prefs::Section;
    for page in [
        SettingsPage {
            section: Section::Monos,
            render: monos::monos_page,
        },
        SettingsPage {
            section: Section::Chief,
            render: chief::chief_page,
        },
        SettingsPage {
            section: Section::AgentDock,
            render: crate::agent_dock::settings_page::agent_dock_page,
        },
    ] {
        SettingsPages::register(cx, page);
    }
}
