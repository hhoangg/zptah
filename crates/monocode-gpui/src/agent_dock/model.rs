//! Seat list and presentation (spec 6.1). Pure data in, pure data out.
//!
//! Privacy (spec section 13): `SeatInput` carries the Mono's name, mascot,
//! color, the flags of 6.2 and a count. There is deliberately no field that
//! could hold a task title, a question, a command or an error text.
use super::status::{Badge, DockState, SeatFlags, badge_of, chief_status, hover_text, state_of};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SeatId {
    Chief,
    Mono(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SeatInput {
    pub id: SeatId,
    pub name: String,
    pub mascot: String,
    pub color: String,
    /// For the Chief seat only `flags.count` (the commands waiting for Send)
    /// and `flags.failed` are read.
    pub flags: SeatFlags,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Seat {
    pub id: SeatId,
    pub name: String,
    pub mascot: String,
    pub color: String,
    pub state: DockState,
    pub badge: Badge,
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
        hover: hover_text(state),
    }
}

/// Seats are the Chief (when on), then every Mono in roster order. No cap and
/// no "+N". Nothing shows while `monos_enabled` (the `prefs.monos` setting)
/// is off, or when there is no seat. `inputs` must be Mono seats; an input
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
    let seats = chief
        .iter()
        .map(|c| seat(c, true))
        .chain(
            inputs
                .iter()
                .filter(|i| i.id != SeatId::Chief)
                .map(|i| seat(i, false)),
        )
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
        }
    }

    fn monos(n: usize) -> Vec<SeatInput> {
        (0..n).map(|i| mono(&i.to_string())).collect()
    }

    fn ids(p: &DockPresentation) -> Vec<SeatId> {
        p.seats.iter().map(|s| s.id.clone()).collect()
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
