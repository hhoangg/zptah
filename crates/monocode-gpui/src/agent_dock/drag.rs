//! Dragging the dock along its edge (spec 7.3) and stretching it with the
//! drag velocity (spec 9, phase 2). Pure state stepped with explicit time, so
//! the tests need no clock and no window.
//!
//! The pointer is given in the dock window's own coordinates, as GPUI reports
//! it. The dock follows the pointer with the drag-release spring and, once the
//! button is let go, the same spring carries it to its rest position, so a
//! drag never needs a second animation.
use super::motion::{DragRelease, Reduced};
use super::placement::{Rect, y_to_offset};
use super::{AgentDock, MAX_STEP_SECS, STEP};
use gpui::{Bounds, Context, point, px, size};
use std::time::Instant;

/// Pixels of stretch per 1000 px/s of dock speed (spec 9 `STRETCH_PER_SPEED`).
pub(crate) const STRETCH_PER_SPEED: f32 = 9.;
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
    /// Where in the dock window the button went down (y, px).
    grab: f32,
    /// The dock's top edge when the button went down.
    start_y: f32,
    follow: DragRelease,
    target: f32,
    /// The top of the window as last applied (stretch included); the pointer
    /// is measured against this, not against the spring's y.
    frame_top: f32,
    /// This press interrupted a dock still settling: it goes on to `settle_to`.
    settle_to: Option<f32>,
    active: bool,
    released: bool,
}

impl Drag {
    /// The button went down at `pointer_y` (window coordinates) on a dock with
    /// its top edge at `dock_y`, in `work`.
    pub(crate) fn press(work: Rect, dock_h: f32, dock_y: f32, pointer_y: f32) -> Self {
        let y = clamp_dock_y(work, dock_h, dock_y);
        Self {
            work,
            dock_h,
            grab: pointer_y,
            start_y: y,
            follow: DragRelease::new(y, 0., y),
            target: y,
            frame_top: y,
            settle_to: None,
            active: false,
            released: false,
        }
    }

    /// The pointer moved to `pointer_y` (window coordinates), `dt` seconds
    /// after the last event. Returns the dock's y to show once the press is a
    /// drag, `None` while it is still under the threshold or after release.
    pub(crate) fn pointer_moved(
        &mut self,
        pointer_y: f32,
        dt: f32,
        reduced: Reduced,
    ) -> Option<f32> {
        if self.released || pointer_y.is_nan() {
            return None;
        }
        // The window sits at the shown y, so the pointer's place on the
        // display is the shown y plus its place in the window.
        let on_display = self.frame_top + pointer_y;
        let wanted = on_display - self.grab;
        if !self.active {
            if (wanted - self.start_y).abs() < DRAG_THRESHOLD {
                return None;
            }
            self.active = true;
        }
        self.target = clamp_dock_y(self.work, self.dock_h, wanted);
        self.follow.retarget(self.target);
        Some(self.follow.advance(dt, reduced).0)
    }

    /// Records the top of the window frame the caller applied (the stretched
    /// frame can start above the dock's own y).
    pub(crate) fn set_frame_top(&mut self, top: f32) {
        self.frame_top = top;
    }

    /// The work area or the dock height changed under the press: clamp again.
    pub(crate) fn set_area(&mut self, work: Rect, dock_h: f32) {
        self.work = work;
        self.dock_h = dock_h;
        self.target = clamp_dock_y(work, dock_h, self.target);
        self.follow.retarget(self.target);
    }

    /// Marks this press as one that interrupted a settling dock whose rest
    /// position was `rest`: if it turns out to be no drag, the dock settles on.
    ///
    /// `top` is the applied window top (a stretched frame starts above the
    /// dock's y); the pointer's place in the window is then offset from the
    /// dock's own top by `top - y`, so the grab accounts for it and a press
    /// that does not move is no drag.
    pub(crate) fn resume_settle(&mut self, rest: f32, top: f32) {
        self.grab += top - self.start_y;
        self.frame_top = top;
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
            .then(|| y_to_offset(self.work, self.dock_h, self.target))
    }

    /// Steps the follow spring by `dt` (the loop that runs after release).
    /// The shown y and whether it is still moving.
    pub(crate) fn advance(&mut self, dt: f32, reduced: Reduced) -> (f32, bool) {
        self.follow.advance(dt, reduced)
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
        let previous = self
            .drag
            .session
            .as_ref()
            .map(|d| (d.y(), d.rest_y(), d.frame_top));
        let y = previous.map_or(geometry.dock.y, |p| p.0);
        let mut session = Drag::press(geometry.work, geometry.dock.h, y, pointer_y);
        if let Some((_, rest, top)) = previous {
            session.resume_settle(rest, top);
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
            session.set_area(geometry.work, geometry.dock.h);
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
        let top = frame.y;
        let Some(handle) = self.window else {
            return;
        };
        let bounds = Bounds {
            origin: point(px(frame.x), px(frame.y)),
            size: size(px(frame.w), px(frame.h)),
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
        // Resizing runs AppKit callbacks, so it waits until no update is on the stack.
        cx.spawn(async move |this, cx| {
            cx.update(|cx| {
                let _ = handle.update(cx, |_, window, _| {
                    super::platform::platform().set_frame(window, bounds)
                });
            });
            // The pointer is measured against the frame that is really on
            // screen, so it is recorded once the frame was applied.
            let _ = this.update(cx, |dock, _| {
                if let Some(session) = dock.drag.session.as_mut() {
                    session.set_frame_top(top);
                }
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

    fn drag_at(dock_y: f32, grab: f32) -> Drag {
        Drag::press(WORK, DOCK_H, dock_y, grab)
    }

    /// Moves the pointer so the dock should rest `by` px from where it was
    /// pressed, in `steps` equal moves, with the window following (its applied
    /// top is what the next pointer position is measured against; the stretch
    /// is left out here).
    fn drag_by(d: &mut Drag, grab: f32, by: f32, steps: usize) {
        let start = d.y();
        for i in 1..=steps {
            let want = start + by * i as f32 / steps as f32;
            // Pointer in the window = where it is on the display minus the shown y.
            let pointer = want + grab - d.y();
            d.pointer_moved(pointer, FRAME, FULL);
            d.set_frame_top(d.y());
        }
    }

    #[test]
    fn a_press_under_the_threshold_is_not_a_drag() {
        let mut d = drag_at(300., 20.);
        assert_eq!(
            d.pointer_moved(20. + DRAG_THRESHOLD - 1., FRAME, FULL),
            None
        );
        assert!(!d.is_active());
        assert_eq!(d.release(), None, "a click saves nothing");
    }

    #[test]
    fn crossing_the_threshold_starts_the_drag_and_the_dock_follows() {
        let mut d = drag_at(300., 20.);
        let y = d.pointer_moved(60., FRAME, FULL).expect("a drag");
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
        d.pointer_moved(80., FRAME, FULL);
        d.release();
        assert_eq!(d.pointer_moved(400., FRAME, FULL), None);
    }

    #[test]
    fn the_release_spring_settles_on_the_target_by_fixed_steps() {
        let mut d = drag_at(300., 20.);
        // A fast flick: the dock lags far behind the target when released.
        d.pointer_moved(520., FRAME, FULL);
        d.release();
        let target = d.rest_y();
        assert!(d.y() < target, "still on its way");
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
        let y = d.pointer_moved(220., FRAME, REDUCED).unwrap();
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
        d.pointer_moved(420., FRAME, FULL);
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
        d.pointer_moved(520., FRAME, FULL);
        d.release();
        for _ in 0..3 {
            d.advance(FRAME, FULL);
        }
        let rest = d.rest_y();
        // A new press on the moving dock, released without a drag.
        let mut again = Drag::press(WORK, DOCK_H, d.y(), 20.);
        again.resume_settle(rest, d.y());
        assert_eq!(again.pointer_moved(21., FRAME, FULL), None);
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
    fn a_press_during_a_stretched_settle_that_does_not_move_is_no_drag() {
        let mut d = drag_at(300., 20.);
        // The window top is 14 px above the dock's y while it is stretched.
        d.resume_settle(340., 286.);
        assert_eq!(d.pointer_moved(20., FRAME, FULL), None);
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
    fn the_target_tracks_the_pointer_while_the_frame_is_stretched() {
        let mut d = drag_at(300., 20.);
        let mut frame_top = 300.;
        for i in 1..=30 {
            let want = 300. + 6. * i as f32;
            // The pointer on the display is where the dock should be plus the grab.
            let pointer = want + 20. - frame_top;
            if let Some(y) = d.pointer_moved(pointer, FRAME, FULL) {
                let dock = Rect::new(1396., y, 44., DOCK_H);
                let frame = stretched_frame(dock, WORK, d.velocity(), d.stretch());
                frame_top = frame.y;
                d.set_frame_top(frame_top);
            }
            if i > 2 {
                assert!(
                    (d.rest_y() - want).abs() < 1e-3,
                    "{i}: {} vs {want}",
                    d.rest_y()
                );
            }
        }
        assert!(d.stretch() > 0., "the test must run with stretch on");
    }

    #[test]
    fn a_smaller_work_area_clamps_the_target_again() {
        let mut d = drag_at(300., 20.);
        d.pointer_moved(520., FRAME, FULL);
        assert_eq!(d.rest_y(), WORK.bottom() - DOCK_H);
        let small = Rect::new(0., 25., 1440., 500.);
        d.set_area(small, DOCK_H);
        assert_eq!(d.rest_y(), small.bottom() - DOCK_H);
        assert_eq!(d.release(), Some(1.));
    }
}
