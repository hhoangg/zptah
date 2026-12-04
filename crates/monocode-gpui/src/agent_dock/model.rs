//! Seat list and presentation (spec 6.1). Pure data in, pure data out.
//!
//! Privacy (spec section 13): `SeatInput` carries the Mono's name, mascot,
//! color, the flags of 6.2 and a count. There is deliberately no field that
//! could hold a task title, a question, a command or an error text.
use super::status::{
    Badge, DockState, SeatFlags, badge_of, chief_status, hover_text, needs_owner, state_of,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum SeatId {
    #[default]
    Chief,
    Mono(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SeatInput {
    pub id: SeatId,
    pub name: String,
    pub mascot: String,
    pub color: String,
    /// For the Chief seat only `flags.count` (the commands waiting for Send)
    /// and `flags.failed` are read.
    pub flags: SeatFlags,
    /// The Mono is hidden from the sidebar and the dock (C3). It still gets a
    /// temporary seat while it needs the owner (`needs_owner`).
    pub hidden: bool,
    /// The Mono's panel is open from the dock now: a hidden Mono keeps its seat
    /// while its panel is open, even after the user handled what it needed.
    pub open: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Seat {
    pub id: SeatId,
    pub name: String,
    pub mascot: String,
    pub color: String,
    pub state: DockState,
    pub badge: Badge,
    /// A hidden Mono that has a seat only because it needs the owner or its
    /// panel is open: drawn after a marker, not part of the permanent roster.
    pub temporary: bool,
    /// The seat's panel is open from the dock now.
    pub open: bool,
    /// The generic status line under the name; `None` shows the name only.
    /// Built from `state` alone.
    pub hover: Option<&'static str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DockPresentation {
    pub seats: Vec<Seat>,
}

impl DockPresentation {
    /// An empty presentation means no dock window at all.
    pub(crate) fn is_empty(&self) -> bool {
        self.seats.is_empty()
    }
}

fn seat(input: &SeatInput, is_chief: bool) -> Seat {
    let (state, badge) = if is_chief {
        chief_status(input.flags.count, input.flags.failed)
    } else {
        let state = state_of(input.flags);
        (state, badge_of(state, input.flags.count))
    };
    Seat {
        id: input.id.clone(),
        name: input.name.clone(),
        mascot: input.mascot.clone(),
        color: input.color.clone(),
        state,
        badge,
        temporary: input.hidden,
        open: input.open,
        hover: hover_text(state),
    }
}

/// Seats are the Chief (when on), then every Mono in roster order (the saved
/// ones first, then the temporary ones) except a hidden one that does not need
/// the owner: a hidden Mono that is waiting or has an unseen failure keeps a
/// temporary seat until it is handled. No cap and no "+N". Nothing shows
/// while `monos_enabled` (the `prefs.monos` setting) is off, or when there is
/// no seat. `inputs` must be Mono seats; an input
/// carrying `SeatId::Chief` is skipped so the Chief cannot appear twice.
pub(crate) fn build_presentation(
    monos_enabled: bool,
    inputs: &[SeatInput],
    chief: Option<SeatInput>,
) -> DockPresentation {
    if !monos_enabled {
        return DockPresentation::default();
    }
    let chief = chief.map(|c| SeatInput {
        id: SeatId::Chief,
        ..c
    });
    let (temporary, saved): (Vec<&SeatInput>, Vec<&SeatInput>) = inputs
        .iter()
        .filter(|i| i.id != SeatId::Chief)
        .filter(|i| !i.hidden || i.open || needs_owner(i.flags))
        .partition(|i| i.hidden);
    // Temporary seats come after the saved ones, each group in roster order.
    let seats = chief
        .iter()
        .map(|c| seat(c, true))
        .chain(saved.into_iter().chain(temporary).map(|i| seat(i, false)))
        .collect();
    DockPresentation { seats }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mono(id: &str) -> SeatInput {
        SeatInput {
            id: SeatId::Mono(id.to_string()),
            name: format!("Mono {id}"),
            mascot: "cat".to_string(),
            color: "#aabbcc".to_string(),
            flags: SeatFlags::default(),
            hidden: false,
            open: false,
        }
    }

    fn chief(count: u32) -> SeatInput {
        SeatInput {
            id: SeatId::Chief,
            name: "Chief".to_string(),
            mascot: "crown".to_string(),
            color: "#112233".to_string(),
            flags: SeatFlags {
                count,
                ..Default::default()
            },
            hidden: false,
            open: false,
        }
    }

    fn monos(n: usize) -> Vec<SeatInput> {
        (0..n).map(|i| mono(&i.to_string())).collect()
    }

    fn ids(p: &DockPresentation) -> Vec<SeatId> {
        p.seats.iter().map(|s| s.id.clone()).collect()
    }

    fn hidden_mono(id: &str, flags: SeatFlags) -> SeatInput {
        SeatInput {
            hidden: true,
            flags,
            ..mono(id)
        }
    }

    #[test]
    fn a_hidden_mono_has_no_seat_unless_it_needs_the_owner() {
        let waiting = SeatFlags {
            waiting: true,
            ..Default::default()
        };
        let failed = SeatFlags {
            failed: true,
            ..Default::default()
        };
        let busy = SeatFlags {
            working: true,
            limit: true,
            count: 3,
            ..Default::default()
        };
        let inputs = vec![
            mono("a"),
            hidden_mono("quiet", SeatFlags::default()),
            hidden_mono("busy", busy),
            hidden_mono("waits", waiting),
            hidden_mono("broke", failed),
        ];
        let p = build_presentation(true, &inputs, None);
        assert_eq!(
            ids(&p),
            vec![
                SeatId::Mono("a".into()),
                SeatId::Mono("waits".into()),
                SeatId::Mono("broke".into())
            ]
        );
        assert_eq!(p.seats[1].state, DockState::Waiting);
        assert_eq!(p.seats[2].state, DockState::Failed);
    }

    #[test]
    fn temporary_seats_come_after_the_saved_ones_each_in_roster_order() {
        let waiting = SeatFlags {
            waiting: true,
            ..Default::default()
        };
        let inputs = vec![
            hidden_mono("t1", waiting),
            mono("a"),
            hidden_mono("t2", waiting),
            mono("b"),
        ];
        let p = build_presentation(true, &inputs, Some(chief(0)));
        assert_eq!(
            ids(&p),
            vec![
                SeatId::Chief,
                SeatId::Mono("a".into()),
                SeatId::Mono("b".into()),
                SeatId::Mono("t1".into()),
                SeatId::Mono("t2".into()),
            ]
        );
        assert_eq!(
            p.seats.iter().map(|s| s.temporary).collect::<Vec<_>>(),
            vec![false, false, false, true, true]
        );
    }

    #[test]
    fn a_hidden_mono_keeps_its_seat_while_its_panel_is_open() {
        let failed = SeatFlags {
            failed: true,
            ..Default::default()
        };
        let mut open = hidden_mono("a", failed);
        open.open = true;
        assert_eq!(
            build_presentation(true, &[open.clone()], None).seats.len(),
            1
        );
        // Handled (seen) while the panel is open: the seat stays.
        open.flags = SeatFlags::default();
        assert_eq!(
            build_presentation(true, &[open.clone()], None).seats.len(),
            1
        );
        // The panel closes: the seat goes.
        open.open = false;
        assert!(build_presentation(true, &[open], None).is_empty());
    }

    #[test]
    fn seat_input_has_a_default_for_test_literals() {
        let input = SeatInput {
            name: "x".into(),
            ..Default::default()
        };
        assert!(!input.hidden && !input.open);
    }

    #[test]
    fn a_hidden_mono_loses_its_seat_once_handled() {
        let waiting = SeatFlags {
            waiting: true,
            ..Default::default()
        };
        let shown = build_presentation(true, &[hidden_mono("a", waiting)], None);
        assert_eq!(shown.seats.len(), 1);
        let handled = build_presentation(true, &[hidden_mono("a", SeatFlags::default())], None);
        assert!(handled.is_empty());
    }

    #[test]
    fn a_hidden_mono_does_not_count_against_any_cap() {
        // O2: every non-hidden Mono shows, however many there are.
        let mut inputs = monos(40);
        inputs.push(hidden_mono("h", SeatFlags::default()));
        let p = build_presentation(true, &inputs, Some(chief(0)));
        assert_eq!(p.seats.len(), 41);
    }

    #[test]
    fn roster_order_is_kept() {
        let inputs = vec![mono("b"), mono("a"), mono("c")];
        let p = build_presentation(true, &inputs, None);
        assert_eq!(
            ids(&p),
            vec![
                SeatId::Mono("b".into()),
                SeatId::Mono("a".into()),
                SeatId::Mono("c".into())
            ]
        );
    }

    #[test]
    fn chief_comes_first() {
        let p = build_presentation(true, &monos(2), Some(chief(0)));
        assert_eq!(p.seats[0].id, SeatId::Chief);
        assert_eq!(p.seats.len(), 3);
    }

    #[test]
    fn no_cap_and_no_overflow_seat() {
        assert_eq!(
            build_presentation(true, &monos(13), Some(chief(0)))
                .seats
                .len(),
            14
        );
        assert_eq!(
            build_presentation(true, &monos(40), Some(chief(0)))
                .seats
                .len(),
            41
        );
        assert_eq!(build_presentation(true, &monos(40), None).seats.len(), 40);
    }

    #[test]
    fn no_seats_shows_nothing() {
        assert!(build_presentation(true, &[], None).is_empty());
    }

    #[test]
    fn monos_setting_off_shows_nothing() {
        assert!(build_presentation(false, &monos(3), Some(chief(2))).is_empty());
    }

    #[test]
    fn a_reorder_produces_the_new_order() {
        let mut inputs = monos(3);
        let before = build_presentation(true, &inputs, None);
        inputs.reverse();
        let after = build_presentation(true, &inputs, None);
        let mut expected = ids(&before);
        expected.reverse();
        assert_eq!(ids(&after), expected);
    }

    #[test]
    fn a_chief_input_in_the_mono_list_is_not_duplicated() {
        let mut inputs = monos(1);
        inputs.push(chief(1));
        let p = build_presentation(true, &inputs, Some(chief(1)));
        let chiefs = p.seats.iter().filter(|s| s.id == SeatId::Chief).count();
        assert_eq!(chiefs, 1);
    }

    #[test]
    fn chief_state_and_badge_follow_the_waiting_commands() {
        let idle = build_presentation(true, &[], Some(chief(0)));
        assert_eq!(idle.seats[0].state, DockState::Idle);
        assert_eq!(idle.seats[0].badge, Badge::None);
        let busy = build_presentation(true, &[], Some(chief(3)));
        assert_eq!(busy.seats[0].state, DockState::Waiting);
        assert_eq!(busy.seats[0].badge, Badge::Count(3));
        assert_eq!(busy.seats[0].hover, Some("Waiting for you"));
    }

    #[test]
    fn mono_state_badge_and_hover_come_from_the_flags() {
        let mut m = mono("a");
        m.flags = SeatFlags {
            working: true,
            count: 2,
            ..Default::default()
        };
        let p = build_presentation(true, &[m], None);
        assert_eq!(p.seats[0].state, DockState::Working);
        assert_eq!(p.seats[0].badge, Badge::Count(2));
        assert_eq!(p.seats[0].hover, Some("Working"));
    }

    #[test]
    fn identity_fields_are_carried_to_the_seat() {
        let p = build_presentation(true, &[mono("a")], None);
        assert_eq!(p.seats[0].name, "Mono a");
        assert_eq!(p.seats[0].mascot, "cat");
        assert_eq!(p.seats[0].color, "#aabbcc");
    }
}
