//! The motion of the panel that opens from a seat (spec 8.2, 9, 10.2). Pure
//! math: the controller feeds it elapsed time and applies the [`Frame`] it
//! returns. Nothing here reads the clock or the OS, so every test drives it with
//! explicit steps.
//!
//! Progress `p` runs from 0 (the ghost is the seat) to 1 (the ghost is the
//! panel). Opening aims at 1 with the open spring, closing aims at 0 with the
//! close spring. A click during an animation only changes the aim: the position
//! and the velocity carry over, so nothing queues.
use super::motion::{
    CLOSE, CONTENT_FADE_AT, OPEN, REDUCED_FADE_MS, REDUCED_TRANSLATE_PX, Reduced, Spring,
};
use super::neck::{self, Scene};
use super::placement::{Edge, Rect, ghost_rect};

/// A ghost frame is not set while the next one is closer than this to the last
/// applied one, and the animation ends once the ghost is this close to its
/// target (spec 8.2: no `setFrame` when less than 1 px remains).
pub(crate) const MIN_FRAME_STEP_PX: f32 = 1.;
/// While closing for a seat switch, the ghost swaps to the new seat once its
/// progress is at or below this, so it still has speed to carry into the grow.
pub(crate) const SWITCH_SWAP_AT: f32 = 0.18;
/// Slower than this (progress per second) counts as at rest.
const REST_SPEED: f32 = 0.05;
/// A step is split so the integration stays stable at any frame time.
const MAX_SUBSTEP: f32 = 1. / 240.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpringState {
    pub pos: f32,
    pub vel: f32,
}

/// Advances a unit-mass spring by `dt` seconds towards `target`.
pub(crate) fn spring_step(state: SpringState, target: f32, spring: Spring, dt: f32) -> SpringState {
    let mut s = state;
    let mut left = dt.max(0.);
    while left > 0. {
        let h = left.min(MAX_SUBSTEP);
        let force = -spring.stiffness * (s.pos - target) - spring.damping * s.vel;
        s.vel += force / spring.mass * h;
        s.pos += s.vel * h;
        left -= h;
    }
    s
}

/// The largest distance, in px, between a side of `a` and the same side of `b`.
pub(crate) fn rect_distance(a: Rect, b: Rect) -> f32 {
    (a.x - b.x)
        .abs()
        .max((a.y - b.y).abs())
        .max((a.w - b.w).abs())
        .max((a.h - b.h).abs())
}

/// Whether `next` is worth a `setFrame` after `applied`: not when it is less
/// than 1 px away from what the window already has.
pub(crate) fn needs_frame(applied: Option<Rect>, next: Rect) -> bool {
    applied.is_none_or(|last| rect_distance(last, next) >= MIN_FRAME_STEP_PX)
}

/// How opaque the real panel is at progress `p`: it fades in over the last
/// 14 percent of the open, and out over the first 14 percent of the close.
pub(crate) fn panel_alpha(p: f32) -> f32 {
    ((p - CONTENT_FADE_AT) / (1. - CONTENT_FADE_AT)).clamp(0., 1.)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Opening,
    Closing,
}

/// What to apply for one tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    /// Set the ghost window to this frame. `None`: leave it as it is.
    pub ghost: Option<Rect>,
    /// The ghost window is shown. False under reduced motion and once settled.
    pub ghost_visible: bool,
    /// What the ghost window shows: the frame, the body and the neck between
    /// the seat and the panel. `None`: nothing, the window is ordered out. It
    /// stays `Some` (neck only) while the open panel rests, and is always
    /// `None` under reduced motion.
    pub scene: Option<Scene>,
    /// `alphaValue` of the real panel.
    pub panel_alpha: f32,
    /// Reduced motion only: how far the real panel is translated from its
    /// place, towards the seat (x, y in px). Zero otherwise.
    pub panel_offset: (f32, f32),
    /// A seat switch reached the point where the old content is gone: the
    /// controller moves the real panel to the new seat now, while it is hidden.
    pub swapped: bool,
    /// The animation ended; nothing more to apply and no more ticks needed.
    pub done: bool,
}

/// One open or close of the dock panel.
#[derive(Clone, Debug)]
pub(crate) struct PanelMotion {
    /// Fade and translate instead of the ghost frame (10.2).
    reduced: bool,
    /// The resting neck is not drawn: the seat is gone or scrolled out.
    neck_hidden: bool,
    direction: Direction,
    seat: Rect,
    panel: Rect,
    edge: Edge,
    state: SpringState,
    applied: Option<Rect>,
    /// A seat switch: once the ghost is back in the current seat it opens
    /// from this seat instead of ending.
    next: Option<(Rect, Rect)>,
}

impl PanelMotion {
    /// The panel opens out of `seat` into `panel`. `edge` is the dock's edge.
    pub(crate) fn open(seat: Rect, panel: Rect, edge: Edge, motion: Reduced) -> Self {
        Self {
            reduced: !motion.ghost_frame(),
            neck_hidden: false,
            direction: Direction::Opening,
            seat,
            panel,
            edge,
            state: SpringState { pos: 0., vel: 0. },
            applied: None,
            next: None,
        }
    }

    /// Whether this motion is the reduced fade, decided when it started.
    pub(crate) fn is_reduced(&self) -> bool {
        self.reduced
    }

    pub(crate) fn direction(&self) -> Direction {
        self.direction
    }

    pub(crate) fn progress(&self) -> f32 {
        self.state.pos
    }

    /// A click during the animation: aim the other way from where it is.
    pub(crate) fn retarget(&mut self, direction: Direction) {
        self.direction = direction;
        self.next = None;
    }

    /// Another seat was clicked while this panel is open: shrink into the
    /// current seat, then grow from `seat` into `panel`.
    pub(crate) fn switch_to(&mut self, seat: Rect, panel: Rect) {
        self.direction = Direction::Closing;
        self.next = Some((seat, panel));
    }

    /// The seat the ghost shrinks into moved (the roster reordered or the
    /// column scrolled while the panel was open): aim at where it is now.
    pub(crate) fn retarget_seat(&mut self, seat: Rect) {
        self.seat = seat;
    }

    /// The scene of a panel that rests open: the static neck, no body.
    pub(crate) fn resting_scene(&self) -> Option<Scene> {
        self.scene(self.panel, 1., false)
    }

    pub(crate) fn seat(&self) -> Rect {
        self.seat
    }

    /// The seat is gone or scrolled out of the dock: no resting neck.
    pub(crate) fn set_neck_hidden(&mut self, hidden: bool) {
        self.neck_hidden = hidden;
    }

    pub(crate) fn neck_hidden(&self) -> bool {
        self.neck_hidden
    }

    /// Reduce motion turned on while the panel rests: there is no neck then.
    pub(crate) fn reduce(&mut self) {
        self.reduced = true;
    }

    /// The same panel moved to another seat with no animation in between
    /// (the dock moved, or the display changed): only the geometry changes.
    pub(crate) fn set_geometry(&mut self, seat: Rect, panel: Rect, edge: Edge) {
        self.seat = seat;
        self.panel = panel;
        self.edge = edge;
    }

    fn target(&self) -> f32 {
        match self.direction {
            Direction::Opening => 1.,
            Direction::Closing => 0.,
        }
    }

    fn spring(&self) -> Spring {
        match self.direction {
            Direction::Opening => OPEN,
            Direction::Closing => CLOSE,
        }
    }

    /// Where the real panel is translated to, towards the seat, under reduced
    /// motion. The panel sits on the side of the dock that faces the centre.
    fn offset(&self, p: f32) -> (f32, f32) {
        let away = (1. - p) * REDUCED_TRANSLATE_PX;
        match self.edge {
            Edge::Right => (away, 0.),
            Edge::Left => (-away, 0.),
        }
    }

    /// The ghost window's content for a ghost at `rect` and progress `p`: the
    /// neck follows the same rect and progress as the ghost body, so it shrinks
    /// into the seat on close. `body` is false once the real panel is there.
    /// Nothing under reduced motion (no ghost frame, so no neck either).
    fn scene(&self, rect: Rect, p: f32, body: bool) -> Option<Scene> {
        if self.reduced || (!body && self.neck_hidden) {
            return None;
        }
        let neck = neck::neck(self.seat, rect, self.edge, p, false);
        neck::scene(self.seat, rect, body, neck)
    }

    /// Steps the animation by `dt` seconds and says what to apply.
    pub(crate) fn advance(&mut self, dt: f32) -> Frame {
        if self.reduced {
            return self.advance_reduced(dt);
        }
        let target = self.target();
        self.state = spring_step(self.state, target, self.spring(), dt);
        let p = self.state.pos;
        let rect = ghost_rect(self.seat, self.panel, p);
        let aim = if target == 1. { self.panel } else { self.seat };
        let near = rect_distance(rect, aim) < MIN_FRAME_STEP_PX;
        if p <= SWITCH_SWAP_AT
            && self.direction == Direction::Closing
            && let Some((seat, panel)) = self.next.take()
        {
            // A seat switch (8.2): one continuous motion. The ghost is nearly
            // back in the old seat but still moving fast, so it turns round
            // there and keeps its speed (no stop in between) as it grows out of
            // the new seat.
            self.seat = seat;
            self.panel = panel;
            self.direction = Direction::Opening;
            // The progress stays where it is: the ghost keeps its size and only
            // changes seat, so nothing snaps to seat size.
            self.state = SpringState {
                pos: p,
                vel: self.state.vel.abs(),
            };
            let start = ghost_rect(self.seat, self.panel, p);
            self.applied = Some(start);
            return Frame {
                ghost: Some(start),
                ghost_visible: true,
                scene: self.scene(start, p, true),
                panel_alpha: 0.,
                panel_offset: (0., 0.),
                swapped: true,
                done: false,
            };
        }
        let settled = near && self.state.vel.abs() < REST_SPEED;
        if settled {
            // Less than 1 px remains: no further `setFrame`.
            self.state = SpringState {
                pos: target,
                vel: 0.,
            };
            return Frame {
                ghost: None,
                ghost_visible: false,
                // An open panel keeps its neck, drawn statically; a closed one has none.
                scene: self.scene(self.panel, target, false),
                panel_alpha: target,
                panel_offset: (0., 0.),
                swapped: false,
                done: true,
            };
        }
        // No `setFrame` while less than 1 px remains to the target, or when the
        // window already has this frame to within 1 px.
        let ghost = (rect_distance(rect, aim) >= MIN_FRAME_STEP_PX
            && needs_frame(self.applied, rect))
        .then_some(rect);
        if let Some(rect) = ghost {
            self.applied = Some(rect);
        }
        Frame {
            ghost,
            ghost_visible: true,
            scene: self.scene(rect, p, true),
            panel_alpha: panel_alpha(p),
            panel_offset: (0., 0.),
            swapped: false,
            done: false,
        }
    }

    /// Reduced motion (10.2): no ghost, no spring. The panel fades linearly
    /// over `REDUCED_FADE_MS` and slides `REDUCED_TRANSLATE_PX` into place.
    fn advance_reduced(&mut self, dt: f32) -> Frame {
        let step = dt.max(0.) / (REDUCED_FADE_MS as f32 / 1000.);
        let p = match self.direction {
            Direction::Opening => (self.state.pos + step).min(1.),
            Direction::Closing => (self.state.pos - step).max(0.),
        };
        self.state = SpringState { pos: p, vel: 0. };
        let done = p == self.target();
        if done
            && self.direction == Direction::Closing
            && let Some((seat, panel)) = self.next.take()
        {
            self.seat = seat;
            self.panel = panel;
            self.direction = Direction::Opening;
            return Frame {
                ghost: None,
                ghost_visible: false,
                scene: None,
                panel_alpha: 0.,
                panel_offset: self.offset(0.),
                swapped: true,
                done: false,
            };
        }
        Frame {
            ghost: None,
            ghost_visible: false,
            scene: None,
            panel_alpha: p,
            panel_offset: self.offset(p),
            swapped: false,
            done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1. / 60.;

    fn seat() -> Rect {
        Rect::new(956., 300., 44., 44.)
    }

    fn panel() -> Rect {
        Rect::new(504., 120., 440., 560.)
    }

    fn other_seat() -> Rect {
        Rect::new(956., 500., 44., 44.)
    }

    fn other_panel() -> Rect {
        Rect::new(504., 240., 440., 560.)
    }

    /// Runs `motion` frame by frame until it is done; the frames it produced.
    fn run(motion: &mut PanelMotion) -> Vec<Frame> {
        let mut frames = Vec::new();
        for _ in 0..2_000 {
            let frame = motion.advance(FRAME);
            frames.push(frame);
            if frame.done {
                return frames;
            }
        }
        panic!("the animation never settled");
    }

    #[test]
    fn the_spring_settles_on_its_target() {
        let mut s = SpringState { pos: 0., vel: 0. };
        for _ in 0..600 {
            s = spring_step(s, 1., OPEN, FRAME);
        }
        assert!((s.pos - 1.).abs() < 1e-3, "{s:?}");
        assert!(s.vel.abs() < 1e-3);
    }

    #[test]
    fn the_open_spring_overshoots_a_little_and_the_close_spring_does_not() {
        let mut open = SpringState { pos: 0., vel: 0. };
        let mut close = SpringState { pos: 1., vel: 0. };
        let mut top: f32 = 0.;
        let mut bottom: f32 = 1.;
        for _ in 0..600 {
            open = spring_step(open, 1., OPEN, FRAME);
            close = spring_step(close, 0., CLOSE, FRAME);
            top = top.max(open.pos);
            bottom = bottom.min(close.pos);
        }
        assert!(top > 1. && top < 1.1, "{top}");
        // 280/33 is critically damped or close to it: no visible undershoot.
        assert!(bottom > -0.01, "{bottom}");
    }

    #[test]
    fn a_step_is_the_same_whether_it_is_one_or_two_halves() {
        let start = SpringState { pos: 0.2, vel: 1. };
        let whole = spring_step(start, 1., OPEN, 1. / 30.);
        let halves = spring_step(spring_step(start, 1., OPEN, 1. / 60.), 1., OPEN, 1. / 60.);
        assert!((whole.pos - halves.pos).abs() < 1e-4);
    }

    #[test]
    fn a_frame_less_than_one_px_from_the_applied_one_is_not_set() {
        let a = Rect::new(10., 10., 100., 100.);
        assert!(needs_frame(None, a));
        assert!(!needs_frame(Some(a), a));
        assert!(!needs_frame(Some(a), Rect::new(10.9, 10., 100., 100.)));
        assert!(!needs_frame(Some(a), Rect::new(10., 10., 100., 100.99)));
        assert!(needs_frame(Some(a), Rect::new(11., 10., 100., 100.)));
        assert!(needs_frame(Some(a), Rect::new(10., 10., 99., 100.)));
    }

    #[test]
    fn no_frame_is_set_once_less_than_one_px_remains() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        let frames = run(&mut m);
        for frame in &frames {
            if let Some(rect) = frame.ghost {
                assert!(
                    rect_distance(rect, panel()) >= MIN_FRAME_STEP_PX,
                    "set a frame {rect:?} less than 1 px from the panel"
                );
            }
        }
        let last = frames.last().unwrap();
        assert!(last.done);
        assert!(last.ghost.is_none(), "the final tick sets no frame");
        assert!(!last.ghost_visible, "the ghost is ordered out at the end");
        assert_eq!(last.panel_alpha, 1.);
    }

    #[test]
    fn consecutive_frames_differ_by_at_least_one_px() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        let set: Vec<Rect> = run(&mut m).iter().filter_map(|f| f.ghost).collect();
        assert!(set.len() > 5);
        for pair in set.windows(2) {
            assert!(rect_distance(pair[0], pair[1]) >= MIN_FRAME_STEP_PX);
        }
    }

    #[test]
    fn the_ghost_leaves_the_seat_and_ends_on_the_panel() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        let first = m.advance(FRAME);
        let start = first.ghost.expect("the first tick sets the first frame");
        // The seat-side edge stays with the seat while the rect grows.
        assert!((start.right() - seat().right()).abs() < 20.);
        assert!(start.w > seat().w && start.w < panel().w);
        assert!(first.ghost_visible);
        assert_eq!(first.panel_alpha, 0.);
        let frames = run(&mut m);
        assert!(frames.last().unwrap().done);
        assert!((m.progress() - 1.).abs() < 1e-6);
    }

    #[test]
    fn the_real_panel_fades_in_only_after_86_percent() {
        assert_eq!(panel_alpha(0.), 0.);
        assert_eq!(panel_alpha(0.86), 0.);
        assert!(panel_alpha(0.9) > 0. && panel_alpha(0.9) < 1.);
        assert_eq!(panel_alpha(1.), 1.);
        assert_eq!(panel_alpha(1.04), 1.);
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        for frame in run(&mut m) {
            if frame.done {
                continue;
            }
            // The alpha follows the progress at every tick.
            assert!(frame.panel_alpha >= 0. && frame.panel_alpha <= 1.);
        }
    }

    #[test]
    fn closing_shrinks_back_into_the_seat_and_hides_the_panel() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        m.retarget(Direction::Closing);
        let first = m.advance(FRAME);
        assert!(first.ghost_visible);
        let frames = run(&mut m);
        let last = frames.last().unwrap();
        assert!(last.done);
        assert_eq!(last.panel_alpha, 0.);
        assert!(!last.ghost_visible);
        for frame in std::iter::once(&first).chain(&frames) {
            if let Some(rect) = frame.ghost {
                assert!(rect_distance(rect, seat()) >= MIN_FRAME_STEP_PX);
            }
        }
        assert!(m.progress().abs() < 1e-6);
    }

    #[test]
    fn a_click_during_the_open_retargets_from_where_the_spring_is() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        for _ in 0..8 {
            m.advance(FRAME);
        }
        let before = m.progress();
        assert!(before > 0. && before < 1.);
        m.retarget(Direction::Closing);
        assert_eq!(m.direction(), Direction::Closing);
        // No jump: the next position is one small step from the old one.
        m.advance(FRAME);
        assert!((m.progress() - before).abs() < 0.2);
        run(&mut m);
        assert!(m.progress().abs() < 1e-6);
    }

    #[test]
    fn switching_seats_shrinks_into_the_first_and_grows_from_the_second() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        let mut grew_from_b = false;
        let mut finished = false;
        let mut swaps = 0;
        for _ in 0..4_000 {
            let frame = m.advance(FRAME);
            if frame.swapped {
                swaps += 1;
                assert_eq!(frame.panel_alpha, 0., "swapped while the panel is hidden");
            }
            if let Some(rect) = frame.ghost
                // Below everything the ghost covered around the first seat.
                && rect.y > seat().bottom()
                && m.direction() == Direction::Opening
            {
                grew_from_b = true;
            }
            if frame.done {
                finished = true;
                break;
            }
        }
        assert!(finished);
        assert_eq!(swaps, 1);
        assert!(grew_from_b, "the ghost grew out of the second seat");
        assert!((m.progress() - 1.).abs() < 1e-6);
    }

    #[test]
    fn reduced_motion_has_no_ghost_and_no_spring() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(true));
        let frames = run(&mut m);
        for frame in &frames {
            assert!(frame.ghost.is_none());
            assert!(!frame.ghost_visible);
        }
        assert!(frames.last().unwrap().done);
    }

    #[test]
    fn reduced_motion_fades_over_120_ms_and_slides_24_px_into_place() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(true));
        let start = m.advance(0.);
        assert_eq!(start.panel_alpha, 0.);
        assert_eq!(start.panel_offset, (24., 0.));
        let half = m.advance(0.06);
        assert!((half.panel_alpha - 0.5).abs() < 1e-4);
        assert!((half.panel_offset.0 - 12.).abs() < 1e-3);
        assert!(!half.done);
        let end = m.advance(0.06);
        assert_eq!(end.panel_alpha, 1.);
        assert_eq!(end.panel_offset, (0., 0.));
        assert!(end.done);
    }

    #[test]
    fn reduced_motion_slides_towards_the_seat_side() {
        let mut left = PanelMotion::open(seat(), panel(), Edge::Left, Reduced::new(true));
        assert_eq!(left.advance(0.).panel_offset, (-24., 0.));
    }

    #[test]
    fn reduced_motion_closes_with_the_reverse() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(true));
        m.advance(1.);
        m.retarget(Direction::Closing);
        let half = m.advance(0.06);
        assert!((half.panel_alpha - 0.5).abs() < 1e-4);
        assert!(!half.done);
        let end = m.advance(0.06);
        assert_eq!(end.panel_alpha, 0.);
        assert_eq!(end.panel_offset, (24., 0.));
        assert!(end.done);
    }

    #[test]
    fn reduced_motion_switch_fades_out_then_in_at_the_new_seat() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(true));
        m.advance(1.);
        m.switch_to(other_seat(), other_panel());
        let out = m.advance(0.12);
        assert_eq!(out.panel_alpha, 0.);
        assert!(out.swapped, "the panel moves to the new seat while hidden");
        assert!(!out.done, "it opens again at the new seat");
        assert_eq!(m.direction(), Direction::Opening);
        assert!(m.advance(0.12).done);
    }

    #[test]
    fn a_seat_switch_is_one_continuous_spring_with_no_rest_in_between() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        let mut ticks_to_swap = 0;
        let mut swap_speed = 0.;
        for _ in 0..4_000 {
            ticks_to_swap += 1;
            let frame = m.advance(FRAME);
            if frame.swapped {
                swap_speed = m.state.vel;
                break;
            }
            assert!(m.progress() >= -0.05, "no undershoot past the seat");
        }
        assert!(
            swap_speed > 0.5,
            "a meaningful speed carries over: {swap_speed}"
        );
        assert_eq!(m.direction(), Direction::Opening);
        // The ghost starts out of the second seat and grows without a gap.
        let mut last = m.progress();
        for _ in 0..30 {
            m.advance(FRAME);
            assert!(m.progress() - last < 0.2, "no jump");
            last = m.progress();
        }
        assert!(ticks_to_swap < 60, "{ticks_to_swap}");
    }

    #[test]
    fn a_click_during_a_seat_switch_retargets_and_never_queues() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        for _ in 0..3 {
            m.advance(FRAME);
        }
        // A third seat while still shrinking replaces the pending one.
        let third_seat = Rect::new(956., 700., 44., 44.);
        let third_panel = Rect::new(504., 340., 440., 560.);
        m.switch_to(third_seat, third_panel);
        let mut swaps = 0;
        let mut frames = Vec::new();
        for _ in 0..4_000 {
            let frame = m.advance(FRAME);
            swaps += frame.swapped as usize;
            frames.push(frame);
            if frame.done {
                break;
            }
        }
        assert_eq!(swaps, 1, "one swap, to the last seat clicked");
        assert!(frames.last().unwrap().done);
        // It ended on the third seat's panel.
        assert!((m.progress() - 1.).abs() < 1e-6);
        assert_eq!(m.panel, third_panel);
        // A click on the open seat while it switches closes instead of switching.
        let mut c = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut c);
        c.switch_to(other_seat(), other_panel());
        c.advance(FRAME);
        c.retarget(Direction::Opening);
        let frames = run(&mut c);
        assert!(
            frames.iter().all(|f| !f.swapped),
            "the pending switch is dropped"
        );
        assert_eq!(c.panel, panel());
    }

    #[test]
    fn a_switch_while_the_new_seat_is_growing_turns_round_from_where_it_is() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        while !m.advance(FRAME).swapped {}
        for _ in 0..6 {
            m.advance(FRAME);
        }
        let before = m.progress();
        assert!(before > 0. && before < 1.);
        m.switch_to(seat(), panel());
        m.advance(FRAME);
        assert!((m.progress() - before).abs() < 0.2, "no jump");
        assert_eq!(m.direction(), Direction::Closing);
        let mut swapped = false;
        for _ in 0..4_000 {
            let f = m.advance(FRAME);
            swapped |= f.swapped;
            if f.done {
                break;
            }
        }
        assert!(swapped);
        assert_eq!(m.panel, panel());
    }

    #[test]
    fn the_ghost_keeps_its_size_across_a_seat_switch() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        let mut before: Option<Rect> = None;
        let mut biggest_step = 0.0_f32;
        for _ in 0..4_000 {
            let frame = m.advance(FRAME);
            if frame.swapped {
                let after = frame.ghost.expect("the swap sets a frame");
                let before = before.expect("a frame was set before the swap");
                assert!(
                    (after.w - before.w).abs() <= biggest_step + 1.
                        && (after.h - before.h).abs() <= biggest_step + 1.,
                    "size jumped from {before:?} to {after:?} (largest earlier step {biggest_step})"
                );
                assert!(after.w > 2. * other_seat().w, "not seat sized: {after:?}");
                return;
            }
            if let Some(rect) = frame.ghost {
                if let Some(last) = before {
                    biggest_step = biggest_step
                        .max((rect.w - last.w).abs())
                        .max((rect.h - last.h).abs());
                }
                before = Some(rect);
            }
        }
        panic!("never swapped");
    }

    #[test]
    fn closing_shrinks_into_the_seat_where_it_is_now() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        // The seat moved while the panel was open.
        m.retarget_seat(other_seat());
        m.retarget(Direction::Closing);
        let frames = run(&mut m);
        let last_set = frames.iter().rev().find_map(|f| f.ghost).unwrap();
        assert!(rect_distance(last_set, other_seat()) < 40., "{last_set:?}");
        assert!(rect_distance(last_set, seat()) > 100., "{last_set:?}");
    }

    #[test]
    fn the_neck_follows_the_ghost_while_it_moves_and_the_window_holds_both() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        let frames = run(&mut m);
        let mut saw_neck = false;
        for frame in &frames {
            if let Some(scene) = frame.scene {
                assert!(scene.window.contains_rect(&seat()));
                if let Some(body) = scene.body {
                    assert!(scene.window.contains_rect(&body));
                }
                if let Some(neck) = scene.neck {
                    saw_neck = true;
                    assert!(scene.window.contains_rect(&neck.bounds()));
                }
            }
        }
        assert!(saw_neck, "the neck never showed while opening");
    }

    #[test]
    fn an_open_panel_keeps_a_static_neck_and_no_ghost_body() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        let last = *run(&mut m).last().unwrap();
        assert!(!last.ghost_visible);
        let scene = last.scene.expect("the resting panel keeps its neck");
        assert!(scene.body.is_none() && scene.neck.is_some());
    }

    #[test]
    fn closing_shrinks_the_neck_into_the_seat_and_ends_with_none() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        m.retarget(Direction::Closing);
        let frames = run(&mut m);
        let last = frames.last().unwrap();
        assert!(last.done && last.scene.is_none());
        // Once the neck is gone it does not come back during the close.
        let mut gone = false;
        for frame in &frames {
            let has = frame.scene.is_some_and(|s| s.neck.is_some());
            assert!(!(gone && has), "the neck came back during the close");
            gone |= !has;
        }
        assert!(gone);
    }

    #[test]
    fn reduced_motion_has_no_neck_in_any_frame() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(true));
        assert!(run(&mut m).iter().all(|f| f.scene.is_none()));
        m.retarget(Direction::Closing);
        assert!(run(&mut m).iter().all(|f| f.scene.is_none()));
    }

    #[test]
    fn a_seat_switch_keeps_a_scene_throughout_and_anchors_the_neck_to_the_new_seat() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        let mut swapped = false;
        for _ in 0..2_000 {
            let frame = m.advance(FRAME);
            if frame.swapped {
                swapped = true;
            }
            if swapped && let Some(neck) = frame.scene.and_then(|s| s.neck) {
                let mid = (neck.seat_top.y + neck.seat_bottom.y) / 2.;
                assert!((mid - other_seat().center().y).abs() < 1e-3);
            }
            if frame.done {
                break;
            }
        }
        assert!(swapped);
    }

    #[test]
    fn retargeting_the_seat_re_anchors_the_resting_neck() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        let before = m.resting_scene().unwrap().neck.unwrap();
        m.retarget_seat(other_seat());
        let after = m.resting_scene().unwrap();
        let neck = after.neck.unwrap();
        let mid = (neck.seat_top.y + neck.seat_bottom.y) / 2.;
        assert!((mid - other_seat().center().y).abs() < 1e-3);
        assert_ne!(before, neck);
        assert!(after.window.contains_rect(&other_seat()));
        assert!(after.window.contains_rect(&neck.bounds()));
    }

    #[test]
    fn a_hidden_or_reduced_resting_neck_has_no_scene() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(false));
        run(&mut m);
        assert!(m.resting_scene().is_some());
        m.set_neck_hidden(true);
        assert!(m.resting_scene().is_none());
        m.set_neck_hidden(false);
        assert!(m.resting_scene().is_some());
        m.reduce();
        assert!(m.resting_scene().is_none());
    }
}
