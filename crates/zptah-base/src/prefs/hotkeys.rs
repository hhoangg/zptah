//! The pure part of the Mono shortcuts that Settings > Keybindings also needs: the command name,
//! the default modifiers and the parsing of the stored modifiers. The preference stores only the
//! modifiers (for example `ctrl-alt`); `monos::hotkeys` keeps the roster side (digits, menu
//! masks, press handling) and re-exports these items.
use std::collections::HashMap;

/// The Keybindings row and the key of its preference.
pub const COMMAND: &str = "Mono: Open 1-9";
pub const DEFAULT_MODIFIERS: &str = "ctrl-alt";

/// The modifiers in one fixed order, or `None` when the text is not a set of
/// distinct modifiers that includes ctrl, alt or cmd (shift alone would hijack
/// typing `!`, `@`, `#` in every app).
pub fn canonical(modifiers: &str) -> Option<String> {
    let mut seen = [false; 4];
    for part in modifiers.split('-') {
        let slot = ["ctrl", "alt", "shift", "cmd"]
            .iter()
            .position(|name| *name == part)?;
        if std::mem::replace(&mut seen[slot], true) {
            return None;
        }
    }
    let parts: Vec<_> = ["ctrl", "alt", "shift", "cmd"]
        .iter()
        .zip(seen)
        .filter_map(|(name, on)| on.then_some(*name))
        .collect();
    (seen[0] || seen[1] || seen[3]).then(|| parts.join("-"))
}

/// The modifiers the user's preferences select: the default when unset or
/// unreadable, `None` once they disabled the shortcut.
pub fn modifiers(keybindings: &HashMap<String, Option<String>>) -> Option<String> {
    match keybindings.get(COMMAND) {
        None => Some(DEFAULT_MODIFIERS.into()),
        Some(None) => None,
        Some(Some(value)) => Some(canonical(value).unwrap_or_else(|| DEFAULT_MODIFIERS.into())),
    }
}

/// The modifiers held in a recorded keystroke; `None` when none of ctrl, alt
/// or cmd is held.
pub fn from_modifiers(held: &gpui::Modifiers) -> Option<String> {
    let mut parts = Vec::new();
    if held.control {
        parts.push("ctrl");
    }
    if held.alt {
        parts.push("alt");
    }
    if held.shift {
        parts.push("shift");
    }
    if held.platform {
        parts.push("cmd");
    }
    canonical(&parts.join("-"))
}

/// The shortcut string for one digit, as the hotkey parser reads it.
pub fn shortcut(modifiers: &str, digit: u8) -> String {
    format!("{modifiers}-{digit}")
}
