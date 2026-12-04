//! Every user-visible string of the dock outside the Settings page (spec 6.3):
//! the four generic status texts, the three menu items and the tray labels.
//! The app has no localization framework, so a later localization is a change
//! to this one module. The status texts come from `DockState` only (spec 13).

/// The generic status lines of the hover card (D9). Never a task title, a
/// question or an error text.
pub(crate) const TEXT_WAITING: &str = "Waiting for you";
pub(crate) const TEXT_FAILED: &str = "Error";
pub(crate) const TEXT_LIMIT: &str = "Usage limit reached";
pub(crate) const TEXT_WORKING: &str = "Working";

/// The right-click menu (D3).
pub(crate) const MENU_OPEN_MAIN_WINDOW: &str = "Open in main window";
pub(crate) const MENU_HIDE_DOCK: &str = "Hide dock";
pub(crate) const MENU_DOCK_SETTINGS: &str = "Dock settings";

/// The tray item that toggles the dock.
pub(crate) const TRAY_SHOW: &str = "Show Agent Dock";
pub(crate) const TRAY_HIDE: &str = "Hide Agent Dock";

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [&str; 9] = [
        TEXT_WAITING,
        TEXT_FAILED,
        TEXT_LIMIT,
        TEXT_WORKING,
        MENU_OPEN_MAIN_WINDOW,
        MENU_HIDE_DOCK,
        MENU_DOCK_SETTINGS,
        TRAY_SHOW,
        TRAY_HIDE,
    ];

    #[test]
    fn the_strings_are_plain_text_without_dashes_or_trailing_spaces() {
        for text in &ALL {
            assert!(!text.is_empty());
            assert!(
                !text.contains('\u{2014}') && !text.contains('\u{2013}'),
                "{text}"
            );
            assert_eq!(text.trim(), *text);
        }
    }

    #[test]
    fn the_menu_has_the_three_texts_of_the_spec() {
        assert_eq!(MENU_OPEN_MAIN_WINDOW, "Open in main window");
        assert_eq!(MENU_HIDE_DOCK, "Hide dock");
        assert_eq!(MENU_DOCK_SETTINGS, "Dock settings");
    }
}
