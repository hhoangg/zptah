//! The Agent Dock preferences live in `prefs::dock`; this module keeps the old paths and the
//! tray label, which needs the dock's strings.
pub(crate) use crate::prefs::dock::*;

/// The id of the tray menu item that toggles the dock (spec section 12). The
/// tray item and the Settings page are shown only when
/// `platform().supported()` says the dock exists on this platform.
pub(crate) const TRAY_ITEM_ID: &str = "agent-dock";

/// The label of the tray item for the current preference.
pub(crate) fn tray_title(shown: bool) -> &'static str {
    if shown {
        super::strings::TRAY_HIDE
    } else {
        super::strings::TRAY_SHOW
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tray_title_follows_the_preference() {
        assert_eq!(tray_title(false), "Show Agent Dock");
        assert_eq!(tray_title(true), "Hide Agent Dock");
        let mut prefs = DockPrefs::default();
        assert!(prefs.toggled());
        prefs.agent_dock = prefs.toggled();
        assert_eq!(tray_title(prefs.agent_dock), "Hide Agent Dock");
        assert!(!prefs.toggled());
    }
}
