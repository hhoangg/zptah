//! The pure core of the coordinate (pointer) tools: no process, no page, no clock.
//!
//! Everything here is a function of the replies a page or Ardia gave, so it is tested from fixtures
//! and a fake page (design spec `docs/superpowers/specs/2026-12-02-ardia-full-gate.md`, sections 6, 7 and 16).
//!
//! * [`adapter`]: the ONLY place with Ardia pointer syntax and reply parsing (assumed, to verify).
//! * [`scripts`]: the fixed `eval --isolated` scripts the gate sends (they read the DOM only).
//! * [`coord`]: CSS and device points, the per-tab coordinate map.
//! * [`resolve`]: strict parsing of the page's replies, "can the gate tell", identity checks, `g` refs.
//! * [`calibrate`]: the run-time calibration of the coordinate map and the verify-after-move check.
//!
//! The integration (act.rs, the fake page) calls this API later, so parts of it are unused until then.

pub mod adapter;
pub mod calibrate;
pub mod coord;
pub mod resolve;
pub mod scripts;

#[cfg(test)]
mod tests;
