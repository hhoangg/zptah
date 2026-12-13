//! What the controller reads from `Monos`, as plain data, and the failed signal
//! built from it (spec 6.2.1). No GPUI types, so it runs on Linux CI.
//!
//! Privacy (13): nothing here holds a task title, a question or an error
//! text; an outbox error is reduced to the id of its message.
use super::displays::{DisplayId, DisplayInfo, resolve_display};
use super::model::{SeatId, SeatInput};
use super::placement::{Rect, dock_rect};
use super::settings::DockPrefs;
use super::status::{FailureFacts, FailureMark, LastTurn, refresh};
use std::collections::{BTreeSet, HashMap, HashSet};

/// One seat as `Monos` reports it. `input.flags.failed` is left false: the
/// controller computes it with [`Failures::failed`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SeatSnapshot {
    pub input: SeatInput,
    /// (b) ids of the outbox messages that have an error set.
    pub outbox_errors: BTreeSet<String>,
    pub working: bool,
    pub usage_limit: bool,
    /// (a) how the last finished turn of the seat's own chat ended.
    pub last_turn: Option<LastTurn>,
    /// (a) how many turns of the seat's own chat have finished.
    pub turns_done: u32,
    /// (d) ids of the non-dismissed launches of this seat that are failed.
    pub failed_launches: BTreeSet<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct DockSnapshot {
    pub prefs: DockPrefs,
    pub monos_enabled: bool,
    pub chief: Option<SeatSnapshot>,
    pub monos: Vec<SeatSnapshot>,
    /// The ids (a Mono's, or the Chief's) whose report could not be posted.
    pub failed_reports: HashSet<String>,
}

/// The failure counters and the acknowledgment marks of the seats. In memory
/// only (6.2.1).
#[derive(Debug, Default)]
pub(crate) struct Failures {
    counters: HashMap<String, u32>,
    current: HashSet<String>,
    seeded: bool,
    marks: HashMap<String, FailureMark>,
}

impl Failures {
    /// Feeds the ids now in `failed_reports`. The first call seeds the counter
    /// to 1 for every id already failed, so a report that failed before the
    /// roster loaded shows the dot, and the first real failure after the user
    /// acknowledged it (counter 2) shows it again. Later calls add 1 for each
    /// id that newly failed.
    pub(crate) fn observe_reports(&mut self, failed_now: &HashSet<String>) {
        if self.seeded {
            for id in failed_now.difference(&self.current) {
                *self.counters.entry(id.clone()).or_insert(0) += 1;
            }
        } else {
            self.seeded = true;
            for id in failed_now {
                self.counters.insert(id.clone(), 1);
            }
        }
        self.current = failed_now.clone();
    }

    /// A newer failure of a seat that already shows one (another thread of the same Mono).
    pub(crate) fn bump(&mut self, id: &str) {
        *self.counters.entry(id.to_owned()).or_insert(0) += 1;
    }

    fn facts(&self, id: &str, seat: &SeatSnapshot) -> FailureFacts {
        FailureFacts {
            report_failed: self.current.contains(id),
            report_failures: self.counters.get(id).copied().unwrap_or(0),
            outbox_errors: seat.outbox_errors.clone(),
            usage_limit: seat.usage_limit,
            working: seat.working,
            last_turn: seat.last_turn.clone(),
            turns_done: seat.turns_done,
            failed_launches: seat.failed_launches.clone(),
        }
    }

    /// Whether the seat is failed now. Also forgets what no longer holds.
    pub(crate) fn failed(&mut self, id: &str, seat: &SeatSnapshot) -> bool {
        let facts = self.facts(id, seat);
        refresh(self.marks.entry(id.to_string()).or_default(), &facts)
    }

    /// The user looked at the seat (opened its panel): the dot clears until a
    /// newer failure.
    pub(crate) fn acknowledge(&mut self, id: &str, seat: &SeatSnapshot) {
        let mark = super::status::acknowledge(&self.facts(id, seat));
        self.marks.insert(id.to_string(), mark);
    }

    /// Forgets the seats that left the roster.
    pub(crate) fn retain(&mut self, live: &HashSet<String>) {
        self.marks.retain(|id, _| live.contains(id));
        // A report still failed keeps its counter while its seat is away
        // (the Chief turned off): it must show the dot when the seat returns.
        let failed = &self.current;
        self.counters
            .retain(|id, _| live.contains(id) || failed.contains(id));
    }
}

/// The key `Failures` uses for a seat.
pub(crate) fn failure_key(id: &SeatId) -> String {
    match id {
        SeatId::Chief => crate::monos::CHIEF_ID.to_string(),
        SeatId::Mono(id) => id.clone(),
    }
}

/// Sets the failed flag of every seat of a raw snapshot (Chief and hidden Monos
/// included) and forgets the marks of seats that left the roster.
pub(crate) fn mark_failed(snapshot: &mut DockSnapshot, failures: &mut Failures) {
    failures.observe_reports(&snapshot.failed_reports);
    let mut one = |seat: &mut SeatSnapshot| {
        seat.input.flags.failed = failures.failed(&failure_key(&seat.input.id), seat);
    };
    if let Some(chief) = snapshot.chief.as_mut() {
        one(chief);
    }
    snapshot.monos.iter_mut().for_each(&mut one);
    let live: HashSet<String> = snapshot
        .chief
        .iter()
        .chain(&snapshot.monos)
        .map(|s| failure_key(&s.input.id))
        .collect();
    failures.retain(&live);
}

/// The user looked at the seat `key` of a raw snapshot: its failed dot clears
/// until a newer failure. Does nothing when no seat has that key.
pub(crate) fn acknowledge_seat(snapshot: &DockSnapshot, key: &str, failures: &mut Failures) {
    failures.observe_reports(&snapshot.failed_reports);
    if let Some(seat) = snapshot
        .chief
        .iter()
        .chain(&snapshot.monos)
        .find(|s| failure_key(&s.input.id) == key)
    {
        failures.acknowledge(key, seat);
    }
}

/// The seats of a snapshot, Chief first. The failed flags are already set by
/// [`mark_failed`].
pub(crate) fn seat_inputs(snapshot: &DockSnapshot) -> (Option<SeatInput>, Vec<SeatInput>) {
    (
        snapshot.chief.as_ref().map(|s| s.input.clone()),
        snapshot.monos.iter().map(|s| s.input.clone()).collect(),
    )
}

/// Where the dock goes: the resolved display and the window rect in global
/// coordinates. `None` when there is no display or no seat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Plan {
    pub display: DisplayId,
    pub rect: Rect,
}

pub(crate) fn plan(
    prefs: &DockPrefs,
    displays: &[DisplayInfo],
    main_display: Option<DisplayId>,
    seat_count: usize,
) -> Option<Plan> {
    if seat_count == 0 {
        return None;
    }
    let id = resolve_display(&prefs.agent_dock_display, displays, main_display)?;
    let current = displays.iter().find(|d| d.id == id)?;
    let offset = prefs.offset_for(displays, current);
    let rect = dock_rect(
        current.visible_bounds,
        prefs.agent_dock_edge,
        offset,
        seat_count,
        prefs.scale(),
    );
    Some(Plan { display: id, rect })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dock::displays::DisplayKey;
    use crate::agent_dock::placement::{DOCK_W, Edge, PADDING, PANEL_HEIGHT, PITCH};
    use crate::agent_dock::status::SeatFlags;

    fn snap(id: &str) -> SeatSnapshot {
        SeatSnapshot {
            input: SeatInput {
                id: SeatId::Mono(id.into()),
                name: id.into(),
                mascot: "cat".into(),
                color: "#000000".into(),
                flags: SeatFlags::default(),
                hidden: false,
                open: false,
            },
            outbox_errors: BTreeSet::new(),
            working: false,
            usage_limit: false,
            last_turn: None,
            turns_done: 0,
            failed_launches: BTreeSet::new(),
        }
    }

    /// A seat whose `turns` turns have finished, the last one ending with `status`.
    fn after_turn(id: &str, turns: u32, status: &str) -> SeatSnapshot {
        let mut seat = snap(id);
        seat.turns_done = turns;
        seat.last_turn = Some(crate::agent_dock::status::last_turn_of(status));
        seat
    }

    fn failed_set(ids: &[&str]) -> HashSet<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_report_failed_before_the_roster_loaded_is_seeded_to_one_and_shows_the_dot() {
        let mut f = Failures::default();
        f.observe_reports(&failed_set(&["a", crate::monos::CHIEF_ID]));
        assert_eq!(f.counters["a"], 1);
        assert_eq!(f.counters[crate::monos::CHIEF_ID], 1);
        assert!(f.failed("a", &snap("a")));
        let mut chief = snap("x");
        chief.input.id = SeatId::Chief;
        assert!(f.failed(crate::monos::CHIEF_ID, &chief));
        // A Mono that is not in failed_reports starts at zero and is not failed.
        assert!(!f.failed("b", &snap("b")));
    }

    #[test]
    fn the_first_real_failure_after_an_acknowledgment_shows_again() {
        let mut f = Failures::default();
        let seat = snap("a");
        f.observe_reports(&failed_set(&["a"]));
        assert!(f.failed("a", &seat));
        f.acknowledge("a", &seat);
        assert!(!f.failed("a", &seat));
        // The report posts, then a new one fails: counter 2 beats the mark.
        f.observe_reports(&failed_set(&[]));
        assert!(!f.failed("a", &seat));
        f.observe_reports(&failed_set(&["a"]));
        assert_eq!(f.counters["a"], 2);
        assert!(f.failed("a", &seat));
    }

    #[test]
    fn a_new_failure_while_the_old_one_is_acknowledged_shows_again() {
        let mut f = Failures::default();
        let seat = snap("a");
        f.observe_reports(&failed_set(&["a"]));
        f.acknowledge("a", &seat);
        f.observe_reports(&failed_set(&[]));
        f.observe_reports(&failed_set(&["a"]));
        assert!(f.failed("a", &seat));
    }

    #[test]
    fn a_failed_report_keeps_its_counter_while_its_seat_is_away() {
        let mut f = Failures::default();
        f.observe_reports(&failed_set(&["a"]));
        f.retain(&failed_set(&[]));
        assert!(f.failed("a", &snap("a")));
    }

    #[test]
    fn a_working_mono_is_not_failed() {
        let mut f = Failures::default();
        let mut seat = snap("a");
        f.observe_reports(&failed_set(&["a"]));
        seat.working = true;
        assert!(!f.failed("a", &seat));
    }

    #[test]
    fn an_outbox_error_shows_the_dot_until_acknowledged() {
        let mut f = Failures::default();
        let mut seat = snap("a");
        seat.outbox_errors.insert("m1".into());
        f.observe_reports(&failed_set(&[]));
        assert!(f.failed("a", &seat));
        f.acknowledge("a", &seat);
        assert!(!f.failed("a", &seat));
    }

    #[test]
    fn a_failed_chat_turn_shows_the_dot_a_success_or_a_stop_does_not() {
        let mut f = Failures::default();
        f.observe_reports(&failed_set(&[]));
        assert!(f.failed("a", &after_turn("a", 1, "The provider exited with code 1")));
        assert!(!f.failed("b", &after_turn("b", 1, "Ready")));
        assert!(!f.failed("c", &after_turn("c", 1, "Stopped by you")));
        assert!(!f.failed("d", &snap("d")), "no turn finished yet");
        // The next successful turn clears it.
        assert!(!f.failed("a", &after_turn("a", 2, "Ready")));
    }

    #[test]
    fn a_failed_turn_that_ended_on_the_usage_limit_is_not_failed() {
        let mut f = Failures::default();
        let mut seat = after_turn("a", 1, "Usage limit reached");
        seat.usage_limit = true;
        assert!(!f.failed("a", &seat));
    }

    #[test]
    fn a_failed_launch_shows_the_dot_until_it_is_gone_or_acknowledged() {
        let mut f = Failures::default();
        let mut seat = snap("a");
        seat.failed_launches.insert("7".into());
        assert!(f.failed("a", &seat));
        f.acknowledge("a", &seat);
        assert!(!f.failed("a", &seat));
        // A newer failed launch shows again while the old one still holds.
        seat.failed_launches.insert("8".into());
        assert!(f.failed("a", &seat));
        // The launches are dismissed: nothing holds any more.
        seat.failed_launches.clear();
        assert!(!f.failed("a", &seat));
    }

    #[test]
    fn acknowledging_clears_every_failed_source_at_once() {
        let mut f = Failures::default();
        f.observe_reports(&failed_set(&["a"]));
        let mut seat = after_turn("a", 3, "boom");
        seat.outbox_errors.insert("m1".into());
        seat.failed_launches.insert("7".into());
        // (a), (b), (c) and (d) all hold.
        assert!(f.failed("a", &seat));
        f.acknowledge("a", &seat);
        assert!(!f.failed("a", &seat));
        // Each source brings the dot back on its own, once it is newer.
        let mut newer = seat.clone();
        newer.turns_done = 4;
        assert!(f.failed("a", &newer), "a newer failed turn");
        f.acknowledge("a", &newer);
        newer.outbox_errors.insert("m2".into());
        assert!(f.failed("a", &newer), "a newer outbox error");
        f.acknowledge("a", &newer);
        newer.failed_launches.insert("9".into());
        assert!(f.failed("a", &newer), "a newer failed launch");
        f.acknowledge("a", &newer);
        f.observe_reports(&failed_set(&[]));
        f.observe_reports(&failed_set(&["a"]));
        assert!(f.failed("a", &newer), "a newer failed report");
    }

    #[test]
    fn mark_failed_sets_the_flag_chief_first_and_hidden_monos_too() {
        let mut f = Failures::default();
        let mut chief = snap("c");
        chief.input.id = SeatId::Chief;
        let mut hidden = snap("h");
        hidden.input.hidden = true;
        let mut snapshot = DockSnapshot {
            prefs: DockPrefs::default(),
            monos_enabled: true,
            chief: Some(chief),
            monos: vec![snap("a"), snap("b"), hidden],
            failed_reports: failed_set(&["b", "h"]),
        };
        mark_failed(&mut snapshot, &mut f);
        let (chief, monos) = seat_inputs(&snapshot);
        assert!(!chief.unwrap().flags.failed);
        assert!(!monos[0].flags.failed);
        assert!(monos[1].flags.failed);
        assert!(monos[2].flags.failed && monos[2].hidden);
    }

    #[test]
    fn a_seen_failure_stays_seen_when_the_dock_is_rebuilt() {
        // The marks live in one `Failures` owned by Monos: a fresh dock reads the
        // same snapshot function and gets no old dot back.
        let mut f = Failures::default();
        let build = || DockSnapshot {
            monos_enabled: true,
            monos: vec![after_turn("a", 1, "boom")],
            ..Default::default()
        };
        let mut first = build();
        mark_failed(&mut first, &mut f);
        assert!(first.monos[0].input.flags.failed);
        acknowledge_seat(&first, "a", &mut f);
        let mut again = build();
        mark_failed(&mut again, &mut f);
        assert!(!again.monos[0].input.flags.failed);
        // A newer failed turn still shows.
        let mut newer = DockSnapshot {
            monos: vec![after_turn("a", 2, "boom")],
            ..build()
        };
        mark_failed(&mut newer, &mut f);
        assert!(newer.monos[0].input.flags.failed);
    }

    #[test]
    fn acknowledging_an_unknown_key_does_nothing() {
        let mut f = Failures::default();
        let snapshot = DockSnapshot {
            monos: vec![after_turn("a", 1, "boom")],
            ..Default::default()
        };
        acknowledge_seat(&snapshot, "zzz", &mut f);
        let mut s = snapshot.clone();
        mark_failed(&mut s, &mut f);
        assert!(s.monos[0].input.flags.failed);
    }

    fn display(id: DisplayId, primary: bool) -> DisplayInfo {
        let bounds = Rect::new(0., 0., 1000., 800.);
        DisplayInfo {
            id,
            key: DisplayKey {
                uuid: Some(format!("u{id}")),
                bounds,
            },
            bounds,
            visible_bounds: Rect::new(0., 24., 1000., 776.),
            primary,
        }
    }

    #[test]
    fn plan_pins_the_dock_to_the_edge_of_the_work_area() {
        let prefs = DockPrefs::default();
        let p = plan(&prefs, &[display(1, true)], Some(1), 3).unwrap();
        assert_eq!(p.display, 1);
        assert_eq!(p.rect.w, DOCK_W);
        assert_eq!(p.rect.h, 3. * PITCH + PADDING);
        assert_eq!(p.rect.right(), 1000.);
        assert!(prefs.agent_dock_edge == Edge::Right);
    }

    #[test]
    fn plan_is_none_without_seats_or_displays() {
        let prefs = DockPrefs::default();
        assert!(plan(&prefs, &[display(1, true)], Some(1), 0).is_none());
        assert!(plan(&prefs, &[], None, 3).is_none());
    }

    #[test]
    fn plan_caps_the_height_at_the_panel_height() {
        let prefs = DockPrefs::default();
        let p = plan(&prefs, &[display(1, true)], Some(1), 100).unwrap();
        assert_eq!(p.rect.h, PANEL_HEIGHT);
    }
}
