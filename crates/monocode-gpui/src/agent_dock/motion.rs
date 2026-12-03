//! Animation constants (spec section 9) and the reduced-motion policy. The
//! policy takes the OS setting as input; nothing here reads the OS.

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spring {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
}

/// Seat appear ("wobbly").
pub(crate) const APPEAR: Spring = Spring {
    stiffness: 210.,
    damping: 13.,
    mass: 1.,
};
/// Panel open (ghost frame growth).
pub(crate) const OPEN: Spring = Spring {
    stiffness: 190.,
    damping: 19.,
    mass: 1.,
};
/// Panel close (ghost frame shrink).
pub(crate) const CLOSE: Spring = Spring {
    stiffness: 280.,
    damping: 33.,
    mass: 1.,
};
/// Drag release.
pub(crate) const DRAG_RELEASE: Spring = Spring {
    stiffness: 300.,
    damping: 30.,
    mass: 1.,
};

pub(crate) const HOVER_SCALE: f32 = 1.06;
pub(crate) const PRESS_SCALE: f32 = 0.92;
/// Hover and press scale duration.
pub(crate) const SCALE_MS: u64 = 160;
/// Progress of the open spring at which the real panel fades in.
pub(crate) const CONTENT_FADE_AT: f32 = 0.86;
/// One period of the waiting ring pulse.
pub(crate) const RING_PERIOD_SECS: f32 = 2.4;
/// How long an idle blink lasts.
pub(crate) const BLINK_MS: u64 = 150;
/// Time between idle blinks.
pub(crate) const BLINK_PERIOD_SECS: f32 = 5.2;
/// Per-seat phase shift so the seats do not blink together.
pub(crate) const BLINK_SEAT_OFFSET: f32 = 0.37;
/// A blink is on while the phase is past this point of the period
/// (avatar.rs: `(t + index * 0.37) % 5.2 > 5.05`).
pub(crate) const BLINK_START_PHASE: f32 = 5.05;
/// Reduced-motion fade duration and translate distance.
pub(crate) const REDUCED_FADE_MS: u64 = 120;
pub(crate) const REDUCED_TRANSLATE_PX: f32 = 24.;

/// Which effects run. Built from the OS "Reduce motion" value passed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reduced {
    reduce_motion: bool,
}

impl Reduced {
    pub(crate) fn new(reduce_motion: bool) -> Self {
        Self { reduce_motion }
    }
    /// The working avatar hop.
    pub(crate) fn hop(self) -> bool {
        !self.reduce_motion
    }
    pub(crate) fn ring_pulse(self) -> bool {
        !self.reduce_motion
    }
    /// State changes animate with springs instead of jumping to the end value.
    pub(crate) fn springs(self) -> bool {
        !self.reduce_motion
    }
    pub(crate) fn blink(self) -> bool {
        !self.reduce_motion
    }
    /// The ghost frame that grows out of the seat.
    pub(crate) fn ghost_frame(self) -> bool {
        !self.reduce_motion
    }
    /// The short fade plus translate used instead of the ghost frame.
    pub(crate) fn fade_translate(self) -> bool {
        self.reduce_motion
    }
}

/// Whether the seat at `index` is mid-blink `elapsed_secs` after the start.
pub(crate) fn blinking(elapsed_secs: f32, index: usize) -> bool {
    phase(elapsed_secs, index) > BLINK_START_PHASE
}

/// Seconds from `elapsed_secs` until the seat's next blink starts (0 while it
/// is blinking). Used to schedule the one-shot blink timer.
pub(crate) fn next_blink_in(elapsed_secs: f32, index: usize) -> f32 {
    let p = phase(elapsed_secs, index);
    if p > BLINK_START_PHASE {
        0.
    } else {
        BLINK_START_PHASE - p
    }
}

fn phase(elapsed_secs: f32, index: usize) -> f32 {
    (elapsed_secs + index as f32 * BLINK_SEAT_OFFSET).rem_euclid(BLINK_PERIOD_SECS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_constants_match_the_spec() {
        assert_eq!(
            (APPEAR.stiffness, APPEAR.damping, APPEAR.mass),
            (210., 13., 1.)
        );
        assert_eq!((OPEN.stiffness, OPEN.damping), (190., 19.));
        assert_eq!((CLOSE.stiffness, CLOSE.damping), (280., 33.));
        assert_eq!((DRAG_RELEASE.stiffness, DRAG_RELEASE.damping), (300., 30.));
    }

    #[test]
    fn scalar_constants_match_the_spec() {
        assert_eq!(HOVER_SCALE, 1.06);
        assert_eq!(PRESS_SCALE, 0.92);
        assert_eq!(SCALE_MS, 160);
        assert_eq!(CONTENT_FADE_AT, 0.86);
        assert_eq!(RING_PERIOD_SECS, 2.4);
        assert_eq!(BLINK_MS, 150);
        assert_eq!(BLINK_PERIOD_SECS, 5.2);
        assert_eq!(BLINK_SEAT_OFFSET, 0.37);
        assert_eq!(REDUCED_FADE_MS, 120);
        assert_eq!(REDUCED_TRANSLATE_PX, 24.);
    }

    #[test]
    fn full_motion_enables_every_animation_and_not_the_fallback() {
        let r = Reduced::new(false);
        assert!(r.hop());
        assert!(r.ring_pulse());
        assert!(r.springs());
        assert!(r.blink());
        assert!(r.ghost_frame());
        assert!(!r.fade_translate());
    }

    #[test]
    fn reduced_motion_disables_every_animation_and_uses_the_fallback() {
        let r = Reduced::new(true);
        assert!(!r.hop());
        assert!(!r.ring_pulse());
        assert!(!r.springs());
        assert!(!r.blink());
        assert!(!r.ghost_frame());
        assert!(r.fade_translate());
    }

    #[test]
    fn blink_follows_the_avatar_formula() {
        assert!(!blinking(0., 0));
        assert!(!blinking(5.05, 0));
        assert!(blinking(5.1, 0));
        assert!(!blinking(5.2, 0));
        assert!(blinking(5.2 + 5.1, 0));
    }

    #[test]
    fn blink_is_shifted_per_seat() {
        // Seat 1 is 0.37 s ahead: at t = 4.7 its phase is 5.07.
        assert!(!blinking(4.7, 0));
        assert!(blinking(4.7, 1));
    }

    #[test]
    fn next_blink_counts_down_to_the_start_phase() {
        assert!((next_blink_in(0., 0) - 5.05).abs() < 1e-4);
        assert!((next_blink_in(5.0, 0) - 0.05).abs() < 1e-4);
        assert_eq!(next_blink_in(5.1, 0), 0.);
        assert!((next_blink_in(5.2, 0) - 5.05).abs() < 1e-4);
    }
}
