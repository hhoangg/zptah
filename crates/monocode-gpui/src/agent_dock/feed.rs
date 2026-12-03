//! What the controller reads from `Monos`, as plain data, and the failed signal
//! built from it (spec 6.2.1). No GPUI types, so it runs on Linux CI.
//!
//! Privacy (13): nothing here holds a task title, a question or an error
//! text; an outbox error is reduced to the id of its message.
use super::displays::{DisplayId, DisplayInfo, resolve_display};
use super::model::{SeatId, SeatInput};
use super::placement::{Rect, dock_rect};
use super::settings::DockPrefs;
use super::status::{FailureFacts, FailureMark, refresh};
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

    fn facts(&self, id: &str, seat: &SeatSnapshot) -> FailureFacts {
        FailureFacts {
            report_failed: self.current.contains(id),
            report_failures: self.counters.get(id).copied().unwrap_or(0),
            outbox_errors: seat.outbox_errors.clone(),
            usage_limit: seat.usage_limit,
            working: seat.working,
            ..Default::default()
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

/// The seats of a snapshot with their failed flag set, Chief first.
pub(crate) fn seat_inputs(
    snapshot: &DockSnapshot,
    failures: &mut Failures,
) -> (Option<SeatInput>, Vec<SeatInput>) {
    failures.observe_reports(&snapshot.failed_reports);
    let mut one = |seat: &SeatSnapshot| {
        let mut input = seat.input.clone();
        input.flags.failed = failures.failed(&failure_key(&input.id), seat);
        input
    };
    let chief = snapshot.chief.as_ref().map(&mut one);
    let monos = snapshot.monos.iter().map(&mut one).collect();
    let live: HashSet<String> = snapshot
        .chief
        .iter()
        .chain(&snapshot.monos)
        .map(|s| failure_key(&s.input.id))
        .collect();
    failures.retain(&live);
    (chief, monos)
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
    use crate::agent_dock::placement::{Edge, PADDING, SLOT};
    use crate::agent_dock::status::SeatFlags;

    fn snap(id: &str) -> SeatSnapshot {
        SeatSnapshot {
            input: SeatInput {
                id: SeatId::Mono(id.into()),
                name: id.into(),
                mascot: "cat".into(),
                color: "#000000".into(),
                flags: SeatFlags::default(),
            },
            outbox_errors: BTreeSet::new(),
            working: false,
            usage_limit: false,
        }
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
    fn seat_inputs_set_the_failed_flag_chief_first() {
        let mut f = Failures::default();
        let mut chief = snap("c");
        chief.input.id = SeatId::Chief;
        let snapshot = DockSnapshot {
            prefs: DockPrefs::default(),
            monos_enabled: true,
            chief: Some(chief),
            monos: vec![snap("a"), snap("b")],
            failed_reports: failed_set(&["b"]),
        };
        let (chief, monos) = seat_inputs(&snapshot, &mut f);
        assert!(!chief.unwrap().flags.failed);
        assert!(!monos[0].flags.failed);
        assert!(monos[1].flags.failed);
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
        assert_eq!(p.rect.w, SLOT);
        assert_eq!(p.rect.h, 3. * SLOT + PADDING);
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
    fn plan_caps_the_height_at_the_work_area() {
        let prefs = DockPrefs::default();
        let p = plan(&prefs, &[display(1, true)], Some(1), 100).unwrap();
        assert_eq!(p.rect.h, 776.);
    }
}
