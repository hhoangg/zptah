//! Dragging the dock along its edge (spec 7.3) and stretching it with the
//! drag velocity (spec 9, phase 2). Pure state stepped with explicit time, so
//! the tests need no clock and no window.
//!
//! The pointer is given in the display's coordinates (the window's top plus
//! the pointer's place in it, measured at the event), so it does not depend on
//! where the window was applied. While the button is held the dock follows the
//! pointer exactly (clamped to the work area), and its velocity is measured from
//! that motion. Once the button is let go, the drag-release spring carries the
//! dock from there to its rest position, so a drag never needs a second
//! animation and always ends exactly on `clamp(target)`.
use super::motion::{DragRelease, Reduced};
use super::placement::{Rect, centre_lean, y_to_offset};
use super::{AgentDock, MAX_STEP_SECS, STEP};
use gpui::Context;
use std::time::Instant;

/// Pixels of stretch per 1000 px/s of dock speed (spec 9 `STRETCH_PER_SPEED`).
pub(crate) const STRETCH_PER_SPEED: f32 = 9.;
/// Time constant, in seconds, of the smoothing of the measured dock velocity.
const VELOCITY_TAU: f32 = 0.04;
/// A press released after the pointer has been still this long, in seconds,
/// leaves with no velocity (a pause is not a fling).
const FLING_WINDOW_SECS: f32 = 0.08;
/// The most the dock stretches, in px (spec 9 `MAX_STRETCH`).
pub(crate) const MAX_STRETCH: f32 = 14.;
/// The pointer must travel this far, in px, before a press becomes a drag, so
/// a plain click on a seat still opens its panel.
pub(crate) const DRAG_THRESHOLD: f32 = 4.;

/// The stretch, in px, of a dock moving at `speed` px/s (either direction):
/// `STRETCH_PER_SPEED` per 1000 px/s, at most `MAX_STRETCH`.
pub(crate) fn stretch_px(speed: f32) -> f32 {
    if speed.is_nan() {
        return 0.;
    }
    (speed.abs() / 1000. * STRETCH_PER_SPEED).min(MAX_STRETCH)
}

/// The y of a dock of height `dock_h` kept inside `work`. With no travel room
/// the dock sits at the top of the work area.
pub(crate) fn clamp_dock_y(work: Rect, dock_h: f32, y: f32) -> f32 {
    let max = (work.bottom() - dock_h).max(work.y);
    if y.is_nan() {
        work.y
    } else {
        y.clamp(work.y, max)
    }
}

/// The dock window frame while it stretches: it grows on the trailing side
/// (above when moving down, below when moving up), by `stretch`, but never out
/// of `work`. `velocity` is the signed speed in px/s.
pub(crate) fn stretched_frame(dock: Rect, work: Rect, velocity: f32, stretch: f32) -> Rect {
    let stretch = stretch.max(0.);
    if stretch == 0. {
        return dock;
    }
    let (top, bottom) = if velocity > 0. {
        (dock.y - stretch, dock.bottom())
    } else {
        (dock.y, dock.bottom() + stretch)
    };
    let top = top.max(work.y);
    let bottom = bottom.min(work.bottom()).max(top);
    Rect::new(dock.x, top, dock.w, bottom - top)
}

/// How far seat `index` of `count` is pushed down inside the stretched window
/// (px): the first seat not at all, the last by the whole `stretch`.
pub(crate) fn seat_spread(stretch: f32, index: usize, count: usize) -> f32 {
    if count < 2 {
        return 0.;
    }
    stretch.max(0.) * index.min(count - 1) as f32 / (count - 1) as f32
}

/// One press on the dock, from the button going down to the dock coming to
/// rest. `y` values are the dock's top edge in the display's coordinates.
#[derive(Clone, Debug)]
pub(crate) struct Drag {
    work: Rect,
    dock_h: f32,
    /// The window's lean at the default offset (`placement::centre_lean`).
    lean: f32,
    /// How far below the dock's top edge the pointer went down (px).
    grab: f32,
    /// The dock's top edge when the button went down.
    start_y: f32,
    follow: DragRelease,
    target: f32,
    /// This press interrupted a dock still settling: it goes on to `settle_to`.
    settle_to: Option<f32>,
    active: bool,
    released: bool,
}

impl Drag {
    /// The button went down at `pointer_y` (display coordinates) on a dock with
    /// its top edge at `dock_y`, in `work`.
    pub(crate) fn press(work: Rect, dock_h: f32, lean: f32, dock_y: f32, pointer_y: f32) -> Self {
        let y = clamp_dock_y(work, dock_h, dock_y);
        Self {
            work,
            dock_h,
            lean,
            grab: pointer_y - y,
            start_y: y,
            follow: DragRelease::new(y, 0., y),
            target: y,
            settle_to: None,
            active: false,
            released: false,
        }
    }

    /// The pointer moved to `pointer_y` (display coordinates), `dt` seconds
    /// after the last event. Returns the dock's y to show (the pointer's place
    /// clamped to the work area) once the press is a drag, `None` while it is
    /// still under the threshold or after release.
    pub(crate) fn pointer_moved(
        &mut self,
        pointer_y: f32,
        dt: f32,
        reduced: Reduced,
    ) -> Option<f32> {
        if self.released || pointer_y.is_nan() {
            return None;
        }
        let wanted = pointer_y - self.grab;
        if !self.active {
            if (wanted - self.start_y).abs() < DRAG_THRESHOLD {
                return None;
            }
            self.active = true;
        }
        let before = self.follow.position();
        self.target = clamp_dock_y(self.work, self.dock_h, wanted);
        // Held, the dock is exactly where the pointer puts it. Its speed is
        // what it really travelled (nothing while pinned at an end), smoothed
        // by time so the event rate does not matter.
        let velocity = if !reduced.springs() {
            0.
        } else if dt > 0. {
            let measured = (self.target - before) / dt;
            let keep = (-dt / VELOCITY_TAU).exp();
            self.follow.velocity() * keep + measured * (1. - keep)
        } else {
            self.follow.velocity()
        };
        // Pinned at an end it has nothing to carry outward: it comes to rest
        // exactly flush, with no overshoot.
        let max = (self.work.bottom() - self.dock_h).max(self.work.y);
        let outward =
            (self.target >= max && velocity > 0.) || (self.target <= self.work.y && velocity < 0.);
        self.follow
            .track(self.target, if outward { 0. } else { velocity });
        Some(self.target)
    }

    /// The pointer has been still for `secs` seconds. A release after a pause
    /// leaves with no speed, so the dock does not fling on stale motion.
    pub(crate) fn pointer_idle(&mut self, secs: f32) {
        if secs > FLING_WINDOW_SECS {
            self.follow.track(self.follow.position(), 0.);
        }
    }

    /// The work area or the dock height changed under the press: clamp again.
    pub(crate) fn set_area(&mut self, work: Rect, dock_h: f32, lean: f32) {
        self.lean = lean;
        self.work = work;
        self.dock_h = dock_h;
        self.target = clamp_dock_y(work, dock_h, self.target);
        self.follow.retarget(self.target);
    }

    /// Marks this press as one that interrupted a settling dock whose rest
    /// position was `rest`: if it turns out to be no drag, the dock settles on.
    pub(crate) fn resume_settle(&mut self, rest: f32) {
        self.settle_to = Some(rest);
        self.target = rest;
        self.follow.retarget(rest);
    }

    /// Whether a press that was no drag must carry on settling the dock.
    pub(crate) fn must_settle(&self) -> bool {
        !self.active && self.settle_to.is_some()
    }

    /// The button went up. Returns the offset (0..=1) to save, when the press
    /// was a drag.
    pub(crate) fn release(&mut self) -> Option<f32> {
        if self.released {
            return None;
        }
        self.released = true;
        self.active
            .then(|| y_to_offset(self.work, self.dock_h, self.lean, self.target))
    }

    /// Steps the follow spring by `dt` (the loop that runs after release).
    /// The shown y and whether it is still moving.
    pub(crate) fn advance(&mut self, dt: f32, reduced: Reduced) -> (f32, bool) {
        let (y, moving) = self.follow.advance(dt, reduced);
        // The spring may carry the dock past an end when released moving toward
        // it: it is never shown outside the work area.
        let min = self.work.y;
        let max = (self.work.bottom() - self.dock_h).max(min);
        if y < min || y > max {
            let edge = y.clamp(min, max);
            self.follow.track(edge, 0.);
            self.follow.retarget(self.target);
            return (edge, true);
        }
        (y, moving)
    }

    /// The y the dock is shown at now.
    pub(crate) fn y(&self) -> f32 {
        self.follow.position()
    }

    /// Where the dock comes to rest.
    pub(crate) fn rest_y(&self) -> f32 {
        self.target
    }

    /// The dock's speed in px/s, signed (down is positive).
    pub(crate) fn velocity(&self) -> f32 {
        self.follow.velocity()
    }

    /// The stretch to draw now, in px.
    pub(crate) fn stretch(&self) -> f32 {
        stretch_px(self.velocity())
    }

    /// The press has become a drag (a click must then not open a panel).
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    pub(crate) fn is_released(&self) -> bool {
        self.released
    }
}

/// The controller's part of a drag: the press in progress or settling, and
/// what a click right after a drag must not do.
#[derive(Default)]
pub(crate) struct DragState {
    session: Option<Drag>,
    last_event: Option<Instant>,
    /// A drag just ended: the click that follows it must not open a panel.
    suppress_click: bool,
    /// The click of this press was already swallowed while the drag was still
    /// held (the seat's click can run before the button-up that ends the drag),
    /// so ending the drag must not swallow the next one too.
    click_swallowed: bool,
    /// Bumped by every press; a settle loop of an older press ends.
    generation: u64,
    /// The display the press began on; the session ends if it changes.
    display: Option<gpui::DisplayId>,
}

impl AgentDock {
    /// Whether a drag is under way or still settling. The dock window is then
    /// placed by the drag, not by `sync`.
    pub(crate) fn drag_busy(&self) -> bool {
        self.drag.session.is_some()
    }

    /// True once after a drag: the click that ends it is not a seat click.
    pub(crate) fn swallow_click(&mut self) -> bool {
        // A drag still held counts; one already released (settling) does not,
        // or the next real click would be swallowed too.
        if std::mem::take(&mut self.drag.suppress_click) {
            return true;
        }
        let held = self
            .drag
            .session
            .as_ref()
            .is_some_and(|d| d.is_active() && !d.is_released());
        if held {
            self.drag.click_swallowed = true;
        }
        held
    }

    pub(crate) fn drag_press(&mut self, pointer_y: f32) {
        let Some(geometry) = self.geometry else {
            return;
        };
        self.drag.suppress_click = false;
        self.drag.click_swallowed = false;
        self.drag.generation = self.drag.generation.wrapping_add(1);
        self.drag.last_event = Some(Instant::now());
        self.drag.display = geometry.display;
        // A press on a dock that is still settling continues from where it is.
        let previous = self.drag.session.as_ref().map(|d| (d.y(), d.rest_y()));
        let y = previous.map_or(geometry.dock.y, |p| p.0);
        let mut session = Drag::press(
            geometry.work,
            geometry.dock.h,
            centre_lean(geometry.scale),
            y,
            pointer_y,
        );
        if let Some((_, rest)) = previous {
            session.resume_settle(rest);
        }
        self.drag.session = Some(session);
    }

    /// Gives the session the work area and dock height as they are now. False
    /// (and the session is dropped, the dock re-placed) when the display
    /// changed under it.
    fn refresh_drag_area(&mut self, cx: &mut Context<Self>) -> bool {
        let same = self
            .geometry
            .is_some_and(|g| g.display == self.drag.display);
        let Some(geometry) = self.geometry.filter(|_| same) else {
            self.drag.session = None;
            self.sync(cx);
            return false;
        };
        if let Some(session) = self.drag.session.as_mut() {
            session.set_area(geometry.work, geometry.dock.h, centre_lean(geometry.scale));
        }
        true
    }

    pub(crate) fn drag_move(&mut self, pointer_y: f32, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = self
            .drag
            .last_event
            .map_or(0., |last| now.saturating_duration_since(last).as_secs_f32())
            .min(MAX_STEP_SECS);
        self.drag.last_event = Some(now);
        if self.drag.session.is_none() || !self.refresh_drag_area(cx) {
            return;
        }
        let reduced = Reduced::new(cx.reduce_motion());
        let Some(session) = self.drag.session.as_mut() else {
            return;
        };
        let was_active = session.is_active();
        if session.pointer_moved(pointer_y, dt, reduced).is_none() {
            return;
        }
        if !was_active {
            // A panel beside the old position would be left behind.
            self.close_panel(cx);
            self.hover_event(super::hover_card::HoverEvent::DragStart, cx);
        }
        self.apply_drag_frame(false, cx);
    }

    pub(crate) fn drag_end(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.drag.session.as_mut() else {
            return;
        };
        if session.is_released() {
            return;
        }
        if !self.refresh_drag_area(cx) {
            return;
        }
        let Some(session) = self.drag.session.as_mut() else {
            return;
        };
        let idle = self.drag.last_event.map_or(0., |last| {
            Instant::now().saturating_duration_since(last).as_secs_f32()
        });
        session.pointer_idle(idle);
        let offset = session.release();
        let settle = session.must_settle();
        if session.is_active() && !self.drag.click_swallowed {
            self.drag.suppress_click = true;
        }
        let Some(offset) = offset else {
            if settle {
                // The press interrupted a settle and never became a drag.
                self.start_settle(cx);
            } else {
                self.drag.session = None;
            }
            return;
        };
        self.save_offset(offset, cx);
        self.start_settle(cx);
    }

    /// Tells the shell to store the offset for the display the dock is on.
    fn save_offset(&mut self, offset: f32, cx: &mut Context<Self>) {
        let Some(monos) = self.monos.upgrade() else {
            return;
        };
        let (ids, infos) = super::display_infos(cx);
        let key = self
            .geometry
            .and_then(|g| g.display)
            .and_then(|id| ids.iter().position(|d| *d == id))
            .and_then(|i| infos.get(i))
            .map(|d| d.key.clone());
        if let Some(key) = key {
            monos.update(cx, |monos, cx| monos.dock_moved(key, offset, cx));
        }
    }

    /// Runs the release spring until the dock rests. The loop exists only
    /// while the dock moves.
    fn start_settle(&mut self, cx: &mut Context<Self>) {
        let generation = self.drag.generation;
        self.drag.last_event = Some(cx.background_executor().now());
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STEP).await;
                let now = cx.background_executor().now();
                let Ok(more) = this.update(cx, |dock, cx| dock.settle_step(generation, now, cx))
                else {
                    break;
                };
                if !more {
                    break;
                }
            }
        })
        .detach();
    }

    /// One step of the release spring. False when the loop must end.
    fn settle_step(&mut self, generation: u64, now: Instant, cx: &mut Context<Self>) -> bool {
        if generation != self.drag.generation {
            return false;
        }
        let dt = self
            .drag
            .last_event
            .map_or(0., |last| now.saturating_duration_since(last).as_secs_f32())
            .min(MAX_STEP_SECS);
        self.drag.last_event = Some(now);
        if !self.refresh_drag_area(cx) {
            return false;
        }
        let reduced = Reduced::new(cx.reduce_motion());
        let Some(session) = self.drag.session.as_mut() else {
            return false;
        };
        let (_, moving) = session.advance(dt, reduced);
        self.apply_drag_frame(!moving, cx);
        if moving {
            return true;
        }
        self.drag.session = None;
        // The saved offset reached the dock preferences: let `sync` agree.
        self.sync(cx);
        false
    }

    /// Puts the dock window where the drag has it. `at_rest` draws it exactly
    /// on its rest position, without stretch.
    fn apply_drag_frame(&mut self, at_rest: bool, cx: &mut Context<Self>) {
        let (Some(geometry), Some(session)) = (self.geometry, self.drag.session.as_ref()) else {
            return;
        };
        let y = if at_rest {
            session.rest_y()
        } else {
            session.y()
        };
        let dock = Rect::new(geometry.dock.x, y, geometry.dock.w, geometry.dock.h);
        let (velocity, stretch) = if at_rest {
            (0., 0.)
        } else {
            (session.velocity(), session.stretch())
        };
        let frame = stretched_frame(dock, geometry.work, velocity, stretch);
        let Some(handle) = self.window else {
            return;
        };
        let dragging = self
            .drag
            .session
            .as_ref()
            .is_some_and(|d| d.is_active() && !d.is_released());
        let _ = handle.update(cx, |view, _, cx| {
            // `|` so both setters always run.
            if view.set_stretch(stretch) | view.set_dragging(dragging) {
                cx.notify();
            }
        });
        let display = geometry.display;
        // Resizing runs AppKit callbacks, so it waits until no update is on the stack.
        cx.spawn(async move |_, cx| {
            cx.update(|cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    super::set_window_frame(window, display, frame, cx);
                });
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect {
        x: 0.,
        y: 25.,
        w: 1440.,
        h: 800.,
    };
    const DOCK_H: f32 = 200.;
    const FRAME: f32 = 1. / 60.;
    const FULL: Reduced = Reduced::new(false);
    const REDUCED: Reduced = Reduced::new(true);

    /// A press `grab` px below the top of a dock at `dock_y`; the pointer is
    /// on the display, so it is at `dock_y + grab`.
    fn drag_at(dock_y: f32, grab: f32) -> Drag {
        Drag::press(WORK, DOCK_H, 0., dock_y, dock_y + grab)
    }

    /// Moves the pointer so the dock should rest `by` px from where it was
    /// pressed, in `steps` equal moves.
    fn drag_by(d: &mut Drag, grab: f32, by: f32, steps: usize) {
        let start = d.y();
        for i in 1..=steps {
            let want = start + by * i as f32 / steps as f32;
            d.pointer_moved(want + grab, FRAME, FULL);
        }
    }

    #[test]
    fn a_press_under_the_threshold_is_not_a_drag() {
        let mut d = drag_at(300., 20.);
        assert_eq!(
            d.pointer_moved(320. + DRAG_THRESHOLD - 1., FRAME, FULL),
            None
        );
        assert!(!d.is_active());
        assert_eq!(d.release(), None, "a click saves nothing");
    }

    #[test]
    fn crossing_the_threshold_starts_the_drag_and_the_dock_follows() {
        let mut d = drag_at(300., 20.);
        let y = d.pointer_moved(360., FRAME, FULL).expect("a drag");
        assert!(d.is_active());
        assert!(y > 300., "the dock moves toward the pointer: {y}");
        assert_eq!(d.rest_y(), 340.);
    }

    #[test]
    fn the_target_is_clamped_to_the_work_area_at_both_ends() {
        let mut d = drag_at(300., 20.);
        d.pointer_moved(-5000., FRAME, FULL);
        assert_eq!(d.rest_y(), WORK.y);
        let mut d = drag_at(300., 20.);
        d.pointer_moved(5000., FRAME, FULL);
        assert_eq!(d.rest_y(), WORK.bottom() - DOCK_H);
    }

    #[test]
    fn clamp_dock_y_handles_a_dock_taller_than_the_work_area_and_nan() {
        assert_eq!(clamp_dock_y(WORK, 2000., 300.), WORK.y);
        assert_eq!(clamp_dock_y(WORK, DOCK_H, f32::NAN), WORK.y);
        assert_eq!(clamp_dock_y(WORK, DOCK_H, 100.), 100.);
    }

    #[test]
    fn release_returns_the_offset_of_the_rest_position() {
        let mut d = drag_at(300., 20.);
        drag_by(&mut d, 20., 100., 30);
        let offset = d.release().expect("a drag saves an offset");
        let travel = WORK.h - DOCK_H;
        assert!((offset - (400. - WORK.y) / travel).abs() < 1e-3, "{offset}");
        assert!((0. ..=1.).contains(&offset));
        assert_eq!(d.release(), None, "the second release saves nothing");
        assert!(d.is_released());
    }

    #[test]
    fn dragging_past_either_end_saves_exactly_0_or_1() {
        let mut d = drag_at(300., 20.);
        d.pointer_moved(-9000., FRAME, FULL);
        assert_eq!(d.release(), Some(0.));
        let mut d = drag_at(300., 20.);
        d.pointer_moved(9000., FRAME, FULL);
        assert_eq!(d.release(), Some(1.));
    }

    #[test]
    fn moves_after_release_are_ignored() {
        let mut d = drag_at(300., 20.);
        d.pointer_moved(380., FRAME, FULL);
        d.release();
        assert_eq!(d.pointer_moved(700., FRAME, FULL), None);
    }

    #[test]
    fn the_release_spring_settles_on_the_target_by_fixed_steps() {
        let mut d = drag_at(300., 20.);
        // Let go while moving: the dock carries on with its speed and settles.
        for i in 1..=10 {
            d.pointer_moved(320. + 20. * i as f32, FRAME, FULL);
        }
        d.release();
        let target = d.rest_y();
        assert_eq!(d.y(), target, "held, the dock was on the target");
        assert!(d.velocity() > 0.);
        let mut moving = true;
        let mut steps = 0;
        let mut shown = d.y();
        while moving {
            (shown, moving) = d.advance(FRAME, FULL);
            steps += 1;
            assert!(steps < 2000, "the spring must settle");
        }
        assert_eq!(shown, target);
        assert_eq!(d.velocity(), 0.);
    }

    #[test]
    fn the_release_spring_never_leaves_the_work_area_noticeably() {
        let mut d = drag_at(300., 20.);
        d.pointer_moved(9000., FRAME, FULL);
        d.release();
        let max = WORK.bottom() - DOCK_H;
        let mut top: f32 = 0.;
        for _ in 0..600 {
            let (y, moving) = d.advance(FRAME, FULL);
            top = top.max(y);
            if !moving {
                break;
            }
        }
        assert!(top < max + 2., "300/30 barely overshoots: {top} vs {max}");
    }

    #[test]
    fn reduced_motion_jumps_to_the_pointer_and_the_rest_position() {
        let mut d = drag_at(300., 20.);
        let y = d.pointer_moved(520., FRAME, REDUCED).unwrap();
        assert_eq!(y, 500.);
        d.release();
        assert_eq!(d.advance(FRAME, REDUCED), (500., false));
    }

    #[test]
    fn stretch_follows_the_speed_and_is_clamped() {
        assert_eq!(stretch_px(0.), 0.);
        assert_eq!(STRETCH_PER_SPEED, 9.);
        assert!((stretch_px(1000.) - 9.).abs() < 1e-5);
        assert!((stretch_px(-500.) - 4.5).abs() < 1e-5, "either direction");
        assert_eq!(stretch_px(1e6), MAX_STRETCH);
        assert_eq!(stretch_px(-1e6), MAX_STRETCH);
        assert_eq!(stretch_px(f32::NAN), 0.);
    }

    #[test]
    fn a_fast_drag_stretches_and_a_settled_dock_does_not() {
        let mut d = drag_at(300., 20.);
        d.pointer_moved(620., FRAME, FULL);
        assert!(d.velocity() > 0.);
        assert!(d.stretch() > 0.);
        d.release();
        while d.advance(FRAME, FULL).1 {}
        assert_eq!(d.stretch(), 0.);
    }

    #[test]
    fn the_stretched_frame_grows_on_the_trailing_side_inside_the_work_area() {
        let dock = Rect::new(1396., 300., 44., DOCK_H);
        let down = stretched_frame(dock, WORK, 800., 10.);
        assert_eq!((down.y, down.bottom()), (290., 500.));
        let up = stretched_frame(dock, WORK, -800., 10.);
        assert_eq!((up.y, up.bottom()), (300., 510.));
        assert_eq!(stretched_frame(dock, WORK, 800., 0.), dock);
        let top = Rect::new(1396., WORK.y, 44., DOCK_H);
        let clipped = stretched_frame(top, WORK, 800., 10.);
        assert_eq!(clipped.y, WORK.y, "never above the work area");
        let low = Rect::new(1396., WORK.bottom() - DOCK_H, 44., DOCK_H);
        let clipped = stretched_frame(low, WORK, -800., 10.);
        assert_eq!(clipped.bottom(), WORK.bottom(), "never below it");
    }

    #[test]
    fn seats_spread_from_the_leading_to_the_trailing_one() {
        assert_eq!(seat_spread(10., 0, 3), 0.);
        assert_eq!(seat_spread(10., 1, 3), 5.);
        assert_eq!(seat_spread(10., 2, 3), 10.);
        assert_eq!(seat_spread(10., 0, 1), 0.);
        assert_eq!(seat_spread(-4., 2, 3), 0.);
        assert_eq!(
            seat_spread(10., 9, 3),
            10.,
            "an index past the end is clamped"
        );
    }

    fn info(id: u32, uuid: Option<&str>, x: f32) -> super::super::displays::DisplayInfo {
        use super::super::displays::{DisplayInfo, DisplayKey};
        let bounds = Rect::new(x, 0., 1440., 900.);
        DisplayInfo {
            id,
            key: DisplayKey {
                uuid: uuid.map(str::to_string),
                bounds,
            },
            bounds,
            visible_bounds: Rect::new(x, WORK.y, 1440., WORK.h),
            primary: x == 0.,
        }
    }

    #[test]
    fn a_dragged_offset_is_saved_per_display_and_found_again_by_bounds() {
        use super::super::settings::DockPrefs;
        let mut prefs = DockPrefs::default();
        let (a, b) = (info(0, Some("uuid-a"), 0.), info(1, Some("uuid-b"), 1440.));
        let both = [a.clone(), b.clone()];
        let mut d = drag_at(300., 20.);
        d.pointer_moved(9000., FRAME, FULL);
        prefs.save_offset(&both, &b, d.release().unwrap());
        assert_eq!(prefs.offset_for(&both, &b), 1.);
        assert_eq!(
            prefs.offset_for(&both, &a),
            0.5,
            "the other display is untouched"
        );
        // The display comes back with a new id and uuid but the same bounds.
        let back = [a.clone(), info(7, Some("uuid-new"), 1440.)];
        assert_eq!(prefs.offset_for(&back, &back[1]), 1.);
        assert_eq!(prefs.offset_for(&back, &back[0]), 0.5);
    }

    #[test]
    fn a_press_that_interrupts_a_settle_and_never_drags_settles_on() {
        let mut d = drag_at(300., 20.);
        d.pointer_moved(820., FRAME, FULL);
        d.release();
        for _ in 0..3 {
            d.advance(FRAME, FULL);
        }
        let rest = d.rest_y();
        // A new press on the moving dock, released without a drag.
        let mut again = Drag::press(WORK, DOCK_H, 0., d.y(), d.y() + 20.);
        again.resume_settle(rest);
        assert_eq!(again.pointer_moved(d.y() + 21., FRAME, FULL), None);
        assert_eq!(again.release(), None);
        assert!(again.must_settle());
        let mut moving = true;
        let mut shown = again.y();
        let mut steps = 0;
        while moving {
            (shown, moving) = again.advance(FRAME, FULL);
            steps += 1;
            assert!(steps < 2000);
        }
        assert_eq!(shown, rest);
        assert_eq!(again.stretch(), 0.);
    }

    #[test]
    fn a_press_on_a_stretched_settling_dock_that_does_not_move_is_no_drag() {
        // The press is on the display, so a stretched window frame (its top
        // above the dock's y) changes nothing.
        let mut d = Drag::press(WORK, DOCK_H, 0., 300., 320.);
        d.resume_settle(340.);
        assert_eq!(d.pointer_moved(320., FRAME, FULL), None);
        assert!(!d.is_active());
        assert_eq!(d.release(), None);
    }

    #[test]
    fn a_plain_click_does_not_need_a_settle() {
        let mut d = drag_at(300., 20.);
        assert_eq!(d.release(), None);
        assert!(!d.must_settle());
    }

    #[test]
    fn the_dock_is_exactly_at_the_clamped_pointer_on_every_move_while_held() {
        let mut d = drag_at(300., 20.);
        // Moves of any size, pauses of any length, past both ends and back.
        let path = [
            6., 12., 150., 151., 300., 900., 700., 120., -400., -50., 40.,
        ];
        let dts = [
            FRAME, 0.001, 0.05, FRAME, 0.2, FRAME, 0.0, FRAME, 0.016, 0.3, FRAME,
        ];
        for (p, dt) in path.into_iter().zip(dts) {
            let pointer = 320. + p;
            let want = clamp_dock_y(WORK, DOCK_H, pointer - 20.);
            if let Some(y) = d.pointer_moved(pointer, dt, FULL) {
                assert_eq!(y, want, "shown y follows the pointer at {p}");
                assert_eq!(d.y(), want);
                assert_eq!(d.rest_y(), want);
            }
        }
        assert!(d.is_active());
    }

    #[test]
    fn the_pointer_is_measured_on_the_display_so_the_window_position_is_irrelevant() {
        // Two drags with the same display pointer path end at the same y,
        // whatever frame the window had in between (it is not an input).
        let mut a = drag_at(300., 20.);
        let mut b = drag_at(300., 20.);
        for i in 1..=20 {
            let pointer = 320. + 9. * i as f32;
            a.pointer_moved(pointer, FRAME, FULL);
            if i % 3 == 0 {
                b.pointer_moved(pointer, FRAME, FULL);
            }
        }
        assert_eq!(a.y(), 300. + 180.);
        assert_eq!(b.y(), 300. + 9. * 18.);
        b.pointer_moved(320. + 180., FRAME, FULL);
        assert_eq!(a.y(), b.y(), "no state carried between moves but the speed");
    }

    #[test]
    fn a_fling_past_the_top_rests_exactly_flush_with_offset_0() {
        let mut d = drag_at(300., 20.);
        // A fast move up, then the pointer leaves the screen area.
        for i in 1..=6 {
            d.pointer_moved(320. - 80. * i as f32, FRAME, FULL);
        }
        assert_eq!(d.y(), WORK.y);
        assert_eq!(d.release(), Some(0.));
        let mut moving = true;
        let mut shown = d.y();
        let mut steps = 0;
        while moving {
            (shown, moving) = d.advance(FRAME, FULL);
            steps += 1;
            assert!(steps < 2000);
            assert!(shown >= WORK.y - 1e-3, "never above the work area: {shown}");
        }
        assert_eq!(shown, WORK.y);
        assert_eq!(d.stretch(), 0.);
    }

    #[test]
    fn a_fling_past_the_bottom_rests_exactly_flush_with_offset_1() {
        let mut d = drag_at(300., 20.);
        for i in 1..=6 {
            d.pointer_moved(320. + 120. * i as f32, FRAME, FULL);
        }
        let flush = WORK.bottom() - DOCK_H;
        assert_eq!(d.y(), flush);
        assert_eq!(d.release(), Some(1.));
        let mut moving = true;
        let mut shown = d.y();
        let mut steps = 0;
        while moving {
            (shown, moving) = d.advance(FRAME, FULL);
            steps += 1;
            assert!(steps < 2000);
            assert!(shown <= flush + 1e-3, "never below the work area: {shown}");
        }
        assert_eq!(shown, flush);
    }

    #[test]
    fn a_dock_pinned_at_an_end_has_no_speed_to_overshoot_with() {
        let mut d = drag_at(300., 20.);
        for i in 1..=40 {
            d.pointer_moved(320. + 60. * i as f32, FRAME, FULL);
        }
        assert_eq!(d.y(), WORK.bottom() - DOCK_H);
        assert!(d.velocity().abs() < 1., "{}", d.velocity());
    }

    #[test]
    fn a_release_near_the_bottom_with_high_speed_never_shows_past_the_end() {
        let mut d = drag_at(300., 20.);
        let flush = WORK.bottom() - DOCK_H;
        // Fast downward moves that stop 5 px short of the end.
        for i in 1..=10 {
            let y = 300. + (flush - 5. - 300.) * i as f32 / 10.;
            d.pointer_moved(y + 20., 0.004, FULL);
        }
        assert!(d.velocity() > 1000., "{}", d.velocity());
        d.release();
        let mut moving = true;
        let mut shown = d.y();
        let mut steps = 0;
        while moving {
            (shown, moving) = d.advance(FRAME, FULL);
            steps += 1;
            assert!(steps < 2000);
            assert!(shown <= flush, "never below the work area: {shown}");
        }
        assert_eq!(shown, d.rest_y());
    }

    #[test]
    fn a_move_with_no_elapsed_time_keeps_the_speed() {
        let mut d = drag_at(300., 20.);
        for i in 1..=5 {
            d.pointer_moved(320. + 10. * i as f32, FRAME, FULL);
        }
        let v = d.velocity();
        d.pointer_moved(320. + 60., 0., FULL);
        assert_eq!(d.velocity(), v);
    }

    #[test]
    fn a_pause_before_release_leaves_no_fling() {
        let mut d = drag_at(300., 20.);
        for i in 1..=10 {
            d.pointer_moved(320. + 10. * i as f32, FRAME, FULL);
        }
        assert!(d.velocity() > 0.);
        d.pointer_idle(0.5);
        assert_eq!(d.velocity(), 0.);
        assert_eq!(d.release(), Some(y_to_offset(WORK, DOCK_H, 0., 400.)));
    }

    #[test]
    fn the_dock_stretches_with_the_pointer_speed_while_held() {
        let mut d = drag_at(300., 20.);
        for i in 1..=30 {
            d.pointer_moved(320. + 6. * i as f32, FRAME, FULL);
        }
        // 6 px per 1/60 s is 360 px/s.
        assert!((d.velocity() - 360.).abs() < 20., "{}", d.velocity());
        assert!(d.stretch() > 0.);
    }

    #[test]
    fn a_smaller_work_area_clamps_the_target_again() {
        let mut d = drag_at(300., 20.);
        d.pointer_moved(820., FRAME, FULL);
        assert_eq!(d.rest_y(), WORK.bottom() - DOCK_H);
        let small = Rect::new(0., 25., 1440., 500.);
        d.set_area(small, DOCK_H, 0.);
        assert_eq!(d.rest_y(), small.bottom() - DOCK_H);
        assert_eq!(d.release(), Some(1.));
    }
}
