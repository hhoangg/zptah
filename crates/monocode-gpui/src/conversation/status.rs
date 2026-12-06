//! Seat status and badge (spec 6.2) and the "failed" signal (6.2.1).
//!
//! Every user-visible status string lives here, and the hover text is built
//! from `DockState` only, so no task title, question or error text can reach
//! the view (privacy, spec section 13).
use std::collections::BTreeSet;

/// What a seat shows, by priority: waiting > failed > limit > working > idle.
/// Unread replies are a badge on top of `Working` or `Idle`, not a state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DockState {
    Waiting,
    Failed,
    Limit,
    Working,
    Idle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Badge {
    /// Amber "!" (waiting).
    Bang,
    /// Red dot (failed).
    RedDot,
    /// Clock (usage limit).
    Clock,
    /// Unread replies, or the Chief's commands waiting for Send. The raw
    /// count; `label` caps the text at 99+.
    Count(u32),
    None,
}

impl Badge {
    /// The text of a count badge, `None` for the other badges.
    pub(crate) fn label(self) -> Option<String> {
        match self {
            Badge::Count(n) if n > 99 => Some("99+".to_string()),
            Badge::Count(n) => Some(n.to_string()),
            _ => None,
        }
    }
}

/// The per-seat flags of spec 6.2. Plain data: no text of any kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SeatFlags {
    pub waiting: bool,
    pub failed: bool,
    pub limit: bool,
    pub working: bool,
    /// Unread replies. For the Chief seat: commands waiting for Send.
    pub count: u32,
}

/// The generic status lines of the hover card (D9). Never a task title, a
/// question or an error text. `agent_dock::strings` re-exports them.
pub(crate) const TEXT_WAITING: &str = "Waiting for you";
pub(crate) const TEXT_FAILED: &str = "Error";
pub(crate) const TEXT_LIMIT: &str = "Usage limit reached";
pub(crate) const TEXT_WORKING: &str = "Working";

pub(crate) fn state_of(flags: SeatFlags) -> DockState {
    if flags.waiting {
        DockState::Waiting
    } else if flags.failed {
        DockState::Failed
    } else if flags.limit {
        DockState::Limit
    } else if flags.working {
        DockState::Working
    } else {
        DockState::Idle
    }
}

/// The badge of a Mono seat. Waiting, failed and limit outrank the unread
/// count; a waiting seat shows "!" and no count.
pub(crate) fn badge_of(state: DockState, unread: u32) -> Badge {
    match state {
        DockState::Waiting => Badge::Bang,
        DockState::Failed => Badge::RedDot,
        DockState::Limit => Badge::Clock,
        DockState::Working | DockState::Idle if unread > 0 => Badge::Count(unread),
        DockState::Working | DockState::Idle => Badge::None,
    }
}

/// The Chief seat: waiting while commands wait for Send (the badge is the
/// count itself), else failed when the Chief chat failed (6.2.1 rules a to c,
/// computed by the caller), else idle.
pub(crate) fn chief_status(commands_waiting: u32, failed: bool) -> (DockState, Badge) {
    if commands_waiting > 0 {
        (DockState::Waiting, Badge::Count(commands_waiting))
    } else if failed {
        (DockState::Failed, Badge::RedDot)
    } else {
        (DockState::Idle, Badge::None)
    }
}

/// The generic hover line under the Mono name. `None` means name only.
pub(crate) fn hover_text(state: DockState) -> Option<&'static str> {
    match state {
        DockState::Waiting => Some(TEXT_WAITING),
        DockState::Failed => Some(TEXT_FAILED),
        DockState::Limit => Some(TEXT_LIMIT),
        DockState::Working => Some(TEXT_WORKING),
        DockState::Idle => None,
    }
}

/// The avatar is dimmed in the usage-limit state.
pub(crate) fn dimmed(state: DockState) -> bool {
    state == DockState::Limit
}

/// Whether the avatar plays its working animation. A waiting seat shows the
/// ring and a still avatar.
pub(crate) fn animates(state: DockState) -> bool {
    state == DockState::Working
}

// ---- The failed signal (6.2.1) ----

/// Whether a seat needs the owner now: it waits for an answer or has a failure
/// the user has not seen. A hidden Mono with such a seat shows it temporarily.
pub(crate) fn needs_owner(flags: SeatFlags) -> bool {
    flags.waiting || flags.failed
}

/// The Mono's own last finished turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LastTurn {
    pub ok: bool,
    /// The turn ended by a user stop (the caller checks that the final status
    /// starts with "Stopped"). The status text itself is never kept here.
    pub stopped: bool,
}

/// How a finished turn ended, from its final status text (6.2.1 rule a): `"Ready"`
/// is a success and a status starting with `"Stopped"` a user stop. The text is
/// read here and dropped; only the two flags are kept.
pub(crate) fn last_turn_of(final_status: &str) -> LastTurn {
    LastTurn {
        ok: final_status == "Ready",
        stopped: final_status.starts_with("Stopped"),
    }
}

/// What the user had seen when they last looked at a Mono (opened its panel
/// or opened it in the main window).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FailureMark {
    /// (a) the finished-turn count when the user looked.
    pub turns_done: u32,
    /// (b) ids of the outbox messages whose error the user has seen.
    pub outbox_errors: BTreeSet<String>,
    /// (c) the report failure counter when the user looked.
    pub report_failures: u32,
    /// (d) ids of the failed launches the user has seen.
    pub failed_launches: BTreeSet<String>,
}

/// Per-Mono facts the controller collects from the existing code paths.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FailureFacts {
    pub last_turn: Option<LastTurn>,
    pub turns_done: u32,
    /// (b) ids of the outbox messages that have `error` set.
    pub outbox_errors: BTreeSet<String>,
    /// (c) the id is in `failed_reports`.
    pub report_failed: bool,
    /// (c) how many reports of this Mono have failed so far. It only grows,
    /// so a new failure is told apart from the one the user already saw. The
    /// counter is in memory only, while `failed_reports` survives in the
    /// roster. The controller must therefore initialise the counter to 1 for
    /// every Mono (and the Chief) present in `failed_reports` when the roster
    /// loads, so a report that failed before a relaunch shows the dot and the
    /// first real failure after acknowledging it (counter 2) still does.
    pub report_failures: u32,
    /// (d) ids of non-dismissed launches whose state is "failed".
    pub failed_launches: BTreeSet<String>,
    pub usage_limit: bool,
    pub working: bool,
}

/// Forgets the acknowledgment of ids that no longer hold, then says whether
/// the seat is `failed`. One call does both, so the order cannot be wrong:
/// a new failure of a source that still holds an older one shows the dot.
pub(crate) fn refresh(mark: &mut FailureMark, facts: &FailureFacts) -> bool {
    mark.outbox_errors
        .retain(|id| facts.outbox_errors.contains(id));
    mark.failed_launches
        .retain(|id| facts.failed_launches.contains(id));
    if !facts.report_failed {
        // The report posted: forget what was seen, so the next failure shows.
        mark.report_failures = 0;
    }
    if facts.working {
        return false;
    }
    // (a) the last turn failed. A user stop is never a failure, and a turn
    // that ended on the usage limit shows `limit` instead. Acknowledged
    // until a newer turn finishes.
    let turn_failed = facts
        .last_turn
        .as_ref()
        .is_some_and(|t| !t.ok && !t.stopped);
    let a = turn_failed && !facts.usage_limit && facts.turns_done > mark.turns_done;
    // (b) an outbox error the user has not seen yet.
    let b = facts
        .outbox_errors
        .iter()
        .any(|id| !mark.outbox_errors.contains(id));
    // (c) a failed report newer than the one the user saw.
    let c = facts.report_failed && facts.report_failures > mark.report_failures;
    // (d) a failed launch the user has not seen yet.
    let d = facts
        .failed_launches
        .iter()
        .any(|id| !mark.failed_launches.contains(id));
    a || b || c || d
}

/// The mark to record when the user looks at the Mono now.
pub(crate) fn acknowledge(facts: &FailureFacts) -> FailureMark {
    FailureMark {
        turns_done: facts.turns_done,
        outbox_errors: facts.outbox_errors.clone(),
        report_failures: facts.report_failures,
        failed_launches: facts.failed_launches.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The verdict for a mark, without keeping the pruned mark.
    fn is_failed(facts: &FailureFacts, mark: &FailureMark) -> bool {
        refresh(&mut mark.clone(), facts)
    }

    fn flags(waiting: bool, failed: bool, limit: bool, working: bool, count: u32) -> SeatFlags {
        SeatFlags {
            waiting,
            failed,
            limit,
            working,
            count,
        }
    }

    /// One assertion per row: (flags, state, badge).
    #[test]
    fn status_table() {
        let rows = [
            (
                flags(false, false, false, false, 0),
                DockState::Idle,
                Badge::None,
            ),
            (
                flags(false, false, false, false, 3),
                DockState::Idle,
                Badge::Count(3),
            ),
            (
                flags(false, false, false, true, 0),
                DockState::Working,
                Badge::None,
            ),
            (
                flags(false, false, false, true, 2),
                DockState::Working,
                Badge::Count(2),
            ),
            (
                flags(false, false, true, false, 0),
                DockState::Limit,
                Badge::Clock,
            ),
            (
                flags(false, false, true, false, 4),
                DockState::Limit,
                Badge::Clock,
            ),
            (
                flags(false, false, true, true, 4),
                DockState::Limit,
                Badge::Clock,
            ),
            (
                flags(false, true, false, false, 0),
                DockState::Failed,
                Badge::RedDot,
            ),
            (
                flags(false, true, false, false, 5),
                DockState::Failed,
                Badge::RedDot,
            ),
            (
                flags(false, true, true, false, 0),
                DockState::Failed,
                Badge::RedDot,
            ),
            (
                flags(false, true, false, true, 0),
                DockState::Failed,
                Badge::RedDot,
            ),
            (
                flags(false, true, true, true, 9),
                DockState::Failed,
                Badge::RedDot,
            ),
            (
                flags(true, false, false, false, 0),
                DockState::Waiting,
                Badge::Bang,
            ),
            (
                flags(true, false, false, false, 6),
                DockState::Waiting,
                Badge::Bang,
            ),
            (
                flags(true, true, false, false, 0),
                DockState::Waiting,
                Badge::Bang,
            ),
            (
                flags(true, false, true, false, 0),
                DockState::Waiting,
                Badge::Bang,
            ),
            (
                flags(true, false, false, true, 1),
                DockState::Waiting,
                Badge::Bang,
            ),
            (
                flags(true, true, true, true, 7),
                DockState::Waiting,
                Badge::Bang,
            ),
        ];
        for (f, state, badge) in rows {
            assert_eq!(state_of(f), state, "state of {f:?}");
            assert_eq!(badge_of(state_of(f), f.count), badge, "badge of {f:?}");
        }
    }

    #[test]
    fn every_flag_combination_follows_the_priority() {
        for bits in 0..16u8 {
            let f = flags(
                bits & 1 != 0,
                bits & 2 != 0,
                bits & 4 != 0,
                bits & 8 != 0,
                1,
            );
            let expected = if f.waiting {
                DockState::Waiting
            } else if f.failed {
                DockState::Failed
            } else if f.limit {
                DockState::Limit
            } else if f.working {
                DockState::Working
            } else {
                DockState::Idle
            };
            assert_eq!(state_of(f), expected, "{f:?}");
        }
    }

    #[test]
    fn count_badge_label_caps_at_99() {
        assert_eq!(Badge::Count(1).label().as_deref(), Some("1"));
        assert_eq!(Badge::Count(99).label().as_deref(), Some("99"));
        assert_eq!(Badge::Count(100).label().as_deref(), Some("99+"));
        assert_eq!(Badge::Count(5000).label().as_deref(), Some("99+"));
        assert_eq!(Badge::Bang.label(), None);
        assert_eq!(Badge::None.label(), None);
    }

    #[test]
    fn chief_is_waiting_while_commands_wait_and_badge_is_the_count() {
        assert_eq!(chief_status(0, false), (DockState::Idle, Badge::None));
        assert_eq!(
            chief_status(1, false),
            (DockState::Waiting, Badge::Count(1))
        );
        assert_eq!(
            chief_status(120, false),
            (DockState::Waiting, Badge::Count(120))
        );
        assert_eq!(chief_status(120, false).1.label().as_deref(), Some("99+"));
        assert_eq!(chief_status(0, true), (DockState::Failed, Badge::RedDot));
        assert_eq!(chief_status(2, true), (DockState::Waiting, Badge::Count(2)));
    }

    #[test]
    fn hover_text_is_one_of_the_generic_strings() {
        assert_eq!(hover_text(DockState::Waiting), Some("Waiting for you"));
        assert_eq!(hover_text(DockState::Failed), Some("Error"));
        assert_eq!(hover_text(DockState::Limit), Some("Usage limit reached"));
        assert_eq!(hover_text(DockState::Working), Some("Working"));
        assert_eq!(hover_text(DockState::Idle), None);
    }

    #[test]
    fn avatar_look_follows_the_state() {
        assert!(dimmed(DockState::Limit));
        assert!(!dimmed(DockState::Idle));
        assert!(animates(DockState::Working));
        assert!(!animates(DockState::Waiting));
        assert!(!animates(DockState::Failed));
    }

    // ---- failed signal ----

    fn turn(ok: bool, status: &str) -> Option<LastTurn> {
        Some(LastTurn {
            ok,
            stopped: status.starts_with("Stopped"),
        })
    }

    fn failed_turn() -> FailureFacts {
        FailureFacts {
            last_turn: turn(false, "provider exited with code 1"),
            turns_done: 3,
            ..Default::default()
        }
    }

    fn launches(ids: &[&str]) -> BTreeSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_failed_turn_is_failed() {
        assert!(is_failed(&failed_turn(), &FailureMark::default()));
    }

    #[test]
    fn a_ready_turn_is_not_failed() {
        let f = FailureFacts {
            last_turn: turn(true, "Ready"),
            turns_done: 3,
            ..Default::default()
        };
        assert!(!is_failed(&f, &FailureMark::default()));
    }

    #[test]
    fn no_turn_yet_is_not_failed() {
        assert!(!is_failed(
            &FailureFacts::default(),
            &FailureMark::default()
        ));
    }

    #[test]
    fn a_user_stop_is_never_failed() {
        let f = FailureFacts {
            last_turn: turn(false, "Stopped"),
            turns_done: 3,
            ..Default::default()
        };
        assert!(!is_failed(&f, &FailureMark::default()));
        let f = FailureFacts {
            last_turn: turn(false, "Stopped by you"),
            turns_done: 3,
            ..Default::default()
        };
        assert!(!is_failed(&f, &FailureMark::default()));
    }

    #[test]
    fn a_usage_limit_turn_is_limit_not_failed() {
        let f = FailureFacts {
            usage_limit: true,
            ..failed_turn()
        };
        assert!(!is_failed(&f, &FailureMark::default()));
    }

    #[test]
    fn working_again_is_not_failed() {
        let f = FailureFacts {
            working: true,
            outbox_errors: launches(&["m1"]),
            ..failed_turn()
        };
        assert!(!is_failed(&f, &FailureMark::default()));
    }

    #[test]
    fn outbox_error_is_failed() {
        let f = FailureFacts {
            outbox_errors: launches(&["m1"]),
            ..Default::default()
        };
        assert!(is_failed(&f, &FailureMark::default()));
    }

    #[test]
    fn failed_report_is_failed() {
        let f = FailureFacts {
            report_failed: true,
            report_failures: 1,
            ..Default::default()
        };
        assert!(is_failed(&f, &FailureMark::default()));
    }

    #[test]
    fn failed_launch_is_failed_and_a_dismissed_one_is_not() {
        let f = FailureFacts {
            failed_launches: launches(&["l1"]),
            ..Default::default()
        };
        assert!(is_failed(&f, &FailureMark::default()));
        let dismissed = FailureFacts::default();
        assert!(!is_failed(&dismissed, &FailureMark::default()));
    }

    #[test]
    fn opening_the_panel_clears_a_failed_turn() {
        let f = failed_turn();
        let mark = acknowledge(&f);
        assert!(!is_failed(&f, &mark));
    }

    #[test]
    fn opening_the_panel_clears_a_failed_launch() {
        let f = FailureFacts {
            failed_launches: launches(&["l1"]),
            turns_done: 1,
            ..Default::default()
        };
        let mark = acknowledge(&f);
        assert!(!is_failed(&f, &mark));
    }

    #[test]
    fn the_next_ok_turn_clears_a_failed_turn() {
        let f = FailureFacts {
            last_turn: turn(true, "Ready"),
            turns_done: 4,
            ..Default::default()
        };
        assert!(!is_failed(&f, &FailureMark::default()));
    }

    #[test]
    fn a_newer_failed_turn_shows_again_after_the_acknowledgment() {
        let mark = acknowledge(&failed_turn());
        let newer = FailureFacts {
            turns_done: 4,
            ..failed_turn()
        };
        assert!(is_failed(&newer, &mark));
    }

    #[test]
    fn a_new_failed_launch_shows_again_after_the_acknowledgment() {
        let first = FailureFacts {
            failed_launches: launches(&["l1"]),
            ..Default::default()
        };
        let mark = acknowledge(&first);
        let both = FailureFacts {
            failed_launches: launches(&["l1", "l2"]),
            ..Default::default()
        };
        assert!(is_failed(&both, &mark));
    }

    #[test]
    fn acknowledging_drops_launches_that_are_gone() {
        let first = FailureFacts {
            failed_launches: launches(&["l1"]),
            ..Default::default()
        };
        let mark = acknowledge(&first);
        let gone = acknowledge(&FailureFacts::default());
        assert!(mark.failed_launches.contains("l1"));
        assert!(gone.failed_launches.is_empty());
    }

    #[test]
    fn opening_the_panel_clears_an_outbox_error() {
        let f = FailureFacts {
            outbox_errors: launches(&["m1"]),
            ..Default::default()
        };
        assert!(is_failed(&f, &FailureMark::default()));
        assert!(!is_failed(&f, &acknowledge(&f)));
    }

    #[test]
    fn opening_the_panel_clears_a_failed_report() {
        let f = FailureFacts {
            report_failed: true,
            report_failures: 1,
            ..Default::default()
        };
        assert!(is_failed(&f, &FailureMark::default()));
        assert!(!is_failed(&f, &acknowledge(&f)));
    }

    #[test]
    fn opening_the_panel_clears_every_source_at_once() {
        let f = FailureFacts {
            outbox_errors: launches(&["m1"]),
            report_failed: true,
            report_failures: 1,
            failed_launches: launches(&["l1"]),
            ..failed_turn()
        };
        assert!(is_failed(&f, &FailureMark::default()));
        assert!(!is_failed(&f, &acknowledge(&f)));
    }

    #[test]
    fn a_newer_outbox_error_shows_again_after_the_old_one_cleared() {
        let old = FailureFacts {
            outbox_errors: launches(&["m1"]),
            ..Default::default()
        };
        let mut mark = acknowledge(&old);
        // The message was sent: the source clears and the mark forgets it.
        assert!(!refresh(&mut mark, &FailureFacts::default()));
        assert!(mark.outbox_errors.is_empty());
        // A new error of the same source shows the dot again.
        assert!(refresh(&mut mark, &old));
    }

    #[test]
    fn a_newer_failed_report_shows_again_after_the_old_one_cleared() {
        let old = FailureFacts {
            report_failed: true,
            report_failures: 1,
            ..Default::default()
        };
        let mut mark = acknowledge(&old);
        let cleared = FailureFacts {
            report_failures: 1,
            ..Default::default()
        };
        assert!(!refresh(&mut mark, &cleared));
        let again = FailureFacts {
            report_failed: true,
            report_failures: 2,
            ..Default::default()
        };
        assert!(refresh(&mut mark, &again));
    }

    #[test]
    fn a_new_error_while_the_old_one_still_holds_shows_the_dot() {
        // (b) a second outbox message fails while the first error stays.
        let old = FailureFacts {
            outbox_errors: launches(&["m1"]),
            ..Default::default()
        };
        let mut mark = acknowledge(&old);
        let both = FailureFacts {
            outbox_errors: launches(&["m1", "m2"]),
            ..Default::default()
        };
        assert!(refresh(&mut mark, &both));
        // (c) a second report fails while the first failure still holds.
        let first = FailureFacts {
            report_failed: true,
            report_failures: 1,
            ..Default::default()
        };
        let mut mark = acknowledge(&first);
        let second = FailureFacts {
            report_failures: 2,
            ..first.clone()
        };
        assert!(refresh(&mut mark, &second));
        // Opening the panel clears all of them, and only a newer one shows.
        let all = FailureFacts {
            outbox_errors: launches(&["m1", "m2"]),
            report_failed: true,
            report_failures: 2,
            failed_launches: launches(&["l1"]),
            ..failed_turn()
        };
        let mut mark = acknowledge(&all);
        assert!(!refresh(&mut mark, &all));
        let newer = FailureFacts {
            report_failures: 3,
            ..all
        };
        assert!(refresh(&mut mark, &newer));
    }

    #[test]
    fn a_report_that_failed_before_relaunch_shows_the_dot() {
        // After a relaunch the controller seeds the counter with 1 for a
        // report the roster still holds as failed.
        let f = FailureFacts {
            report_failed: true,
            report_failures: 1,
            ..Default::default()
        };
        let mut mark = FailureMark::default();
        assert!(refresh(&mut mark, &f));
        // Opening the panel clears it, and a newer failure shows again.
        let mut mark = acknowledge(&f);
        assert!(!refresh(&mut mark, &f));
        let newer = FailureFacts {
            report_failures: 2,
            ..f
        };
        assert!(refresh(&mut mark, &newer));
    }

    #[test]
    fn a_new_failure_after_acknowledging_a_pre_relaunch_report_shows_the_dot() {
        let seeded = FailureFacts {
            report_failed: true,
            report_failures: 1,
            ..Default::default()
        };
        let mut mark = acknowledge(&seeded);
        assert_eq!(mark.report_failures, 1);
        assert!(!refresh(&mut mark, &seeded));
        let newer = FailureFacts {
            report_failures: 2,
            ..seeded
        };
        assert!(refresh(&mut mark, &newer));
    }

    #[test]
    fn a_success_in_between_then_a_failure_shows_the_dot() {
        let first = FailureFacts {
            report_failed: true,
            report_failures: 1,
            ..Default::default()
        };
        let mut mark = acknowledge(&first);
        // The report posted: the source clears and the mark is reset.
        let posted = FailureFacts {
            report_failures: 1,
            ..Default::default()
        };
        assert!(!refresh(&mut mark, &posted));
        assert_eq!(mark.report_failures, 0);
        let again = FailureFacts {
            report_failed: true,
            report_failures: 2,
            ..Default::default()
        };
        assert!(refresh(&mut mark, &again));
    }

    #[test]
    fn refresh_keeps_the_acknowledgment_while_the_source_still_holds() {
        let f = FailureFacts {
            outbox_errors: launches(&["m1"]),
            report_failed: true,
            report_failures: 1,
            failed_launches: launches(&["l1"]),
            ..Default::default()
        };
        let mut mark = acknowledge(&f);
        assert!(!refresh(&mut mark, &f));
        assert_eq!(mark, acknowledge(&f));
    }

    #[test]
    fn last_turn_reads_ready_stopped_and_failed_statuses() {
        assert_eq!(
            last_turn_of("Ready"),
            LastTurn {
                ok: true,
                stopped: false
            }
        );
        assert_eq!(
            last_turn_of("Stopped by you"),
            LastTurn {
                ok: false,
                stopped: true
            }
        );
        assert_eq!(
            last_turn_of("The provider exited with code 1"),
            LastTurn {
                ok: false,
                stopped: false
            }
        );
        assert_eq!(
            last_turn_of("Saving failed: disk full"),
            LastTurn {
                ok: false,
                stopped: false
            }
        );
    }
}
