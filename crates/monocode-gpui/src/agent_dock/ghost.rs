//! The motion of the panel that opens from a seat (spec 8.2, 9, 10.2). Pure
//! math: the controller feeds it elapsed time and applies the [`Frame`] it
//! returns. Nothing here reads the clock or the OS, so every test drives it with
//! explicit steps.
//!
//! Progress `p` runs from 0 (the shape is the seat, under nothing: the seat
//! stays visible) to 1 (the shape is the panel). Opening aims at 1 with the
//! open spring, closing aims at 0 with the close spring. A click during an
//! animation only changes the aim: the position and the velocity carry over,
//! so nothing queues. The shape's geometry is `placement::drop_rect`: a droplet
//! leaves the seat, then grows to the panel.
//!
//! The real panel's content fades in and slides a few px into place only in the
//! last part of the open (`panel_alpha`, `content_offset`), while the shape
//! body underneath is already the panel. The panel's size is never animated.
//!
//! A seat switch while a panel is open does not close it and does not move it
//! (the panel is centred on the rail): the neck's height springs to the new
//! seat and the new chat, already swapped in by the controller, fades in from
//! nothing while rising a few px.
use super::motion::{
    CLOSE, CONTENT_FADE_END, CONTENT_FADE_START, CONTENT_SLIDE_PX, MODE, NECK_SLIDE, OPEN,
    REDUCED_FADE_MS, REDUCED_TRANSLATE_PX, Reduced, SWITCH_FADE_SECS, Spring,
};
use super::neck::{self, Scene};
use super::placement::{Edge, Rect, drop_rect, side_pad};

/// A shape frame is not set while the next one is closer than this to the last
/// applied one, and the animation ends once the shape is this close to its
/// target (spec 8.2: no `setFrame` when less than 1 px remains).
pub(crate) const MIN_FRAME_STEP_PX: f32 = 1.;
/// Slower than this (progress per second) counts as at rest.
const REST_SPEED: f32 = 0.05;
/// The neck's height is at rest when it is this close to the seat's (px) and
/// slower than `NECK_REST_SPEED` (px per second).
const NECK_REST_POS: f32 = 0.05;
const NECK_REST_SPEED: f32 = 0.5;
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

/// A smooth 0..1 ramp (smoothstep) of `x`, clamped.
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

/// An ease-out (cubic) ramp of `x`, clamped: fast first, then settling.
fn ease_out(x: f32) -> f32 {
    let u = 1. - x.clamp(0., 1.);
    1. - u * u * u
}

/// How opaque the real panel's content is at progress `p`: it ramps up between
/// `CONTENT_FADE_START` and `CONTENT_FADE_END` of the open, and down again on
/// close.
pub(crate) fn panel_alpha(p: f32) -> f32 {
    smooth((p - CONTENT_FADE_START) / (CONTENT_FADE_END - CONTENT_FADE_START))
}

/// Where the real panel's content sits for an `alpha`: `CONTENT_SLIDE_PX` away
/// from its place towards the seat at alpha 0, in place at alpha 1. `edge` is
/// the dock's edge: the seat is on that side of the panel.
pub(crate) fn content_offset(edge: Edge, alpha: f32) -> (f32, f32) {
    let away = (1. - alpha.clamp(0., 1.)) * CONTENT_SLIDE_PX;
    match edge {
        Edge::Right => (away, 0.),
        Edge::Left => (-away, 0.),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Opening,
    Closing,
}

/// What to apply for one tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    /// The shape body's rect, set when it moved by 1 px or more since the last
    /// one. `None`: nothing new to set.
    pub ghost: Option<Rect>,
    /// The shape window is shown. False under reduced motion and once settled.
    pub ghost_visible: bool,
    /// What the shape window shows: the body and the neck between the rail and
    /// the panel, as one shape. `None`: nothing, the window is ordered out. It
    /// stays `Some` (neck only) while the open panel rests, and is always
    /// `None` under reduced motion.
    pub scene: Option<Scene>,
    /// `alphaValue` of the real panel window. A seat switch keeps it up: the
    /// panel's fill stays visible and only the chat inside fades.
    pub panel_alpha: f32,
    /// The opacity of the chat inside the panel, on top of `panel_alpha`: 1
    /// except while a new chat fades in after a seat switch (then the window
    /// stays opaque and this goes from 0 to 1).
    pub content_alpha: f32,
    /// How far the chat is translated from its place (x, y in px): it slides
    /// in from the seat side on open, a new chat rises from below on a switch,
    /// and it is zero at rest. The chat moves inside the panel, never the
    /// window, so the panel never hangs past the shape body under it; only
    /// under reduced motion (`window_slide`, no shape) does the window move.
    pub panel_offset: (f32, f32),
    /// `panel_offset` moves the panel window instead of the chat (reduced
    /// motion: there is no shape for the window to hang past).
    pub window_slide: bool,
    /// Apply `panel_offset` now. False while the content fades out (a close):
    /// it fades in place, so a panel the user dragged away never jumps.
    pub move_panel: bool,
    /// The animation ended; nothing more to apply and no more ticks needed.
    pub done: bool,
}

/// One open or close of the dock panel.
#[derive(Clone, Debug)]
pub(crate) struct PanelMotion {
    /// Fade and translate instead of the shape (10.2).
    reduced: bool,
    /// The resting neck is not drawn: the seat is gone or scrolled out.
    neck_hidden: bool,
    direction: Direction,
    seat: Rect,
    panel: Rect,
    edge: Edge,
    state: SpringState,
    /// 0 while the shape follows its open path, 1 on its close path; it follows
    /// the direction with the `MODE` spring, so a turn round does not jump.
    mode: SpringState,
    /// The neck's centre height; it follows the open seat's with `NECK_SLIDE`.
    neck_y: SpringState,
    /// The centre height of the seat the droplet leaves from and returns to.
    /// It is the seat's own, except after a switch while the panel still opens
    /// or closes: it then springs to the new seat like the neck, so the
    /// droplet's top and bottom never jump by a seat pitch in one frame.
    anchor_y: SpringState,
    applied: Option<Rect>,
    /// A seat switch: how far the new chat's fade in has run, 0..1, linear in
    /// time (the easing is applied to it).
    switch: Option<f32>,
    /// The content never shows more than this while the shape closes: a close
    /// that starts in the middle of a seat switch continues from where the
    /// content is.
    cap: f32,
    /// The chat's vertical offset a close that starts in the middle of a seat
    /// switch holds while the content fades out, so it never jumps (px).
    hold_y: f32,
    /// The dock shape's straight vertical extent `(top, bottom)`, when known:
    /// the neck stays inside it, off the rounded corners, even for a seat the
    /// column scrolled out and clamped to the shape's end.
    shape_span: Option<(f32, f32)>,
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
            mode: SpringState { pos: 0., vel: 0. },
            neck_y: SpringState {
                pos: seat.center().y,
                vel: 0.,
            },
            applied: None,
            anchor_y: SpringState {
                pos: seat.center().y,
                vel: 0.,
            },
            switch: None,
            cap: 1.,
            hold_y: 0.,
            shape_span: None,
        }
    }

    /// Tells the motion where the dock shape starts and ends (its top below the
    /// handle zone, and its bottom), so the neck keeps off the rounded corners
    /// and the droplet knows the rail's room. Returns whether the span changed,
    /// so the resting neck needs a new scene.
    pub(crate) fn set_shape_span(&mut self, span: (f32, f32)) -> bool {
        let changed = self
            .shape_span
            .is_none_or(|old| (old.0 - span.0).abs() > 0.01 || (old.1 - span.1).abs() > 0.01);
        self.shape_span = Some(span);
        changed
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
        if let Some(c) = self.switch {
            // A turn back to open is already what a switch does. A close
            // continues from the opacity the new chat has.
            if direction == Direction::Closing {
                self.cap = ease_out(c);
                self.hold_y = (1. - self.cap) * CONTENT_SLIDE_PX;
                self.switch = None;
                self.direction = Direction::Closing;
            }
            return;
        }
        if direction == Direction::Opening {
            self.cap = 1.;
            self.hold_y = 0.;
        }
        self.direction = direction;
    }

    /// Another seat was clicked while this panel is open and its chat is
    /// already swapped in. The panel stays where it is; the neck follows the
    /// new seat and the new chat fades in. `panel` is the panel's rect (the same
    /// one unless the work area changed). Under reduced motion the panel fades in
    /// again.
    pub(crate) fn switch_to(&mut self, seat: Rect, panel: Rect) {
        let fades = self.switch_fades();
        self.seat = seat;
        self.panel = panel;
        self.cap = 1.;
        self.hold_y = 0.;
        self.direction = Direction::Opening;
        if self.reduced {
            self.state = SpringState { pos: 0., vel: 0. };
            return;
        }
        if fades {
            self.switch = Some(0.);
        } else {
            // Still growing (or shrinking): the open goes on to the new seat
            // and the neck does not wobble across the rail.
            self.neck_y = SpringState {
                pos: seat.center().y,
                vel: 0.,
            };
            // The droplet's anchor stays where it is and springs to the new
            // seat (`advance`), so its top and bottom move continuously.
        }
        if fades {
            self.snap_anchor();
        }
    }

    /// The droplet's anchor sits on `seat`: nothing is moving it.
    fn anchor_at_rest(&self, seat: Rect) -> bool {
        (self.anchor_y.pos - seat.center().y).abs() < NECK_REST_POS
            && self.anchor_y.vel.abs() < NECK_REST_SPEED
    }

    fn snap_anchor(&mut self) {
        self.anchor_y = SpringState {
            pos: self.seat.center().y,
            vel: 0.,
        };
    }

    /// Whether a seat switch now keeps the panel window opaque and fades only
    /// the new chat: the panel is open (past the point where its content shows)
    /// and motion is not reduced. Otherwise the open goes on, with the window
    /// hidden until its own fade, so the controller must hide it (the one
    /// predicate `switch_to` and the controller share).
    pub(crate) fn switch_fades(&self) -> bool {
        !self.reduced && self.state.pos > CONTENT_FADE_START
    }

    /// The seat the shape grows from moved (the roster reordered or the column
    /// scrolled while the panel was open): aim at where it is now. The neck
    /// follows at once, unless a seat switch is moving it.
    pub(crate) fn retarget_seat(&mut self, seat: Rect) {
        // A droplet anchor that is moving to a switched seat goes on chasing
        // it; one that rested on the old seat follows at once.
        let anchored = self.anchor_at_rest(self.seat);
        self.seat = seat;
        if anchored {
            self.snap_anchor();
        }
        if self.switch.is_none() {
            self.neck_y = SpringState {
                pos: seat.center().y,
                vel: 0.,
            };
        }
    }

    /// The scene of a panel that rests open: the static neck, no body.
    pub(crate) fn resting_scene(&self) -> Option<Scene> {
        self.scene(None, 1.)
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
        self.neck_y = SpringState {
            pos: seat.center().y,
            vel: 0.,
        };
        self.snap_anchor();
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

    /// The rail's room for the droplet: the shape without its padding, or just
    /// the seat while the span is not known.
    fn room(&self, dy: f32) -> (f32, f32) {
        match self.shape_span {
            Some((top, bottom)) => {
                let pad = side_pad(self.seat);
                (top + pad, bottom - pad)
            }
            None => (self.seat.y + dy, self.seat.bottom() + dy),
        }
    }

    /// The shape's body at progress `p` and its corner radius.
    fn body(&self, p: f32) -> (Rect, f32) {
        // The seat the droplet leaves from, at the anchor's height.
        let dy = self.anchor_y.pos - self.seat.center().y;
        let mut seat = self.seat;
        seat.y += dy;
        drop_rect(seat, self.panel, self.edge, self.room(dy), p, self.mode.pos)
    }

    /// The content's opacity from the progress, held down by `cap`.
    fn content_alpha_p(&self) -> f32 {
        panel_alpha(self.state.pos).min(self.cap)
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

    /// The shape window's content for a `body` (rect and radius) and the neck
    /// at `size`. The neck sits at the neck spring's height. Nothing under
    /// reduced motion (no shape, so no neck either); no resting neck while it
    /// is hidden.
    fn scene(&self, body: Option<(Rect, f32)>, size: f32) -> Option<Scene> {
        if self.reduced || (body.is_none() && self.neck_hidden) {
            return None;
        }
        let neck = neck::neck(
            self.seat,
            self.panel,
            self.edge,
            self.neck_y.pos,
            size,
            self.shape_span,
        );
        neck::scene(self.seat, body, neck)
    }

    /// The frame of an animation that ended at `target` (1 open, 0 closed).
    fn settled(&mut self, target: f32) -> Frame {
        self.state = SpringState {
            pos: target,
            vel: 0.,
        };
        self.mode = SpringState {
            pos: 1. - target,
            vel: 0.,
        };
        self.neck_y = SpringState {
            pos: self.seat.center().y,
            vel: 0.,
        };
        self.snap_anchor();
        self.switch = None;
        self.cap = 1.;
        self.hold_y = 0.;
        Frame {
            ghost: None,
            ghost_visible: false,
            // An open panel keeps its neck, drawn statically; a closed one has none.
            scene: self.scene(None, target),
            panel_alpha: target,
            content_alpha: 1.,
            panel_offset: (0., 0.),
            window_slide: false,
            move_panel: target == 1.,
            done: true,
        }
    }

    /// Whether the neck's height has reached the seat's.
    fn neck_at_rest(&self) -> bool {
        (self.neck_y.pos - self.seat.center().y).abs() < NECK_REST_POS
            && self.neck_y.vel.abs() < NECK_REST_SPEED
            && self.anchor_at_rest(self.seat)
    }

    /// Steps the animation by `dt` seconds and says what to apply.
    pub(crate) fn advance(&mut self, dt: f32) -> Frame {
        if self.reduced {
            return self.advance_reduced(dt);
        }
        let target = self.target();
        self.state = spring_step(self.state, target, self.spring(), dt);
        let mode_target = if self.direction == Direction::Closing {
            1.
        } else {
            0.
        };
        self.mode = spring_step(self.mode, mode_target, MODE, dt);
        self.neck_y = spring_step(self.neck_y, self.seat.center().y, NECK_SLIDE, dt);
        self.anchor_y = spring_step(self.anchor_y, self.seat.center().y, NECK_SLIDE, dt);
        if let Some(c) = &mut self.switch {
            *c = (*c + dt.max(0.) / SWITCH_FADE_SECS).min(1.);
        }
        let p = self.state.pos;
        let (rect, radius) = self.body(p);
        let aim = if target == 1. { self.panel } else { self.seat };
        let near = rect_distance(rect, aim) < MIN_FRAME_STEP_PX;
        let switching = self.switch.is_some_and(|c| c < 1.);
        let settled =
            near && self.state.vel.abs() < REST_SPEED && !switching && self.neck_at_rest();
        if settled {
            // Less than 1 px remains: no further `setFrame`.
            return self.settled(target);
        }
        if self.switch.is_some_and(|c| c >= 1.) {
            self.switch = None;
        }
        // No `setFrame` while less than 1 px remains to the target, or when the
        // window already has this frame to within 1 px.
        let ghost = (rect_distance(rect, aim) >= MIN_FRAME_STEP_PX
            && needs_frame(self.applied, rect))
        .then_some(rect);
        if let Some(rect) = ghost {
            self.applied = Some(rect);
        }
        let entering = self.direction == Direction::Opening;
        // A new chat fades in on its own clock; the open fades in on the spring's.
        let (alpha, content_alpha, panel_offset) = match self.switch {
            Some(c) => {
                // The window stays opaque, only the chat fades and rises.
                let eased = ease_out(c);
                (panel_alpha(p), eased, (0., (1. - eased) * CONTENT_SLIDE_PX))
            }
            None => {
                let alpha = self.content_alpha_p();
                let offset = if entering {
                    content_offset(self.edge, alpha)
                } else {
                    // A close from the middle of a switch keeps the chat
                    // where it is while it fades out.
                    (0., self.hold_y)
                };
                (alpha, 1., offset)
            }
        };
        Frame {
            ghost,
            ghost_visible: true,
            scene: self.scene(Some((rect, radius)), neck::free(p, self.mode.pos)),
            panel_alpha: alpha,
            content_alpha,
            panel_offset,
            window_slide: false,
            move_panel: entering,
            done: false,
        }
    }

    /// Reduced motion (10.2): no shape, no spring. The panel fades linearly
    /// over `REDUCED_FADE_MS` and slides `REDUCED_TRANSLATE_PX` into place.
    fn advance_reduced(&mut self, dt: f32) -> Frame {
        let step = dt.max(0.) / (REDUCED_FADE_MS as f32 / 1000.);
        let p = match self.direction {
            Direction::Opening => (self.state.pos + step).min(1.),
            Direction::Closing => (self.state.pos - step).max(0.),
        };
        self.state = SpringState { pos: p, vel: 0. };
        Frame {
            ghost: None,
            ghost_visible: false,
            scene: None,
            panel_alpha: p,
            content_alpha: 1.,
            panel_offset: self.offset(p),
            window_slide: true,
            move_panel: true,
            done: p == self.target(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dock::motion::{
        CONTENT_FADE_END as FADE_END, CONTENT_FADE_START as FADE_START,
    };
    use crate::agent_dock::placement::PANEL_RADIUS;

    const FRAME: f32 = 1. / 60.;
    const PANEL_W: f32 = 380.;

    fn seat() -> Rect {
        Rect::new(956., 300., 44., 44.)
    }

    /// The panel is centred on the rail, so every seat has this same panel.
    fn panel() -> Rect {
        Rect::new(548., 42., PANEL_W, 560.)
    }

    fn other_seat() -> Rect {
        Rect::new(956., 500., 44., 44.)
    }

    fn left_seat() -> Rect {
        Rect::new(0., 300., 44., 44.)
    }

    fn left_panel() -> Rect {
        Rect::new(72., 42., PANEL_W, 560.)
    }

    fn open_motion(edge: Edge) -> PanelMotion {
        match edge {
            Edge::Right => PanelMotion::open(seat(), panel(), edge, Reduced::new(false)),
            Edge::Left => PanelMotion::open(left_seat(), left_panel(), edge, Reduced::new(false)),
        }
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

    /// Like `run`, with the spring's progress after each frame.
    fn run_with_progress(motion: &mut PanelMotion) -> Vec<(f32, Frame)> {
        let mut frames = Vec::new();
        for _ in 0..2_000 {
            let frame = motion.advance(FRAME);
            frames.push((motion.progress(), frame));
            if frame.done {
                return frames;
            }
        }
        panic!("the animation never settled");
    }

    /// Starts a seat switch on a settled open panel; the frames until it is done.
    fn switch_frames() -> (PanelMotion, Vec<Frame>) {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), panel());
        let frames = run(&mut m);
        (m, frames)
    }

    fn near_f(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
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
        let mut m = open_motion(Edge::Right);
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
        assert!(!last.ghost_visible, "the shape is ordered out at the end");
        assert_eq!(last.panel_alpha, 1.);
        assert_eq!(last.panel_offset, (0., 0.));
    }

    #[test]
    fn consecutive_frames_differ_by_at_least_one_px() {
        let mut m = open_motion(Edge::Right);
        let set: Vec<Rect> = run(&mut m).iter().filter_map(|f| f.ghost).collect();
        assert!(set.len() > 5);
        for pair in set.windows(2) {
            assert!(rect_distance(pair[0], pair[1]) >= MIN_FRAME_STEP_PX);
        }
    }

    #[test]
    fn the_droplet_starts_at_the_seat_slides_in_and_ends_on_the_panel() {
        let mut m = open_motion(Edge::Right);
        let first = m.advance(FRAME);
        let start = first.ghost.expect("the first tick sets the first frame");
        // A seat-sized droplet, not yet a panel.
        assert!(start.w < panel().w / 4., "{start:?}");
        assert!(start.h < panel().h / 2., "{start:?}");
        assert!(first.ghost_visible);
        // The screen-side edge slides from the seat's edge to the panel's.
        let mut right = start.right();
        let mut reached = false;
        for frame in run(&mut m) {
            if let Some(body) = frame.scene.and_then(|s| s.body) {
                assert!(body.right() <= seat().right() + 1e-3, "{body:?}");
                assert!(body.right() <= right + 1e-3 || body.right() >= panel().right() - 1.);
                right = right.min(body.right());
                reached |= (body.right() - panel().right()).abs() < 1.;
            }
        }
        assert!(reached, "the droplet reached the panel's rail-side edge");
        assert!((m.progress() - 1.).abs() < 1e-6);
    }

    #[test]
    fn the_body_radius_goes_from_22_to_24() {
        let mut m = open_motion(Edge::Right);
        let radii: Vec<f32> = run(&mut m)
            .iter()
            .filter_map(|f| f.scene.filter(|s| s.body.is_some()).map(|s| s.radius))
            .collect();
        assert!(radii.len() > 5);
        assert!(radii[0] >= 22. - 1e-3 && radii[0] < 22.5, "{}", radii[0]);
        for r in &radii {
            assert!((22. - 1e-3..=24. + 1e-3).contains(r), "{r}");
        }
        assert!(radii.iter().any(|r| *r > 23.9), "it reaches the panel's 24");
        assert_eq!(PANEL_RADIUS, 24.);
    }

    #[test]
    fn the_content_ramps_between_the_named_progress_values() {
        assert_eq!((FADE_START, FADE_END), (0.86, 1.));
        assert_eq!(panel_alpha(0.), 0.);
        assert_eq!(panel_alpha(0.5), 0.);
        assert_eq!(panel_alpha(FADE_START), 0.);
        assert!(panel_alpha(0.93) > 0. && panel_alpha(0.93) < 1.);
        assert_eq!(panel_alpha(FADE_END), 1.);
        assert_eq!(panel_alpha(1.04), 1.);
        let mut last = 0.;
        for step in 0..=100 {
            let a = panel_alpha(step as f32 / 100.);
            assert!(a >= last, "the ramp is monotone");
            last = a;
        }
    }

    #[test]
    fn the_content_only_shows_once_the_body_is_nearly_the_panel() {
        // Openbot's content appears in the last part of the open: by then the
        // body under it is nearly the panel, so the handoff has no seam.
        for edge in [Edge::Right, Edge::Left] {
            let target = match edge {
                Edge::Right => panel(),
                Edge::Left => left_panel(),
            };
            let mut m = open_motion(edge);
            let mut checked = 0;
            for (progress, frame) in run_with_progress(&mut m) {
                let Some(body) = frame.scene.and_then(|s| s.body) else {
                    continue;
                };
                if frame.panel_alpha > 0. {
                    assert!(progress >= FADE_START - 1e-3);
                    assert!(
                        body.w > target.w * 0.8 && body.h > target.h * 0.8,
                        "{edge:?}: content at {} over a body of {body:?}",
                        frame.panel_alpha
                    );
                    checked += 1;
                } else {
                    assert!(progress <= FADE_START + 1e-3, "no content at {progress}");
                }
            }
            assert!(checked > 2, "{edge:?}: the content never showed");
        }
    }

    #[test]
    fn the_content_slides_eight_px_from_the_seat_side_and_rests_in_place() {
        for edge in [Edge::Right, Edge::Left] {
            let mut m = open_motion(edge);
            let first = m.advance(FRAME);
            assert_eq!(first.panel_alpha, 0.);
            let want = match edge {
                Edge::Right => (CONTENT_SLIDE_PX, 0.),
                Edge::Left => (-CONTENT_SLIDE_PX, 0.),
            };
            assert_eq!(first.panel_offset, want, "{edge:?} starts 8 px off");
            let frames = run(&mut m);
            let mut prev = first.panel_offset.0.abs();
            for frame in &frames {
                let off = frame.panel_offset.0.abs();
                assert!(off <= prev + 1e-4, "the slide only closes in");
                prev = off;
                // The offset follows the opacity.
                assert!((off - (1. - frame.panel_alpha) * CONTENT_SLIDE_PX).abs() < 1e-3);
            }
            assert_eq!(frames.last().unwrap().panel_offset, (0., 0.));
        }
        assert_eq!(content_offset(Edge::Right, 0.), (8., 0.));
        assert_eq!(content_offset(Edge::Left, 0.), (-8., 0.));
        assert_eq!(content_offset(Edge::Right, 1.), (0., 0.));
    }

    #[test]
    fn the_neck_appears_from_a_third_of_the_progress_and_is_full_when_the_open_ends() {
        let mut m = open_motion(Edge::Right);
        let mut shown_at = None;
        for (progress, frame) in run_with_progress(&mut m) {
            let neck = frame.scene.and_then(|s| s.neck);
            if let Some(neck) = neck {
                shown_at.get_or_insert(progress);
                assert!(neck.reach <= 30. + 1e-3 && neck.waist <= 10. + 1e-3);
            } else if !frame.done {
                assert!(progress < 0.34 + 0.02, "no neck at {progress}");
            }
        }
        let at = shown_at.expect("the neck showed");
        assert!((0.3..0.5).contains(&at), "first at {at}");
        let rest = m.resting_scene().unwrap().neck.unwrap();
        assert_eq!(rest.thickness(), (60., 20.));
    }

    #[test]
    fn closing_shrinks_back_into_the_seat_and_hides_the_panel() {
        let mut m = open_motion(Edge::Right);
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
    fn closing_fades_the_content_out_before_the_shape_reaches_the_seat() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.retarget(Direction::Closing);
        let mut gone_at = None;
        for frame in run(&mut m) {
            let Some(body) = frame.scene.and_then(|s| s.body) else {
                continue;
            };
            if frame.panel_alpha == 0. && gone_at.is_none() {
                gone_at = Some(body);
                // Still most of the way out when the content is gone.
                assert!(body.w > panel().w * 0.3, "{body:?}");
            }
        }
        assert!(gone_at.is_some(), "the content faded out during the close");
    }

    #[test]
    fn the_close_path_narrows_the_body_sooner_than_the_open_path() {
        // At the same progress the closing body is no wider than the opening one.
        let mut open = open_motion(Edge::Right);
        for _ in 0..3 {
            open.advance(FRAME);
        }
        let mut close = open_motion(Edge::Right);
        run(&mut close);
        close.retarget(Direction::Closing);
        for _ in 0..20 {
            close.advance(FRAME);
        }
        let p = close.progress();
        let (closing, _) = close.body(p);
        let mut still_open = close.clone();
        still_open.mode = SpringState { pos: 0., vel: 0. };
        let (opening, _) = still_open.body(p);
        assert!(closing.w <= opening.w + 1e-3, "{closing:?} vs {opening:?}");
        assert!(
            close.mode.pos > 0.05,
            "the mode moved towards the close path"
        );
    }

    #[test]
    fn a_click_during_the_open_retargets_from_where_the_spring_is() {
        let mut m = open_motion(Edge::Right);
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
    fn a_seat_switch_leaves_the_panel_and_the_body_where_they_are() {
        let (m, frames) = switch_frames();
        assert!(frames.last().unwrap().done);
        assert!((m.progress() - 1.).abs() < 1e-6);
        assert_eq!(m.panel, panel());
        let bodies: Vec<Rect> = frames
            .iter()
            .filter_map(|f| f.scene.and_then(|s| s.body))
            .collect();
        assert!(bodies.len() > 5);
        for body in bodies {
            assert!(
                rect_distance(body, panel()) < 1.,
                "the body moved: {body:?}"
            );
        }
        for frame in &frames {
            assert_eq!(frame.panel_offset.0, 0., "the panel never slides sideways");
        }
    }

    #[test]
    fn the_neck_springs_to_the_new_seat_with_a_wobble() {
        let (m, frames) = switch_frames();
        let ys: Vec<f32> = frames
            .iter()
            .filter_map(|f| f.scene.and_then(|s| s.neck))
            .map(|n| n.y)
            .collect();
        assert!(ys.len() > 10, "the neck shows throughout the switch");
        assert!((ys[0] - seat().center().y).abs() < 30.);
        let target = other_seat().center().y;
        // The 210/13 spring overshoots the new seat's height before it rests.
        assert!(ys.iter().any(|y| *y > target + 1.), "no wobble");
        let rest = m.resting_scene().unwrap().neck.unwrap();
        assert!(near_f(rest.y, target));
        assert!(near_f(*ys.last().unwrap(), target));
    }

    #[test]
    fn a_seat_switch_fades_the_new_chat_in_from_below_in_340_ms() {
        let (_, frames) = switch_frames();
        let first = frames[0];
        assert!(first.content_alpha < 0.3, "{}", first.content_alpha);
        assert!(first.panel_offset.1 > 4. && first.panel_offset.1 <= CONTENT_SLIDE_PX);
        let mut prev = 0.;
        for frame in &frames {
            // The window stays opaque and in place: only the chat fades and rises.
            assert_eq!(frame.panel_alpha, 1., "the panel's fill never fades");
            assert!(!frame.window_slide, "the window never moves");
            assert!(frame.content_alpha >= prev - 1e-6, "alpha only rises");
            prev = frame.content_alpha;
            assert!(frame.move_panel);
            assert!(
                (frame.panel_offset.1 - (1. - frame.content_alpha) * CONTENT_SLIDE_PX).abs() < 1e-3
            );
        }
        let full = frames
            .iter()
            .position(|f| f.content_alpha >= 1.)
            .expect("the chat is fully visible");
        // About 340 ms at 60 frames per second.
        assert!((20..=22).contains(&full), "full after {full} frames");
        let last = frames.last().unwrap();
        assert_eq!(
            (last.panel_alpha, last.content_alpha, last.panel_offset),
            (1., 1., (0., 0.))
        );
        assert!(last.done);
    }

    #[test]
    fn a_seat_switch_never_shrinks_the_shape() {
        let (_, frames) = switch_frames();
        for frame in &frames {
            if let Some(body) = frame.scene.and_then(|s| s.body) {
                assert!(body.w > panel().w * 0.9 && body.h > panel().h * 0.9);
            }
            assert!(frame.ghost_visible || frame.done);
        }
    }

    #[test]
    fn a_second_switch_retargets_the_neck_and_restarts_the_fade() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), panel());
        for _ in 0..10 {
            m.advance(FRAME);
        }
        let third = Rect::new(956., 400., 44., 44.);
        m.switch_to(third, panel());
        let first = m.advance(FRAME);
        assert!(
            first.content_alpha < 0.3,
            "the new chat fades in from nothing"
        );
        run(&mut m);
        assert_eq!(m.seat(), third);
        let rest = m.resting_scene().unwrap().neck.unwrap();
        assert!(near_f(rest.y, third.center().y));
    }

    #[test]
    fn a_switch_fades_the_chat_only_once_the_panel_is_open_and_motion_is_full() {
        let mut m = open_motion(Edge::Right);
        assert!(!m.switch_fades(), "closed");
        for _ in 0..5 {
            m.advance(FRAME);
        }
        assert!(!m.switch_fades(), "still opening");
        run(&mut m);
        assert!(m.switch_fades(), "open");
        let reduced = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(true));
        assert!(!reduced.switch_fades());
    }

    #[test]
    fn a_switch_while_the_panel_still_opens_goes_on_opening() {
        let mut m = open_motion(Edge::Right);
        for _ in 0..5 {
            m.advance(FRAME);
        }
        assert!(m.progress() < FADE_START);
        m.switch_to(other_seat(), panel());
        assert_eq!(m.direction(), Direction::Opening);
        let frames = run(&mut m);
        let last = frames.last().unwrap();
        assert!(last.done);
        assert_eq!(last.panel_alpha, 1.);
        assert!(near_f(
            m.resting_scene().unwrap().neck.unwrap().y,
            other_seat().center().y
        ));
    }

    #[test]
    fn a_switch_while_the_panel_still_opens_moves_the_droplet_continuously() {
        // The next seat is one pitch (54 pt) below. A control motion that never
        // switches shows what the droplet does anyway; what the switch adds is
        // the difference between the two, and it must not jump.
        let next = Rect::new(956., 354., 44., 44.);
        let mut m = open_motion(Edge::Right);
        let mut control = open_motion(Edge::Right);
        for _ in 0..5 {
            m.advance(FRAME);
            control.advance(FRAME);
        }
        assert!(!m.switch_fades());
        m.switch_to(next, panel());
        let edges = |f: &Frame| {
            let body = f.scene.and_then(|s| s.body).expect("a body");
            (body.y, body.bottom())
        };
        let mut prev = (0., 0.);
        let mut worst = 0_f32;
        let mut moved = 0_f32;
        for _ in 0..60 {
            let (a, b) = (m.advance(FRAME), control.advance(FRAME));
            if a.done || b.done {
                break;
            }
            let (a, b) = (edges(&a), edges(&b));
            let diff = (a.0 - b.0, a.1 - b.1);
            worst = worst
                .max((diff.0 - prev.0).abs())
                .max((diff.1 - prev.1).abs());
            moved = moved.max(diff.0.abs()).max(diff.1.abs());
            prev = diff;
        }
        assert!(moved > 1., "the switch changed nothing: {moved}");
        assert!(worst < 12., "an edge of the droplet jumped {worst} pt");
        run(&mut m);
        assert!(near_f(
            m.resting_scene().unwrap().neck.unwrap().y,
            next.center().y
        ));
    }

    #[test]
    fn a_close_after_a_switch_keeps_the_chat_where_it_is_while_it_fades() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), panel());
        let mut last = m.advance(FRAME);
        for _ in 0..3 {
            last = m.advance(FRAME);
        }
        assert!(last.panel_offset.1 > 1.);
        m.retarget(Direction::Closing);
        let mut prev = last.panel_offset.1;
        loop {
            let frame = m.advance(FRAME);
            if frame.done {
                break;
            }
            assert!(
                (frame.panel_offset.1 - prev).abs() < 1.,
                "the chat jumped from {prev} to {}",
                frame.panel_offset.1
            );
            prev = frame.panel_offset.1;
        }
    }

    #[test]
    fn a_close_in_the_middle_of_a_seat_switch_continues_from_where_it_is() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), panel());
        let mut last = m.advance(FRAME);
        for _ in 0..3 {
            last = m.advance(FRAME);
        }
        assert!(last.content_alpha > 0. && last.content_alpha < 1.);
        m.retarget_seat(other_seat());
        m.retarget(Direction::Closing);
        assert!(m.cap < 1., "the content is held at what it was");
        let first = m.advance(FRAME);
        assert!(
            first.panel_alpha <= last.content_alpha + 1e-3,
            "the content never jumps up: {} then {}",
            last.content_alpha,
            first.panel_alpha
        );
        let frames = run(&mut m);
        let end = frames.last().unwrap();
        assert!(end.done && end.scene.is_none());
        assert_eq!(end.panel_alpha, 0.);
    }

    #[test]
    fn a_reopen_after_a_close_in_a_switch_settles_on_the_panel_with_its_cap_lifted() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), panel());
        for _ in 0..3 {
            m.advance(FRAME);
        }
        m.retarget(Direction::Closing);
        for _ in 0..3 {
            m.advance(FRAME);
        }
        m.retarget(Direction::Opening);
        assert_eq!(m.cap, 1.);
        let frames = run(&mut m);
        let last = frames.last().unwrap();
        assert!(last.done);
        assert_eq!(last.panel_alpha, 1.);
        let neck = last.scene.and_then(|s| s.neck).expect("a resting neck");
        assert!(near_f(neck.y, other_seat().center().y));
        // The next close starts from a fully visible content.
        m.retarget(Direction::Closing);
        assert!(m.advance(FRAME).panel_alpha > 0.3);
    }

    #[test]
    fn reduced_motion_has_no_shape_and_no_spring() {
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
    fn reduced_motion_switch_fades_the_new_chat_in_again() {
        let mut m = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(true));
        m.advance(1.);
        m.switch_to(other_seat(), panel());
        let start = m.advance(0.);
        assert_eq!(start.panel_alpha, 0.);
        assert_eq!(start.panel_offset, (24., 0.));
        assert!(!start.done);
        assert!(m.advance(0.12).done);
        assert_eq!(m.direction(), Direction::Opening);
    }

    #[test]
    fn closing_shrinks_into_the_seat_where_it_is_now() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        // The seat moved while the panel was open.
        m.retarget_seat(other_seat());
        m.retarget(Direction::Closing);
        let frames = run(&mut m);
        let last_set = frames.iter().rev().find_map(|f| f.ghost).unwrap();
        assert!(rect_distance(last_set, other_seat()) < 40., "{last_set:?}");
        assert!(rect_distance(last_set, seat()) > 100.);
    }

    #[test]
    fn the_neck_follows_the_shape_while_it_moves_and_the_window_holds_both() {
        let mut m = open_motion(Edge::Right);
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
    fn an_open_panel_keeps_a_static_neck_and_no_body() {
        let mut m = open_motion(Edge::Right);
        let last = *run(&mut m).last().unwrap();
        assert!(!last.ghost_visible);
        let scene = last.scene.expect("the resting panel keeps its neck");
        assert!(scene.body.is_none() && scene.neck.is_some());
    }

    #[test]
    fn a_resting_panel_has_an_hourglass_neck_that_joins_the_dock_and_the_panel() {
        for edge in [Edge::Right, Edge::Left] {
            let (seat, panel) = match edge {
                Edge::Right => (seat(), panel()),
                Edge::Left => (left_seat(), left_panel()),
            };
            let mut m = open_motion(edge);
            run(&mut m);
            let scene = m.resting_scene().expect("an open panel has a scene");
            let neck = scene.neck.expect("and a neck in it");
            assert_eq!(neck.thickness(), (60., 20.));
            assert!(near_f(neck.y, seat.center().y));
            // Its ends are the panel's inner edge and the shape's, 18 apart.
            let panel_x = match edge {
                Edge::Right => panel.right(),
                Edge::Left => panel.x,
            };
            assert!(near_f(neck.panel_x, panel_x));
            assert!(near_f((neck.rail_x - neck.panel_x).abs(), 18.), "{edge:?}");
            // The window holds the gap between them.
            let gap = match edge {
                Edge::Right => Rect::new(panel.right(), seat.y, seat.x - panel.right(), seat.h),
                Edge::Left => Rect::new(seat.right(), seat.y, panel.x - seat.right(), seat.h),
            };
            assert!(gap.w > 1. && scene.window.contains_rect(&gap), "{edge:?}");
        }
    }

    #[test]
    fn closing_shrinks_the_neck_away_and_ends_with_none() {
        let mut m = open_motion(Edge::Right);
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
    fn a_changed_shape_span_reports_a_change_and_re_clamps_the_resting_neck() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        let seat = seat();
        assert!(m.set_shape_span((seat.y - 8., seat.bottom() + 8.)));
        assert!(
            !m.set_shape_span((seat.y - 8., seat.bottom() + 8.)),
            "same span"
        );
        let before = m.resting_scene().unwrap().neck.unwrap().y;
        // A seat below was deleted: the shape ends at the seat, and the neck is
        // centred in what is left of the band.
        assert!(m.set_shape_span((seat.y - 8., seat.bottom())));
        let after = m.resting_scene().unwrap().neck.unwrap().y;
        assert!((before - after).abs() > 1., "{before} -> {after}");
    }

    #[test]
    fn retargeting_the_seat_re_anchors_the_resting_neck() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        let before = m.resting_scene().unwrap().neck.unwrap();
        m.retarget_seat(other_seat());
        let after = m.resting_scene().unwrap();
        let neck = after.neck.unwrap();
        assert!(near_f(neck.y, other_seat().center().y));
        assert_ne!(before, neck);
        assert!(after.window.contains_rect(&other_seat()));
        assert!(after.window.contains_rect(&neck.bounds()));
    }

    #[test]
    fn a_hidden_or_reduced_resting_neck_has_no_scene() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        assert!(m.resting_scene().is_some());
        m.set_neck_hidden(true);
        assert!(m.resting_scene().is_none());
        m.set_neck_hidden(false);
        assert!(m.resting_scene().is_some());
        m.reduce();
        assert!(m.resting_scene().is_none());
    }

    #[test]
    fn the_panel_only_moves_while_its_content_enters() {
        // B1: a panel the user dragged away must not jump back on a close.
        let mut m = open_motion(Edge::Right);
        assert!(run(&mut m).iter().all(|f| f.move_panel), "open moves it in");
        m.retarget(Direction::Closing);
        for f in run(&mut m) {
            assert_eq!(f.panel_offset, (0., 0.), "a close fades in place");
        }
        // A switch moves the new chat in.
        let (_, frames) = switch_frames();
        assert!(frames.iter().all(|f| f.move_panel));
        // Reduced motion keeps its slide.
        let mut r = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(true));
        assert!(run(&mut r).iter().all(|f| f.move_panel));
    }
}
