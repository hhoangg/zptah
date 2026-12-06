//! Animation constants (spec section 9) and the reduced-motion policy. The
//! policy takes the OS setting as input; nothing here reads the OS. The seat
//! springs (appear, disappear, reorder, hover, press, drag release) are pure
//! state stepped with explicit time, so tests need no clock.
use super::ghost::{SpringState, spring_step};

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

/// Seat disappear: the appear spring made critically damped, so the scale goes
/// to 0 and keeps no overshoot.
pub(crate) const DISAPPEAR: Spring = Spring {
    stiffness: 210.,
    damping: 29.,
    mass: 1.,
};
/// Reorder (seat y from the old slot to the new one) and keep-in-view.
pub(crate) const REORDER: Spring = Spring {
    stiffness: 260.,
    damping: 26.,
    mass: 1.,
};
/// Hover and press scale: critically damped, settles in about `SCALE_MS`.
pub(crate) const SCALE_SPRING: Spring = Spring {
    stiffness: 2025.,
    damping: 90.,
    mass: 1.,
};

pub(crate) const HOVER_SCALE: f32 = 1.06;
pub(crate) const PRESS_SCALE: f32 = 0.92;
/// The scale of the seat whose panel is open.
pub(crate) const OPEN_SCALE: f32 = 1.12;
/// Hover and press scale duration.
pub(crate) const SCALE_MS: u64 = 160;
/// The real panel's content fades in between these progress values of the
/// open spring (and out between them on close): only in the last part of the
/// open, like openbot's agent dock (the owner asked on 2026-12-05 for the dock
/// to look and feel like it). The ghost body is the same size and fill as the
/// panel by then, so the handoff shows no seam (spec 8.2).
pub(crate) const CONTENT_FADE_START: f32 = 0.86;
pub(crate) const CONTENT_FADE_END: f32 = 1.;
/// How far, in px, the content sits from its place while it is transparent: it
/// slides from the seat side towards its place as it fades in.
pub(crate) const CONTENT_SLIDE_PX: f32 = 8.;
/// A seat switch while a panel is open: the panel does not move, only the
/// neck's height follows the new seat with this spring (the "wobbly" one).
pub(crate) const NECK_SLIDE: Spring = APPEAR;
/// Blends the open path of the shape (0) into the close path (1) and back
/// ("soft").
pub(crate) const MODE: Spring = Spring {
    stiffness: 170.,
    damping: 19.,
    mass: 1.,
};
/// Seat switch: the new chat fades in from nothing, easing out, in this long,
/// rising `CONTENT_SLIDE_PX` from below.
pub(crate) const SWITCH_FADE_SECS: f32 = 0.34;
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
    pub(crate) const fn new(reduce_motion: bool) -> Self {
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

/// Position and velocity change below which a seat spring counts as at rest.
const SETTLE_POS: f32 = 0.002;
const SETTLE_VEL: f32 = 0.02;

fn settled(state: SpringState, target: f32) -> bool {
    (state.pos - target).abs() < SETTLE_POS && state.vel.abs() < SETTLE_VEL
}

/// Steps `state` by `dt`; snaps onto `target` once at rest. Returns whether it
/// is still moving.
pub(crate) fn step_spring(state: &mut SpringState, target: f32, spring: Spring, dt: f32) -> bool {
    *state = spring_step(*state, target, spring, dt);
    if settled(*state, target) {
        *state = SpringState {
            pos: target,
            vel: 0.,
        };
        false
    } else {
        true
    }
}

/// The motion of one seat. `y` is in slot units (the seat's index), `scale` is
/// the appear and disappear scale, `interact` the hover and press scale.
#[derive(Clone, Debug)]
struct SeatMotion {
    key: String,
    present: bool,
    y_target: f32,
    y: SpringState,
    scale: SpringState,
    interact: SpringState,
    hover: bool,
    pressed: bool,
    /// The seat's panel is open: it stays at `OPEN_SCALE`.
    open: bool,
}

/// The hover, press and open scale of a seat: a press shrinks it, an open seat
/// is the largest, a hovered one a little larger than at rest.
pub(crate) fn interact_scale(pressed: bool, open: bool, hover: bool) -> f32 {
    if pressed {
        PRESS_SCALE
    } else if open {
        OPEN_SCALE
    } else if hover {
        HOVER_SCALE
    } else {
        1.
    }
}

impl SeatMotion {
    fn scale_target(&self) -> f32 {
        if self.present { 1. } else { 0. }
    }

    fn interact_target(&self) -> f32 {
        interact_scale(self.pressed, self.open, self.hover)
    }

    fn snap(&mut self) {
        self.y = SpringState {
            pos: self.y_target,
            vel: 0.,
        };
        self.scale = SpringState {
            pos: self.scale_target(),
            vel: 0.,
        };
        self.interact = SpringState {
            pos: self.interact_target(),
            vel: 0.,
        };
    }
}

/// Where and how large a seat is drawn right now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SeatPose {
    pub key: String,
    /// The seat's slot, fractional while it moves.
    pub index: f32,
    /// Appear, disappear, hover and press scale together; never negative.
    pub scale: f32,
    /// False for a seat that left the roster and is shrinking away: it takes
    /// no clicks.
    pub present: bool,
}

/// The springs of every seat of the dock. The view feeds it the roster order
/// (`sync`), the pointer (`set_hover`, `set_pressed`) and time (`advance`).
#[derive(Clone, Debug, Default)]
pub(crate) struct SeatMotions {
    seats: Vec<SeatMotion>,
}

impl SeatMotions {
    /// The roster is now `keys`, in order. A new seat appears from scale 0, a
    /// seat that moved springs to its slot, a seat that left shrinks to 0 in
    /// place. Under reduced motion every value jumps to its end.
    pub(crate) fn sync(&mut self, keys: &[String], reduced: Reduced) {
        let springs = reduced.springs();
        for seat in &mut self.seats {
            seat.present = keys.contains(&seat.key);
            if !seat.present {
                // A seat that left cannot be hovered or pressed; one that comes
                // back during its shrink must not stay at the hover scale.
                seat.hover = false;
                seat.pressed = false;
                seat.open = false;
            }
        }
        for (index, key) in keys.iter().enumerate() {
            let target = index as f32;
            if let Some(seat) = self.seats.iter_mut().find(|s| &s.key == key) {
                seat.y_target = target;
                continue;
            }
            let mut seat = SeatMotion {
                key: key.clone(),
                present: true,
                y_target: target,
                y: SpringState {
                    pos: target,
                    vel: 0.,
                },
                scale: SpringState { pos: 0., vel: 0. },
                interact: SpringState { pos: 1., vel: 0. },
                hover: false,
                pressed: false,
                open: false,
            };
            if !springs {
                seat.snap();
            }
            self.seats.push(seat);
        }
        if !springs {
            self.snap();
        }
    }

    fn snap(&mut self) {
        self.seats.retain(|s| s.present);
        for seat in &mut self.seats {
            seat.snap();
        }
    }

    pub(crate) fn set_hover(&mut self, key: &str, hover: bool, reduced: Reduced) {
        if let Some(seat) = self.seats.iter_mut().find(|s| s.key == key) {
            seat.hover = hover;
            if !reduced.springs() {
                seat.snap();
            }
        }
    }

    /// The seat's panel opened or closed.
    pub(crate) fn set_open(&mut self, key: &str, open: bool, reduced: Reduced) {
        if let Some(seat) = self.seats.iter_mut().find(|s| s.key == key)
            && seat.open != open
        {
            seat.open = open;
            if !reduced.springs() {
                seat.snap();
            }
        }
    }

    pub(crate) fn set_pressed(&mut self, key: &str, pressed: bool, reduced: Reduced) {
        if let Some(seat) = self.seats.iter_mut().find(|s| s.key == key) {
            seat.pressed = pressed;
            if !reduced.springs() {
                seat.snap();
            }
        }
    }

    /// Steps every spring by `dt` seconds. Returns whether anything still
    /// moves, so the caller asks for another frame only then. A seat that left
    /// is dropped once it has shrunk to nothing.
    pub(crate) fn advance(&mut self, dt: f32, reduced: Reduced) -> bool {
        if !reduced.springs() {
            self.snap();
            return false;
        }
        let mut moving = false;
        for seat in &mut self.seats {
            let scale_spring = if seat.present { APPEAR } else { DISAPPEAR };
            let target = seat.scale_target();
            moving |= step_spring(&mut seat.scale, target, scale_spring, dt);
            moving |= step_spring(&mut seat.y, seat.y_target, REORDER, dt);
            let target = seat.interact_target();
            moving |= step_spring(&mut seat.interact, target, SCALE_SPRING, dt);
        }
        self.seats
            .retain(|s| s.present || s.scale.pos != 0. || s.scale.vel != 0.);
        moving
    }

    /// Whether any spring still has somewhere to go.
    pub(crate) fn is_moving(&self) -> bool {
        self.seats.iter().any(|s| {
            !settled(s.scale, s.scale_target())
                || !settled(s.y, s.y_target)
                || !settled(s.interact, s.interact_target())
        })
    }

    pub(crate) fn poses(&self) -> Vec<SeatPose> {
        self.seats
            .iter()
            .map(|s| SeatPose {
                key: s.key.clone(),
                index: s.y.pos,
                scale: s.scale.pos.max(0.) * s.interact.pos.max(0.),
                present: s.present,
            })
            .collect()
    }

    pub(crate) fn pose(&self, key: &str) -> Option<SeatPose> {
        self.poses().into_iter().find(|p| p.key == key)
    }
}

/// The dock after a drag is let go: it follows the pointer with a light spring
/// and settles on its rest position (spec 9, "Drag release"). `pos` is the
/// dock's offset along the edge, in px or in the saved 0..1 offset, whichever
/// the caller uses.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DragRelease {
    state: SpringState,
    target: f32,
}

impl DragRelease {
    /// Released at `from` with the pointer's `velocity`, resting at `to`.
    pub(crate) fn new(from: f32, velocity: f32, to: f32) -> Self {
        Self {
            state: SpringState {
                pos: from,
                vel: velocity,
            },
            target: to,
        }
    }

    /// Moves the rest position, keeping the position and velocity (the pointer
    /// moved on while the dock was still following it).
    pub(crate) fn retarget(&mut self, to: f32) {
        self.target = to;
    }

    /// Puts the dock at `pos` moving at `velocity` and resting there: it
    /// follows the pointer exactly while the button is held.
    pub(crate) fn track(&mut self, pos: f32, velocity: f32) {
        self.state = SpringState { pos, vel: velocity };
        self.target = pos;
    }

    /// Where the dock is now.
    pub(crate) fn position(&self) -> f32 {
        self.state.pos
    }

    /// How fast the dock is moving now, in units per second.
    pub(crate) fn velocity(&self) -> f32 {
        self.state.vel
    }

    /// Steps by `dt`; the new position and whether it is still moving. Under
    /// reduced motion the dock jumps to its rest position.
    pub(crate) fn advance(&mut self, dt: f32, reduced: Reduced) -> (f32, bool) {
        if !reduced.springs() {
            self.state = SpringState {
                pos: self.target,
                vel: 0.,
            };
            return (self.target, false);
        }
        // Rest is judged in the caller's unit through a small tolerance.
        let moving = step_spring(&mut self.state, self.target, DRAG_RELEASE, dt);
        (self.state.pos, moving)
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
        assert_eq!((NECK_SLIDE.stiffness, NECK_SLIDE.damping), (210., 13.));
        assert_eq!((MODE.stiffness, MODE.damping), (170., 19.));
    }

    #[test]
    fn scalar_constants_match_the_spec() {
        assert_eq!(HOVER_SCALE, 1.06);
        assert_eq!(PRESS_SCALE, 0.92);
        assert_eq!(SCALE_MS, 160);
        assert_eq!((CONTENT_FADE_START, CONTENT_FADE_END), (0.86, 1.));
        assert_eq!(SWITCH_FADE_SECS, 0.34);
        assert_eq!(CONTENT_SLIDE_PX, 8.);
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

    const FRAME: f32 = 1. / 60.;
    const FULL: Reduced = Reduced {
        reduce_motion: false,
    };
    const REDUCED: Reduced = Reduced {
        reduce_motion: true,
    };

    fn keys(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    /// Steps until nothing moves; the number of frames it took.
    fn settle(m: &mut SeatMotions) -> usize {
        for frame in 0..1_000 {
            if !m.advance(FRAME, FULL) {
                return frame;
            }
        }
        panic!("the seats never settled");
    }

    #[test]
    fn a_new_seat_appears_from_scale_zero_with_a_wobble() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a"]), FULL);
        assert_eq!(m.pose("a").unwrap().scale, 0.);
        let mut top: f32 = 0.;
        for _ in 0..600 {
            m.advance(FRAME, FULL);
            top = top.max(m.pose("a").unwrap().scale);
        }
        assert!(top > 1. && top < 1.3, "210/13 overshoots a little: {top}");
        assert_eq!(m.pose("a").unwrap().scale, 1.);
        assert!(!m.is_moving());
    }

    #[test]
    fn a_seat_that_leaves_shrinks_to_nothing_without_overshoot_and_is_dropped() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a", "b"]), FULL);
        settle(&mut m);
        m.sync(&keys(&["b"]), FULL);
        let gone = m.pose("a").unwrap();
        assert!(!gone.present, "it stays drawn while it shrinks");
        assert_eq!(gone.scale, 1.);
        let mut low: f32 = 1.;
        let mut last = 1.;
        for _ in 0..600 {
            if !m.advance(FRAME, FULL) {
                break;
            }
            let Some(pose) = m.pose("a") else { break };
            assert!(pose.scale <= last + 1e-6, "scale only falls");
            last = pose.scale;
            low = low.min(pose.scale);
        }
        assert!(low >= 0.);
        assert!(m.pose("a").is_none(), "dropped once it is gone");
        assert!(m.pose("b").is_some());
    }

    #[test]
    fn a_seat_that_comes_back_while_it_shrinks_grows_again() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a"]), FULL);
        settle(&mut m);
        m.sync(&[], FULL);
        for _ in 0..5 {
            m.advance(FRAME, FULL);
        }
        let mid = m.pose("a").unwrap().scale;
        m.sync(&keys(&["a"]), FULL);
        assert!(m.pose("a").unwrap().present);
        assert_eq!(m.pose("a").unwrap().scale, mid, "no jump");
        settle(&mut m);
        assert_eq!(m.pose("a").unwrap().scale, 1.);
    }

    #[test]
    fn a_reorder_springs_each_seat_from_its_old_slot_to_the_new_one() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a", "b", "c"]), FULL);
        settle(&mut m);
        m.sync(&keys(&["c", "a", "b"]), FULL);
        // Nothing jumps: they start where they were.
        assert_eq!(m.pose("a").unwrap().index, 0.);
        assert_eq!(m.pose("c").unwrap().index, 2.);
        m.advance(FRAME, FULL);
        let c = m.pose("c").unwrap().index;
        assert!(c < 2. && c > 1.5, "{c}");
        settle(&mut m);
        assert_eq!(m.pose("c").unwrap().index, 0.);
        assert_eq!(m.pose("a").unwrap().index, 1.);
        assert_eq!(m.pose("b").unwrap().index, 2.);
        // Reordering does not replay the appear.
        assert_eq!(m.pose("c").unwrap().scale, 1.);
    }

    #[test]
    fn a_new_seat_takes_its_slot_without_sliding_and_moves_the_others() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a"]), FULL);
        settle(&mut m);
        m.sync(&keys(&["new", "a"]), FULL);
        assert_eq!(m.pose("new").unwrap().index, 0.);
        assert_eq!(m.pose("a").unwrap().index, 0., "a starts at its old slot");
        m.advance(FRAME, FULL);
        assert!(m.pose("a").unwrap().index > 0.);
    }

    #[test]
    fn the_open_seat_settles_at_scale_1_12_and_returns_to_1_when_closed() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a", "b"]), FULL);
        settle(&mut m);
        m.set_open("a", true, FULL);
        settle(&mut m);
        assert_eq!(m.pose("a").unwrap().scale, OPEN_SCALE);
        assert_eq!(OPEN_SCALE, 1.12);
        assert_eq!(m.pose("b").unwrap().scale, 1.);
        // Hover does not shrink it, a press does.
        m.set_hover("a", true, FULL);
        settle(&mut m);
        assert_eq!(m.pose("a").unwrap().scale, OPEN_SCALE);
        m.set_pressed("a", true, FULL);
        settle(&mut m);
        assert_eq!(m.pose("a").unwrap().scale, PRESS_SCALE);
        m.set_pressed("a", false, FULL);
        m.set_hover("a", false, FULL);
        m.set_open("a", false, FULL);
        settle(&mut m);
        assert_eq!(m.pose("a").unwrap().scale, 1.);
    }

    #[test]
    fn the_open_scale_jumps_under_reduced_motion() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a"]), REDUCED);
        m.set_open("a", true, REDUCED);
        assert_eq!(m.pose("a").unwrap().scale, OPEN_SCALE);
    }

    #[test]
    fn interact_scale_ranks_press_over_open_over_hover() {
        assert_eq!(interact_scale(false, false, false), 1.);
        assert_eq!(interact_scale(false, false, true), HOVER_SCALE);
        assert_eq!(interact_scale(false, true, true), OPEN_SCALE);
        assert_eq!(interact_scale(true, true, true), PRESS_SCALE);
    }

    #[test]
    fn hover_and_press_scale_to_their_values_within_the_scale_time() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a"]), FULL);
        settle(&mut m);
        m.set_hover("a", true, FULL);
        let frames = (SCALE_MS as f32 / 1000. / FRAME).round() as usize;
        for _ in 0..frames {
            m.advance(FRAME, FULL);
        }
        let hovered = m.pose("a").unwrap().scale;
        assert!(
            (hovered - HOVER_SCALE).abs() < 0.01 * (HOVER_SCALE - 1.),
            "{hovered}"
        );
        m.set_pressed("a", true, FULL);
        for _ in 0..frames {
            m.advance(FRAME, FULL);
        }
        let pressed = m.pose("a").unwrap().scale;
        assert!(
            (pressed - PRESS_SCALE).abs() < 0.02 * (HOVER_SCALE - PRESS_SCALE),
            "{pressed}"
        );
        // Let go while still hovering: back to the hover scale, then to 1.
        m.set_pressed("a", false, FULL);
        settle(&mut m);
        assert_eq!(m.pose("a").unwrap().scale, HOVER_SCALE);
        m.set_hover("a", false, FULL);
        settle(&mut m);
        assert_eq!(m.pose("a").unwrap().scale, 1.);
    }

    #[test]
    fn the_scale_spring_does_not_overshoot() {
        let mut s = SpringState { pos: 1., vel: 0. };
        for _ in 0..600 {
            s = spring_step(s, HOVER_SCALE, SCALE_SPRING, FRAME);
            assert!(s.pos <= HOVER_SCALE + 1e-4, "{s:?}");
        }
    }

    #[test]
    fn disappear_and_reorder_springs_are_not_wobbly_past_a_small_bound() {
        let mut d = SpringState { pos: 1., vel: 0. };
        let mut low: f32 = 1.;
        for _ in 0..600 {
            d = spring_step(d, 0., DISAPPEAR, FRAME);
            low = low.min(d.pos);
        }
        assert!(low > -1e-3, "{low}");
        let mut r = SpringState { pos: 0., vel: 0. };
        let mut high: f32 = 0.;
        for _ in 0..600 {
            r = spring_step(r, 1., REORDER, FRAME);
            high = high.max(r.pos);
        }
        assert!(high < 1.05, "{high}");
    }

    #[test]
    fn reduced_motion_jumps_every_value_to_its_end() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a", "b"]), REDUCED);
        assert_eq!(m.pose("a").unwrap().scale, 1.);
        assert!(!m.is_moving());
        m.sync(&keys(&["b", "a"]), REDUCED);
        assert_eq!(m.pose("a").unwrap().index, 1.);
        assert_eq!(m.pose("b").unwrap().index, 0.);
        m.set_hover("a", true, REDUCED);
        assert_eq!(m.pose("a").unwrap().scale, HOVER_SCALE);
        m.set_pressed("a", true, REDUCED);
        assert_eq!(m.pose("a").unwrap().scale, PRESS_SCALE);
        m.sync(&keys(&["b"]), REDUCED);
        assert!(m.pose("a").is_none(), "a seat that left is gone at once");
        assert!(!m.advance(FRAME, REDUCED));
    }

    #[test]
    fn switching_to_reduced_motion_mid_spring_snaps_to_the_end() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a"]), FULL);
        m.advance(FRAME, FULL);
        assert!(m.pose("a").unwrap().scale < 1.);
        assert!(!m.advance(FRAME, REDUCED));
        assert_eq!(m.pose("a").unwrap().scale, 1.);
    }

    #[test]
    fn a_step_in_one_or_two_halves_is_the_same_for_the_seats() {
        let mut one = SeatMotions::default();
        let mut two = SeatMotions::default();
        for m in [&mut one, &mut two] {
            m.sync(&keys(&["a"]), FULL);
        }
        one.advance(1. / 30., FULL);
        two.advance(1. / 60., FULL);
        two.advance(1. / 60., FULL);
        let (a, b) = (one.pose("a").unwrap().scale, two.pose("a").unwrap().scale);
        assert!((a - b).abs() < 1e-3);
    }

    #[test]
    fn drag_release_settles_on_the_rest_position_with_a_light_spring() {
        let mut d = DragRelease::new(0.2, 0., 0.5);
        let mut top: f32 = 0.;
        let mut moving = true;
        let mut pos = 0.;
        for _ in 0..600 {
            (pos, moving) = d.advance(FRAME, FULL);
            top = top.max(pos);
            if !moving {
                break;
            }
        }
        assert!(!moving);
        assert_eq!(pos, 0.5);
        assert!(
            top < 0.5 + 0.02,
            "300/30 is nearly critically damped: {top}"
        );
    }

    #[test]
    fn drag_release_keeps_the_release_velocity_and_jumps_when_reduced() {
        let mut d = DragRelease::new(0.2, 2., 0.2);
        let (pos, _) = d.advance(FRAME, FULL);
        assert!(pos > 0.2, "it carries on in the direction of the release");
        let mut r = DragRelease::new(0.2, 2., 0.5);
        assert_eq!(r.advance(FRAME, REDUCED), (0.5, false));
    }

    #[test]
    fn a_seat_that_comes_back_during_its_shrink_does_not_keep_the_hover_scale() {
        let mut m = SeatMotions::default();
        m.sync(&keys(&["a"]), FULL);
        settle(&mut m);
        m.set_hover("a", true, FULL);
        m.set_pressed("a", true, FULL);
        m.sync(&[], FULL);
        m.advance(FRAME, FULL);
        m.sync(&keys(&["a"]), FULL);
        settle(&mut m);
        assert_eq!(m.pose("a").unwrap().scale, 1.);
    }
}
