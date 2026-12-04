//! The motion of the panel that opens from a seat (spec 8.2, 9, 10.2). Pure
//! math: the controller feeds it elapsed time and applies the [`Frame`] it
//! returns. Nothing here reads the clock or the OS, so every test drives it with
//! explicit steps.
//!
//! Progress `p` runs from 0 (the shape is a sliver at the seat's panel-facing
//! edge, under nothing: the seat stays visible) to 1 (the shape is the panel).
//! Opening aims at 1 with the open spring, closing aims at 0 with the close
//! spring. A click during an animation only changes the aim: the position and
//! the velocity carry over, so nothing queues.
//!
//! The real panel's content fades in and slides a few px into place while the
//! shape still grows (`panel_alpha`, `content_offset`), so there is never an
//! empty box phase. The panel's size is never animated.
//!
//! A seat switch while a panel is open does not close it: the shape moves from
//! the old panel rect to the new one with its own spring (`Transfer`), the
//! content fades out, the real panel moves while it is invisible, and the
//! content fades in at the new place.
use super::motion::{
    CLOSE, CONTENT_FADE_END, CONTENT_FADE_START, CONTENT_SLIDE_PX, OPEN, REDUCED_FADE_MS,
    REDUCED_TRANSLATE_PX, Reduced, SWITCH, SWITCH_FADE_IN_AT, SWITCH_FADE_IN_SECS,
    SWITCH_FADE_OUT_SECS, Spring,
};
use super::neck::{self, Scene};
use super::placement::{Edge, Rect, ghost_rect};

/// A shape frame is not set while the next one is closer than this to the last
/// applied one, and the animation ends once the shape is this close to its
/// target (spec 8.2: no `setFrame` when less than 1 px remains).
pub(crate) const MIN_FRAME_STEP_PX: f32 = 1.;
/// Slower than this (progress per second) counts as at rest.
const REST_SPEED: f32 = 0.05;
/// A seat switch is at rest when its spring is this close to the end, and
/// slower than `SWITCH_REST_SPEED`.
const SWITCH_REST_POS: f32 = 0.002;
const SWITCH_REST_SPEED: f32 = 0.02;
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

/// How opaque the real panel's content is at progress `p`: it ramps up between
/// `CONTENT_FADE_START` and `CONTENT_FADE_END` of the open, and down again on
/// close, so it arrives while the shape is still growing.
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

/// The inverse of `smooth` on 0..1: the `x` with `smooth(x) == y`.
fn unsmooth(y: f32) -> f32 {
    0.5 - ((1. - 2. * y.clamp(0., 1.)).asin() / 3.).sin()
}

/// The shape at progress 0: a sliver as tall as the seat on the seat's
/// panel-facing side. It never covers the seat's avatar, and the shape grows
/// from here towards the panel.
pub(crate) fn grow_origin(seat: Rect, edge: Edge) -> Rect {
    let x = match edge {
        Edge::Right => seat.x,
        Edge::Left => seat.right(),
    };
    Rect::new(x, seat.y, 0., seat.h)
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
    /// What the shape window shows: the body and the neck between the seat and
    /// the panel, as one shape. `None`: nothing, the window is ordered out. It
    /// stays `Some` (neck only) while the open panel rests, and is always
    /// `None` under reduced motion.
    pub scene: Option<Scene>,
    /// `alphaValue` of the real panel.
    pub panel_alpha: f32,
    /// How far the real panel is translated from its place, towards the seat
    /// (x, y in px): `CONTENT_SLIDE_PX` at alpha 0 (24 px under reduced
    /// motion), zero at rest.
    pub panel_offset: (f32, f32),
    /// Move the real panel to its place plus `panel_offset` now. False while
    /// the content fades out (a close or the first half of a seat switch): it
    /// fades in place, so a panel the user dragged away never jumps.
    pub move_panel: bool,
    /// A seat switch reached the point where the old content is gone: the
    /// controller moves the real panel to the new seat now, while it is hidden.
    pub swapped: bool,
    /// The animation ended; nothing more to apply and no more ticks needed.
    pub done: bool,
}

/// A seat switch while the panel is open: the shape moves from one panel rect
/// to the next, the neck's seat end from one seat to the next.
#[derive(Clone, Copy, Debug)]
struct Transfer {
    from_seat: Rect,
    from_panel: Rect,
    to_seat: Rect,
    to_panel: Rect,
    /// 0 at the old rect, 1 at the new one.
    t: SpringState,
    /// The real panel is not at `to_panel` yet; it moves once its content is
    /// invisible.
    swap_pending: bool,
    /// Content opacity before easing, 0..1. Moves linearly with time, so a
    /// click at any moment continues from where it is.
    content: f32,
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
    /// The seat and panel the real panel is at now (a seat switch moves it
    /// while it is hidden).
    placed: (Rect, Rect),
    edge: Edge,
    state: SpringState,
    applied: Option<Rect>,
    /// Reduced motion only: a seat switch fades out, then opens from this seat.
    next: Option<(Rect, Rect)>,
    /// A seat switch under full motion.
    transfer: Option<Transfer>,
    /// The content never shows more than this while the shape closes: a close
    /// that starts in the middle of a seat switch continues from where the
    /// content is.
    cap: f32,
    /// A close that started in the middle of a seat switch shrinks from this
    /// body, while `panel` stays the real panel's place.
    shape_panel: Option<Rect>,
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
            placed: (seat, panel),
            edge,
            state: SpringState { pos: 0., vel: 0. },
            applied: None,
            next: None,
            transfer: None,
            cap: 1.,
            shape_panel: None,
            shape_span: None,
        }
    }

    /// Tells the motion where the dock shape starts and ends (its top below the
    /// handle zone, and its bottom), so the neck keeps off the rounded corners.
    /// Returns whether the span changed, so the resting neck needs a new scene.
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

    /// While a seat switch runs: `Closing` until the real panel moved to the
    /// new seat, `Opening` after.
    pub(crate) fn direction(&self) -> Direction {
        self.direction
    }

    pub(crate) fn progress(&self) -> f32 {
        self.state.pos
    }

    /// A click during the animation: aim the other way from where it is.
    pub(crate) fn retarget(&mut self, direction: Direction) {
        self.next = None;
        if self.transfer.is_some() {
            match direction {
                Direction::Opening => self.cancel_transfer(),
                Direction::Closing => self.close_from_transfer(),
            }
            return;
        }
        if direction == Direction::Opening {
            if self.shape_panel.is_some() {
                self.reopen_from_shrunk_shape();
                return;
            }
            self.cap = 1.;
        }
        self.direction = direction;
    }

    /// Another seat was clicked while this panel is open: the shape moves to
    /// `seat`'s `panel`. Under reduced motion the panel fades out, moves and
    /// fades in.
    pub(crate) fn switch_to(&mut self, seat: Rect, panel: Rect) {
        if self.reduced {
            self.direction = Direction::Closing;
            self.next = Some((seat, panel));
            return;
        }
        // The same destination again (a second click on the pending seat): the
        // spring keeps going.
        if let Some(x) = &self.transfer
            && x.swap_pending
            && rect_distance(x.to_panel, panel) < MIN_FRAME_STEP_PX
            && rect_distance(x.to_seat, seat) < MIN_FRAME_STEP_PX
        {
            return;
        }
        let (from_seat, from_panel) = self.shape();
        // `content` is the opacity before easing.
        let content = self
            .transfer
            .map_or_else(|| unsmooth(self.content_alpha_p()), |x| x.content);
        self.cap = 1.;
        self.shape_panel = None;
        self.transfer = Some(Transfer {
            from_seat,
            from_panel,
            to_seat: seat,
            to_panel: panel,
            t: SpringState { pos: 0., vel: 0. },
            swap_pending: true,
            content,
        });
        self.seat = seat;
        self.panel = panel;
        // The shape is the transfer now; the progress rests at the end.
        self.state = SpringState { pos: 1., vel: 0. };
        self.direction = Direction::Closing;
    }

    /// The seat the shape grows from moved (the roster reordered or the column
    /// scrolled while the panel was open): aim at where it is now.
    pub(crate) fn retarget_seat(&mut self, seat: Rect) {
        self.seat = seat;
    }

    /// The scene of a panel that rests open: the static neck, no body.
    pub(crate) fn resting_scene(&self) -> Option<Scene> {
        self.scene(self.seat, self.panel, 1., false)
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
        self.placed = (seat, panel);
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

    /// The seat and the shape's body right now.
    fn shape(&self) -> (Rect, Rect) {
        match &self.transfer {
            Some(x) => Self::shape_of(x),
            None => (self.seat, self.body(self.state.pos)),
        }
    }

    /// The shape's body at progress `p`.
    fn body(&self, p: f32) -> Rect {
        let panel = self.shape_panel.unwrap_or(self.panel);
        ghost_rect(grow_origin(self.seat, self.edge), panel, p)
    }

    /// The content's opacity from the progress, held down by `cap`.
    fn content_alpha_p(&self) -> f32 {
        panel_alpha(self.state.pos).min(self.cap)
    }

    /// The slide of the content: only while it enters. A content that fades out
    /// stays where it is.
    fn slide(&self, entering: bool, alpha: f32) -> (f32, f32) {
        if entering {
            content_offset(self.edge, alpha)
        } else {
            (0., 0.)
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

    /// The shape window's content for a body at `rect` and progress `p`: the
    /// neck follows the same rect and progress as the body, so it shrinks into
    /// the seat on close. `body` is false once the real panel is there. Nothing
    /// under reduced motion (no shape, so no neck either).
    fn scene(&self, seat: Rect, rect: Rect, p: f32, body: bool) -> Option<Scene> {
        if self.reduced || (!body && self.neck_hidden) {
            return None;
        }
        let neck = neck::neck(seat, rect, self.edge, p, false, self.shape_span);
        neck::scene(seat, rect, body, neck)
    }

    /// The frame of an animation that ended at `target` (1 open, 0 closed).
    fn settled(&mut self, target: f32) -> Frame {
        self.state = SpringState {
            pos: target,
            vel: 0.,
        };
        self.transfer = None;
        self.cap = 1.;
        self.shape_panel = None;
        Frame {
            ghost: None,
            ghost_visible: false,
            // An open panel keeps its neck, drawn statically; a closed one has none.
            scene: self.scene(self.seat, self.panel, target, false),
            panel_alpha: target,
            panel_offset: (0., 0.),
            move_panel: target == 1.,
            swapped: false,
            done: true,
        }
    }

    /// A click on the seat being left, while the shape moves to another seat:
    /// it turns round and moves back to the panel that is still there.
    fn cancel_transfer(&mut self) {
        let Some(x) = self.transfer else {
            return;
        };
        let (from_seat, from_panel) = self.shape();
        let (seat, panel) = self.placed;
        self.transfer = Some(Transfer {
            from_seat,
            from_panel,
            to_seat: seat,
            to_panel: panel,
            t: SpringState { pos: 0., vel: 0. },
            swap_pending: false,
            content: x.content,
        });
        self.seat = seat;
        self.panel = panel;
        self.direction = Direction::Opening;
    }

    /// A close that starts while the shape moves between seats: it closes from
    /// where it is, with the content continuing from where it is.
    fn close_from_transfer(&mut self) {
        let Some(x) = self.transfer.take() else {
            return;
        };
        let (_, body) = Self::shape_of(&x);
        self.cap = smooth(x.content);
        // The real panel is where it is (the old place before the swap, the new
        // one after): only the shrink starts from the moving body.
        self.shape_panel = Some(body);
        (self.seat, self.panel) = self.placed;
        self.state = SpringState { pos: 1., vel: 0. };
        self.direction = Direction::Closing;
    }

    /// A reopen while a close that started mid-switch shrinks: the shape moves
    /// back from where it is to the real panel's place.
    fn reopen_from_shrunk_shape(&mut self) {
        let (from_seat, from_panel) = self.shape();
        let content = unsmooth(self.content_alpha_p());
        let (to_seat, to_panel) = self.placed;
        self.transfer = Some(Transfer {
            from_seat,
            from_panel,
            to_seat,
            to_panel,
            t: SpringState { pos: 0., vel: 0. },
            swap_pending: false,
            content,
        });
        (self.seat, self.panel) = (to_seat, to_panel);
        self.shape_panel = None;
        self.cap = 1.;
        self.state = SpringState { pos: 1., vel: 0. };
        self.direction = Direction::Opening;
    }

    fn shape_of(x: &Transfer) -> (Rect, Rect) {
        (
            ghost_rect(x.from_seat, x.to_seat, x.t.pos),
            ghost_rect(x.from_panel, x.to_panel, x.t.pos),
        )
    }

    /// Steps the animation by `dt` seconds and says what to apply.
    pub(crate) fn advance(&mut self, dt: f32) -> Frame {
        if self.reduced {
            return self.advance_reduced(dt);
        }
        if self.transfer.is_some() {
            return self.advance_transfer(dt);
        }
        let target = self.target();
        self.state = spring_step(self.state, target, self.spring(), dt);
        let p = self.state.pos;
        let rect = self.body(p);
        let aim = if target == 1. {
            self.panel
        } else {
            grow_origin(self.seat, self.edge)
        };
        let near = rect_distance(rect, aim) < MIN_FRAME_STEP_PX;
        let settled = near && self.state.vel.abs() < REST_SPEED;
        if settled {
            // Less than 1 px remains: no further `setFrame`.
            return self.settled(target);
        }
        // No `setFrame` while less than 1 px remains to the target, or when the
        // window already has this frame to within 1 px.
        let ghost = (rect_distance(rect, aim) >= MIN_FRAME_STEP_PX
            && needs_frame(self.applied, rect))
        .then_some(rect);
        if let Some(rect) = ghost {
            self.applied = Some(rect);
        }
        let alpha = self.content_alpha_p();
        let entering = self.direction == Direction::Opening;
        Frame {
            ghost,
            ghost_visible: true,
            scene: self.scene(self.seat, rect, p, true),
            panel_alpha: alpha,
            panel_offset: self.slide(entering, alpha),
            move_panel: entering,
            swapped: false,
            done: false,
        }
    }

    /// A seat switch (8.2): the shape moves from the old panel rect to the new
    /// one and never shrinks to the seat. The content fades out, the real panel
    /// moves while it is invisible (`swapped`), and the content fades in.
    fn advance_transfer(&mut self, dt: f32) -> Frame {
        let Some(mut x) = self.transfer.take() else {
            return self.settled(1.);
        };
        let dt = dt.max(0.);
        x.t = spring_step(x.t, 1., SWITCH, dt);
        let mut swapped = false;
        if x.swap_pending {
            x.content = (x.content - dt / SWITCH_FADE_OUT_SECS).max(0.);
            if x.content <= 0. {
                x.swap_pending = false;
                swapped = true;
                self.placed = (x.to_seat, x.to_panel);
                self.direction = Direction::Opening;
            }
        } else if x.t.pos >= SWITCH_FADE_IN_AT {
            x.content = (x.content + dt / SWITCH_FADE_IN_SECS).min(1.);
        }
        let at_rest = (x.t.pos - 1.).abs() < SWITCH_REST_POS && x.t.vel.abs() < SWITCH_REST_SPEED;
        if at_rest && !x.swap_pending && x.content >= 1. {
            return self.settled(1.);
        }
        let (seat, body) = Self::shape_of(&x);
        let alpha = smooth(x.content);
        let entering = !x.swap_pending;
        let ghost = needs_frame(self.applied, body).then_some(body);
        if let Some(rect) = ghost {
            self.applied = Some(rect);
        }
        let scene = self.scene(seat, body, 1., true);
        self.transfer = Some(x);
        Frame {
            ghost,
            ghost_visible: true,
            scene,
            panel_alpha: alpha,
            panel_offset: self.slide(entering, alpha),
            move_panel: entering,
            swapped,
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
        let done = p == self.target();
        if done
            && self.direction == Direction::Closing
            && let Some((seat, panel)) = self.next.take()
        {
            self.seat = seat;
            self.panel = panel;
            self.placed = (seat, panel);
            self.direction = Direction::Opening;
            return Frame {
                ghost: None,
                ghost_visible: false,
                scene: None,
                panel_alpha: 0.,
                panel_offset: self.offset(0.),
                move_panel: true,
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
            move_panel: true,
            swapped: false,
            done,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dock::motion::{
        CONTENT_FADE_END as FADE_END, CONTENT_FADE_START as FADE_START,
    };

    const FRAME: f32 = 1. / 60.;
    const PANEL_W: f32 = 384.;

    fn seat() -> Rect {
        Rect::new(956., 300., 44., 44.)
    }

    fn panel() -> Rect {
        Rect::new(550., 120., PANEL_W, 560.)
    }

    fn other_seat() -> Rect {
        Rect::new(956., 500., 44., 44.)
    }

    fn other_panel() -> Rect {
        Rect::new(550., 240., PANEL_W, 560.)
    }

    fn left_seat() -> Rect {
        Rect::new(0., 300., 44., 44.)
    }

    fn left_panel() -> Rect {
        Rect::new(66., 120., PANEL_W, 560.)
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

    /// Starts a seat switch on a settled open panel; the frames until it is done.
    fn switch_frames() -> (PanelMotion, Vec<Frame>) {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        let frames = run(&mut m);
        (m, frames)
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
    fn the_shape_leaves_the_seat_side_and_ends_on_the_panel() {
        let mut m = open_motion(Edge::Right);
        let first = m.advance(FRAME);
        let start = first.ghost.expect("the first tick sets the first frame");
        // It grows out of the seat's panel-facing edge, not out of the avatar.
        assert!(start.right() <= seat().x + 1e-3, "{start:?}");
        assert!(start.w < panel().w);
        assert!(first.ghost_visible);
        let frames = run(&mut m);
        assert!(frames.last().unwrap().done);
        assert!((m.progress() - 1.).abs() < 1e-6);
    }

    #[test]
    fn the_body_never_covers_the_seat_for_either_edge() {
        // Issue 3: a dark square over the avatar at the start of the open.
        for edge in [Edge::Right, Edge::Left] {
            let seat = match edge {
                Edge::Right => seat(),
                Edge::Left => left_seat(),
            };
            let origin = grow_origin(seat, edge);
            assert_eq!(origin.w, 0., "{edge:?} starts as a sliver");
            let mut m = open_motion(edge);
            m.advance(0.);
            for frame in run(&mut m) {
                let Some(body) = frame.scene.and_then(|s| s.body) else {
                    continue;
                };
                match edge {
                    Edge::Right => assert!(body.right() <= seat.x + 1e-3, "{edge:?} {body:?}"),
                    Edge::Left => assert!(body.x >= seat.right() - 1e-3, "{edge:?} {body:?}"),
                }
            }
        }
    }

    #[test]
    fn the_content_ramps_between_the_named_progress_values() {
        assert_eq!(panel_alpha(0.), 0.);
        assert_eq!(panel_alpha(FADE_START), 0.);
        assert!(panel_alpha(0.5) > 0. && panel_alpha(0.5) < 1.);
        assert_eq!(panel_alpha(FADE_END), 1.);
        assert_eq!(panel_alpha(1.04), 1.);
        let mut last = 0.;
        for step in 0..=100 {
            let a = panel_alpha(step as f32 / 100.);
            assert!(a >= last, "the ramp is monotone");
            last = a;
        }
        // Visibly arriving by about half progress.
        assert!(panel_alpha(0.55) > 0.1);
    }

    #[test]
    fn there_is_no_empty_box_phase_while_opening() {
        // Issue 1: once the body covers more than half of the panel, the
        // content is already arriving.
        for edge in [Edge::Right, Edge::Left] {
            let target = match edge {
                Edge::Right => panel(),
                Edge::Left => left_panel(),
            };
            let mut m = open_motion(edge);
            let mut checked = 0;
            for frame in run(&mut m) {
                let Some(body) = frame.scene.and_then(|s| s.body) else {
                    continue;
                };
                if body.w > target.w / 2. && body.h > target.h / 2. {
                    assert!(
                        frame.panel_alpha > 0.,
                        "{edge:?}: an empty box of {body:?} at alpha 0"
                    );
                    checked += 1;
                }
            }
            assert!(checked > 3, "{edge:?}: the body was never past half");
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
        let origin = grow_origin(seat(), Edge::Right);
        for frame in std::iter::once(&first).chain(&frames) {
            if let Some(rect) = frame.ghost {
                assert!(rect_distance(rect, origin) >= MIN_FRAME_STEP_PX);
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
    fn a_seat_switch_moves_the_shape_to_the_new_panel_without_closing() {
        let (m, frames) = switch_frames();
        let swaps = frames.iter().filter(|f| f.swapped).count();
        assert_eq!(swaps, 1);
        assert!(frames.last().unwrap().done);
        assert!((m.progress() - 1.).abs() < 1e-6);
        assert_eq!(m.panel, other_panel());
        // The body moves from the old panel rect to the new one.
        let bodies: Vec<Rect> = frames
            .iter()
            .filter_map(|f| f.scene.and_then(|s| s.body))
            .collect();
        assert!(bodies.len() > 5);
        assert!(rect_distance(bodies[0], panel()) < 60.);
        assert!(rect_distance(*bodies.last().unwrap(), other_panel()) < 5.);
    }

    #[test]
    fn a_seat_switch_never_shrinks_the_shape() {
        // Issue 4: it used to shrink into the old seat first.
        let (_, frames) = switch_frames();
        for frame in &frames {
            if let Some(body) = frame.scene.and_then(|s| s.body) {
                assert!(
                    body.w > panel().w * 0.5 && body.h > panel().h * 0.5,
                    "the shape collapsed to {body:?}"
                );
            }
        }
    }

    #[test]
    fn the_swap_happens_while_the_content_is_invisible_and_it_comes_back_after() {
        let (_, frames) = switch_frames();
        let at = frames.iter().position(|f| f.swapped).expect("a swap");
        assert_eq!(frames[at].panel_alpha, 0., "swapped while hidden");
        assert_eq!(
            frames[at].panel_offset,
            (CONTENT_SLIDE_PX, 0.),
            "and 8 px towards the seat"
        );
        // Out before the swap: alpha only falls.
        for pair in frames[..=at].windows(2) {
            assert!(pair[1].panel_alpha <= pair[0].panel_alpha + 1e-6);
        }
        // In after the swap: alpha only rises, and ends at 1 in place.
        for pair in frames[at..].windows(2) {
            assert!(pair[1].panel_alpha >= pair[0].panel_alpha - 1e-6);
        }
        let last = frames.last().unwrap();
        assert_eq!(last.panel_alpha, 1.);
        assert_eq!(last.panel_offset, (0., 0.));
        // Not yet at the new place when the content is invisible: the content
        // fades out while the shape is only part of the way.
        let body = frames[at].scene.and_then(|s| s.body).unwrap();
        assert!(rect_distance(body, other_panel()) > 5.);
    }

    #[test]
    fn the_neck_seat_end_slides_from_the_old_seat_to_the_new_seat() {
        let (m, frames) = switch_frames();
        let mids: Vec<f32> = frames
            .iter()
            .filter_map(|f| f.scene.and_then(|s| s.neck))
            .map(|n| (n.seat_top.y + n.seat_bottom.y) / 2.)
            .collect();
        assert!(mids.len() > 5, "the neck shows throughout the switch");
        assert!((mids[0] - seat().center().y).abs() < 30.);
        for pair in mids.windows(2) {
            assert!(
                pair[1] >= pair[0] - 0.5,
                "it only moves towards the new seat"
            );
        }
        let rest = m.resting_scene().unwrap().neck.unwrap();
        let mid = (rest.seat_top.y + rest.seat_bottom.y) / 2.;
        assert!((mid - other_seat().center().y).abs() < 1e-3);
        assert!(*mids.last().unwrap() > other_seat().center().y - 5.);
    }

    #[test]
    fn a_click_during_a_seat_switch_retargets_and_never_queues() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        for _ in 0..2 {
            m.advance(FRAME);
        }
        // A third seat before the swap replaces the pending one.
        let third_seat = Rect::new(956., 700., 44., 44.);
        let third_panel = Rect::new(560., 340., PANEL_W, 560.);
        m.switch_to(third_seat, third_panel);
        let frames = run(&mut m);
        assert_eq!(
            frames.iter().filter(|f| f.swapped).count(),
            1,
            "one swap, to the last seat clicked"
        );
        assert!((m.progress() - 1.).abs() < 1e-6);
        assert_eq!(m.panel, third_panel);
        // A click on the seat being left while it switches closes the switch.
        let mut c = open_motion(Edge::Right);
        run(&mut c);
        c.switch_to(other_seat(), other_panel());
        c.advance(FRAME);
        assert_eq!(c.direction(), Direction::Closing);
        c.retarget(Direction::Opening);
        let frames = run(&mut c);
        assert!(
            frames.iter().all(|f| !f.swapped),
            "the pending switch is dropped"
        );
        assert_eq!(c.panel, panel());
        assert_eq!(c.seat, seat());
        assert_eq!(frames.last().unwrap().panel_alpha, 1.);
    }

    #[test]
    fn a_switch_after_the_swap_turns_round_from_where_the_shape_is() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        while !m.advance(FRAME).swapped {}
        for _ in 0..3 {
            m.advance(FRAME);
        }
        let (_, before) = m.shape();
        m.switch_to(seat(), panel());
        let (_, after) = m.shape();
        assert!(rect_distance(before, after) < 1e-3, "no jump");
        assert_eq!(m.direction(), Direction::Closing);
        let mut swaps = 0;
        for frame in run(&mut m) {
            swaps += frame.swapped as usize;
            if let Some(body) = frame.scene.and_then(|s| s.body) {
                assert!(body.w > panel().w * 0.5, "{body:?}");
            }
        }
        assert_eq!(swaps, 1);
        assert_eq!(m.panel, panel());
    }

    #[test]
    fn a_close_in_the_middle_of_a_seat_switch_continues_from_where_it_is() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        let mut last = m.advance(FRAME);
        for _ in 0..3 {
            last = m.advance(FRAME);
        }
        m.retarget_seat(seat());
        m.retarget(Direction::Closing);
        let first = m.advance(FRAME);
        assert!(
            first.panel_alpha <= last.panel_alpha + 1e-3,
            "the content never jumps up: {} then {}",
            last.panel_alpha,
            first.panel_alpha
        );
        let frames = run(&mut m);
        let end = frames.last().unwrap();
        assert!(end.done && end.scene.is_none());
        assert_eq!(end.panel_alpha, 0.);
        assert!(frames.iter().all(|f| !f.swapped));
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
    fn closing_shrinks_into_the_seat_where_it_is_now() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        // The seat moved while the panel was open.
        m.retarget_seat(other_seat());
        m.retarget(Direction::Closing);
        let frames = run(&mut m);
        let last_set = frames.iter().rev().find_map(|f| f.ghost).unwrap();
        let origin = grow_origin(other_seat(), Edge::Right);
        assert!(rect_distance(last_set, origin) < 40., "{last_set:?}");
        assert!(rect_distance(last_set, grow_origin(seat(), Edge::Right)) > 100.);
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
    fn a_resting_panel_has_a_visible_neck_that_joins_the_dock_and_the_panel() {
        // Issue 5: the neck must be there and reach both sides at rest.
        for edge in [Edge::Right, Edge::Left] {
            let (seat, panel) = match edge {
                Edge::Right => (seat(), panel()),
                Edge::Left => (left_seat(), left_panel()),
            };
            let mut m = open_motion(edge);
            run(&mut m);
            let scene = m.resting_scene().expect("an open panel has a scene");
            let neck = scene.neck.expect("and a neck in it");
            let (at_seat, at_panel) = neck.thickness();
            assert!(at_seat > 10. && at_panel > at_seat, "{at_seat} {at_panel}");
            // It starts at the shape's edge, short of the seat, and reaches
            // into the panel's edge.
            match edge {
                Edge::Right => assert!(neck.seat_top.x < seat.x),
                Edge::Left => assert!(neck.seat_top.x > seat.right()),
            }
            match edge {
                Edge::Right => assert!(neck.target_top.x < panel.right()),
                Edge::Left => assert!(neck.target_top.x > panel.x),
            }
            // The window holds the gap between them.
            let gap = match edge {
                Edge::Right => Rect::new(panel.right(), seat.y, seat.x - panel.right(), seat.h),
                Edge::Left => Rect::new(seat.right(), seat.y, panel.x - seat.right(), seat.h),
            };
            assert!(gap.w > 1. && scene.window.contains_rect(&gap), "{edge:?}");
        }
    }

    #[test]
    fn closing_shrinks_the_neck_into_the_seat_and_ends_with_none() {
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
    fn a_changed_shape_span_reports_a_change_and_thins_the_resting_neck() {
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        // The seat is the last one: the shape ends right below it.
        let seat = seat();
        assert!(m.set_shape_span((seat.y - 8., seat.bottom() + 8.)));
        assert!(
            !m.set_shape_span((seat.y - 8., seat.bottom() + 8.)),
            "same span"
        );
        let before = m.resting_scene().unwrap().neck.unwrap().thickness().0;
        // A seat below was deleted: the shape ends at the seat, closer than the
        // corner radius allows.
        assert!(m.set_shape_span((seat.y - 8., seat.bottom())));
        let after = m.resting_scene().unwrap().neck.unwrap().thickness().0;
        assert!(after < before - 0.5, "{before} -> {after}");
    }

    #[test]
    fn retargeting_the_seat_re_anchors_the_resting_neck() {
        let mut m = open_motion(Edge::Right);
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
        // A switch: in place until the swap, then it moves with the content in.
        let (_, frames) = switch_frames();
        let at = frames.iter().position(|f| f.swapped).unwrap();
        assert!(
            frames[..at]
                .iter()
                .all(|f| !f.move_panel && f.panel_offset == (0., 0.))
        );
        assert!(frames[at..].iter().all(|f| f.move_panel));
        // Reduced motion keeps its slide.
        let mut r = PanelMotion::open(seat(), panel(), Edge::Right, Reduced::new(true));
        assert!(run(&mut r).iter().all(|f| f.move_panel));
    }

    #[test]
    fn a_reopen_after_a_close_in_a_switch_settles_on_the_real_panel() {
        // B2: switch, close mid-switch, reopen: the panel is where it really is.
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        for _ in 0..3 {
            m.advance(FRAME);
        }
        m.retarget(Direction::Closing);
        assert_eq!(m.panel, panel(), "the real place, not the moving body");
        assert_eq!(m.seat, seat());
        for _ in 0..3 {
            m.advance(FRAME);
        }
        m.retarget(Direction::Opening);
        let frames = run(&mut m);
        assert_eq!(m.panel, panel());
        let last = frames.last().unwrap();
        assert!(last.done);
        let neck = last.scene.and_then(|s| s.neck).expect("a resting neck");
        assert!(near_f(neck.target_top.x, panel().right() - 2.));
        let mid = (neck.seat_top.y + neck.seat_bottom.y) / 2.;
        assert!(near_f(mid, seat().center().y));
        assert_eq!(last.panel_alpha, 1.);
    }

    fn near_f(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn the_content_cap_does_not_outlive_a_switch_or_a_settle() {
        // B3: after a close in a switch and a reopen, the next close starts at 1.
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        for _ in 0..3 {
            m.advance(FRAME);
        }
        m.retarget(Direction::Closing);
        assert!(m.cap < 1.);
        m.switch_to(seat(), panel());
        assert_eq!(m.cap, 1., "a new switch starts from alpha 1");
        m.retarget(Direction::Closing);
        m.advance(FRAME);
        m.retarget(Direction::Opening);
        run(&mut m);
        assert_eq!(m.cap, 1.);
        m.retarget(Direction::Closing);
        assert!(m.advance(FRAME).panel_alpha > 0.9);
    }

    #[test]
    fn a_switch_continues_from_the_alpha_the_content_has() {
        // B4: the eased alpha is not eased a second time.
        let mut m = open_motion(Edge::Right);
        let mut before = 0.;
        while before < 0.3 {
            before = m.advance(FRAME).panel_alpha;
        }
        assert!(before > 0.05 && before < 0.95, "{before}");
        m.switch_to(other_seat(), other_panel());
        let first = m.advance(0.);
        assert!(
            (first.panel_alpha - before).abs() < 1e-3,
            "{before} {first:?}"
        );
        assert!(unsmooth(smooth(0.3)) - 0.3 < 1e-4);
    }

    #[test]
    fn a_second_click_on_the_pending_seat_keeps_the_spring_going() {
        // B5
        let mut m = open_motion(Edge::Right);
        run(&mut m);
        m.switch_to(other_seat(), other_panel());
        for _ in 0..3 {
            m.advance(FRAME);
        }
        let before = m.shape();
        m.switch_to(other_seat(), other_panel());
        assert_eq!(m.shape(), before, "the shape did not restart");
        let t = m.transfer.unwrap().t;
        assert!(t.pos > 0. && t.vel > 0.);
    }

    #[test]
    fn a_seat_switch_never_overshoots_its_place() {
        // B6
        let (_, frames) = switch_frames();
        for f in frames {
            if let Some(body) = f.scene.and_then(|s| s.body) {
                assert!(body.y <= other_panel().y + 0.5, "{body:?}");
            }
        }
    }
}
