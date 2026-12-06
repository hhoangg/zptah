//! The preferences model and the plain data around it (the Settings pages as `Section`, the
//! palettes, the shared buttons, the Agent Dock preferences). It sits in the base layer so lower
//! modules can read preferences without depending on the Settings view; `settings` and
//! `agent_dock` re-export what used to live there.
pub(crate) mod buttons;
pub(crate) mod displays;
pub(crate) mod dock;
mod notification_rules;
pub(crate) mod palettes;
pub(crate) mod placement;
mod preferences;
mod section;

pub(crate) use buttons::{RED, primary_button, red, secondary_button};
pub(crate) use notification_rules::{CATEGORIES, path_key, valid_project};
pub(crate) use palettes::{ACCENTS, PALETTES, palette, swatch};
pub(crate) use preferences::{ModelChoice, Preferences, UI_SCALE_PERCENTS};
pub(crate) use section::Section;
