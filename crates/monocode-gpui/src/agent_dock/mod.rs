//! The Agent Dock: an always-visible edge dock for the Monos. This step holds
//! only the pure logic (no window, no platform layer, no controller yet).
// The logic is wired in by later steps; until then nothing outside the tests uses it.
#![allow(dead_code)]

pub(crate) mod displays;
pub(crate) mod model;
pub(crate) mod motion;
pub(crate) mod placement;
pub(crate) mod settings;
pub(crate) mod status;
