//! The Monos, Chief and Site adapters pages of Settings (the Agent Dock is a card of the Monos page).
//! `zptah-settings` is a sibling of this crate,
//! so it cannot call them: `register` hands each page to the `SettingsPages` registry in the base
//! layer and Settings looks it up by section when the page is shown.
mod ardia_profiles;
mod chief;
mod monos;
mod site_adapters;
mod trusted_sites;

use crate::settings_pages::{SettingsPage, SettingsPages};
use gpui::App;

/// Registers the pages. The shell calls it before Settings can open; a second call just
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
            section: Section::ArdiaProfiles,
            render: ardia_profiles::ardia_profiles_page,
        },
        SettingsPage {
            section: Section::SiteAdapters,
            render: site_adapters::site_adapters_page,
        },
        SettingsPage {
            section: Section::TrustedSites,
            render: trusted_sites::trusted_sites_page,
        },
    ] {
        SettingsPages::register(cx, page);
    }
}
