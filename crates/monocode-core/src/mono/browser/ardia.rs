//! Mono Browser on Ardia: the `ardia` command as the gate's upstream. Design:
//! `docs/superpowers/specs/2026-11-27-ardia-browser.md`.
//!
//! * [`runner`]: the one place a process starts, behind [`runner::Runner`] so tests replay the
//!   recorded replies in `fixtures/`.
//! * [`platform`]: finding, starting, quitting and hiding the Ardia application, behind a trait.
//! * [`controller`]: process-wide state (one Ardia per machine): readiness, on-demand launch,
//!   idle quit, who started Ardia, the tabs zptah opened.
//! * [`upstream`]: [`upstream::ArdiaUpstream`], the gate's backend per Mono.
pub mod budget;
pub mod commands;
pub mod controller;
pub mod platform;
pub(super) mod pointer;
pub mod runner;
pub mod shell;
pub mod upstream;

pub use controller::{
    controller, restart_in_background, status, take_down_notices, ArdiaProfile, Controller,
    DownNotice, Health, IdleOutcome, LiveInfo, Owner, Readiness, Report,
};
pub use upstream::{
    browser_working, end_conversation_everywhere, free_conversation_everywhere, ArdiaUpstream,
};

#[cfg(test)]
mod act_tests;
#[cfg(test)]
mod bundled_reads_tests;
#[cfg(test)]
mod commands_tests;
#[cfg(test)]
mod create_profile_tests;
#[cfg(test)]
mod emailed_code_tests;
#[cfg(test)]
mod fake_page;
#[cfg(test)]
mod final_tests;
#[cfg(test)]
mod flow_fix_tests;
#[cfg(test)]
mod flow_tests;
#[cfg(test)]
mod focus_tests;
#[cfg(test)]
mod health_tests;
#[cfg(test)]
mod load_failed_tests;
#[cfg(test)]
mod multi_profile_tests;
#[cfg(test)]
mod nav_asks_tests;
#[cfg(test)]
mod nits_tests;
#[cfg(test)]
mod pointer_tests;
#[cfg(test)]
mod popup_tests;
#[cfg(test)]
mod review2_tests;
#[cfg(test)]
mod review3_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod site_rules_tests;
#[cfg(test)]
mod site_tests;
#[cfg(test)]
mod slack_tab_tests;
#[cfg(test)]
mod tab_book_tests;
#[cfg(test)]
mod tests;
#[cfg(all(test, unix))]
mod unix_tests;
