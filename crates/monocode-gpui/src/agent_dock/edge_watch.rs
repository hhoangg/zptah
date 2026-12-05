//! The hidden edge (spec 9): when the dock is tucked on macOS its window is
//! ordered out, so nothing shows at the screen edge. The dock comes back when
//! the pointer rests in the edge zone, the rect the strip used to occupy.
//!
//! Everything here is pure and platform independent: the zone, the transition
//! detector the mouse monitor feeds, and the dwell. Only the monitor itself
//! (`platform/macos.rs`) is macOS-only, so Linux and Windows test this too.
use super::placement::Rect;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long the pointer must rest in the edge zone before the dock comes back,
/// so sweeping across the edge does not open it.
pub(crate) const REVEAL_DWELL: Duration = Duration::from_millis(200);

/// The pointer crossed the zone's border.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transition {
    Entered,
    Left,
}

/// The edge zone in AppKit global coordinates (origin at the bottom-left of
/// the primary display, y up), the space `NSEvent.mouseLocation` reports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EdgeZone {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
}

impl EdgeZone {
    /// Converts `zone`, a rect relative to the top-left of its display (the
    /// dock's own space), once. `display` is that display's rect in global
    /// top-left coordinates (what `CGDisplayBounds` gives) and `primary_h` the
    /// height of the primary display, which is where AppKit's y axis starts.
    /// The zone touches the display's outer edge and ends exactly there: it is
    /// never padded past it, so it cannot spill onto a display that sits flush
    /// beside this one: `contains` is exclusive at the zone's far x end, so the
    /// first column of a display flush to the right is not inside.
    pub(crate) fn from_display(zone: Rect, display: Rect, primary_h: f64) -> Self {
        let left = f64::from(display.x) + f64::from(zone.x);
        let top = f64::from(display.y) + f64::from(zone.y);
        let (x0, x1) = (left, left + f64::from(zone.w));
        Self {
            x0,
            x1,
            y0: primary_h - (top + f64::from(zone.h)),
            y1: primary_h - top,
        }
    }

    /// Inclusive at the start of x and at both ends of y, exclusive at the end
    /// of x: for a right-edge dock that end is the first column of a display
    /// flush to the right, which is not ours.
    pub(crate) fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y <= self.y1
    }
}

/// Tells when the pointer enters or leaves the zone. A move that changes
/// nothing returns `None`, so the monitor callback does no more than a compare.
#[derive(Clone, Debug)]
pub(crate) struct EdgeWatch {
    zone: EdgeZone,
    inside: bool,
}

impl EdgeWatch {
    /// Starts from where the pointer is now, so a pointer that already rests in
    /// the zone is not an entry.
    pub(crate) fn new(zone: EdgeZone, x: f64, y: f64) -> Self {
        Self {
            zone,
            inside: zone.contains(x, y),
        }
    }

    pub(crate) fn moved(&mut self, x: f64, y: f64) -> Option<Transition> {
        let inside = self.zone.contains(x, y);
        if inside == self.inside {
            return None;
        }
        self.inside = inside;
        Some(if inside {
            Transition::Entered
        } else {
            Transition::Left
        })
    }
}

/// The watch with the one place a transition goes to. The monitor callbacks
/// call `feed` with the pointer; nothing else runs unless the pointer crossed.
pub(crate) struct EdgeSensor {
    watch: RefCell<EdgeWatch>,
    notify: Rc<dyn Fn(Transition)>,
}

impl EdgeSensor {
    pub(crate) fn new(watch: EdgeWatch, notify: Rc<dyn Fn(Transition)>) -> Self {
        Self {
            watch: RefCell::new(watch),
            notify,
        }
    }

    pub(crate) fn feed(&self, x: f64, y: f64) {
        // `try_borrow_mut`: a callback that re-enters (it never should) is skipped.
        let transition = self
            .watch
            .try_borrow_mut()
            .ok()
            .and_then(|mut watch| watch.moved(x, y));
        if let Some(transition) = transition {
            (self.notify)(transition);
        }
    }
}

/// The dwell: the pointer must rest in the zone for `REVEAL_DWELL`. Time is
/// passed in, so tests step a fake clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Dwell {
    since: Option<Instant>,
}

impl Dwell {
    pub(crate) fn apply(&mut self, transition: Transition, now: Instant) {
        self.since = match transition {
            Transition::Entered => Some(now),
            Transition::Left => None,
        };
    }

    pub(crate) fn reset(&mut self) {
        self.since = None;
    }

    /// The pointer has rested inside long enough.
    pub(crate) fn ready(&self, now: Instant) -> bool {
        self.since
            .is_some_and(|since| now.saturating_duration_since(since) >= REVEAL_DWELL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dock::placement::Edge;
    use std::cell::Cell;

    /// A 1440 x 900 primary display with a dock on its right edge, 600 pt tall
    /// at y = 300: its strip is x 1434..1440 and, in AppKit's y-up space, y 0..600.
    fn zone() -> EdgeZone {
        let dock = Rect::new(1396., 300., 44., 600.);
        let strip = super::super::autohide::tucked_frame(dock, Edge::Right, 1.);
        EdgeZone::from_display(strip, Rect::new(0., 0., 1440., 900.), 900.)
    }

    #[test]
    fn the_zone_is_the_strip_in_appkit_coordinates() {
        let z = zone();
        assert_eq!((z.x0, z.x1), (1434., 1440.));
        // Top-left y 300..900 is AppKit y 0..600.
        assert_eq!((z.y0, z.y1), (0., 600.));
    }

    #[test]
    fn the_zone_covers_the_last_column_of_the_display_and_not_the_next_one() {
        let z = zone();
        assert!(z.contains(1434., 300.), "inner border");
        assert!(z.contains(1439., 300.));
        assert!(z.contains(1439.99, 300.), "the last column of the display");
        assert!(
            !z.contains(1440., 300.),
            "the first column of a display flush to the right is not ours"
        );
        assert!(
            z.contains(1439., 0.) && z.contains(1439., 600.),
            "y ends are inclusive"
        );
        assert!(!z.contains(1433.99, 300.), "just inside the screen");
        assert!(!z.contains(1439., -0.01) && !z.contains(1439., 600.01));
    }

    #[test]
    fn the_left_edge_zone_ends_at_the_screen_edge() {
        let dock = Rect::new(0., 100., 44., 400.);
        let strip = super::super::autohide::tucked_frame(dock, Edge::Left, 1.);
        let z = EdgeZone::from_display(strip, Rect::new(0., 0., 1440., 900.), 900.);
        assert_eq!((z.x0, z.x1), (0., 6.));
        assert!(z.contains(0., 500.) && z.contains(5.99, 500.) && !z.contains(6., 500.));
        assert!(
            !z.contains(-0.5, 500.),
            "never spills onto a display on the left"
        );
        assert_eq!((z.y0, z.y1), (400., 800.));
    }

    #[test]
    fn a_secondary_display_is_offset_by_its_global_origin_and_the_primary_height() {
        // A 1920 x 1080 display above-right of a 900 pt primary: its global
        // top-left origin is (1440, -1080), so AppKit y runs 900 + 1080 - ...
        let display = Rect::new(1440., -1080., 1920., 1080.);
        let strip = Rect::new(1914., 200., 6., 300.);
        let z = EdgeZone::from_display(strip, display, 900.);
        assert_eq!((z.x0, z.x1), (3354., 3360.));
        // Global top-left y = -880..-580, AppKit y = 900 + 580 .. 900 + 880.
        assert_eq!((z.y0, z.y1), (1480., 1780.));
    }

    #[test]
    fn moves_outside_the_zone_produce_no_transition() {
        let mut watch = EdgeWatch::new(zone(), 700., 400.);
        for i in 0..10_000 {
            let x = f64::from(i % 1400);
            assert_eq!(watch.moved(x, f64::from(i % 900)), None, "{x}");
        }
    }

    #[test]
    fn only_crossing_the_border_transitions() {
        let mut watch = EdgeWatch::new(zone(), 700., 400.);
        assert_eq!(watch.moved(1436., 300.), Some(Transition::Entered));
        assert_eq!(watch.moved(1437., 301.), None, "still inside");
        assert_eq!(watch.moved(1439.5, 300.), None);
        assert_eq!(watch.moved(1000., 300.), Some(Transition::Left));
        assert_eq!(watch.moved(900., 300.), None);
    }

    #[test]
    fn a_pointer_already_in_the_zone_is_not_an_entry() {
        let mut watch = EdgeWatch::new(zone(), 1437., 300.);
        assert_eq!(watch.moved(1438., 300.), None);
        assert_eq!(watch.moved(10., 300.), Some(Transition::Left));
        assert_eq!(watch.moved(1437., 300.), Some(Transition::Entered));
    }

    #[test]
    fn the_sensor_notifies_only_on_a_transition() {
        let count = Rc::new(Cell::new(0));
        let seen = count.clone();
        let sensor = EdgeSensor::new(
            EdgeWatch::new(zone(), 700., 400.),
            Rc::new(move |_| seen.set(seen.get() + 1)),
        );
        for i in 0..5_000 {
            sensor.feed(f64::from(i % 1400), f64::from(i % 900));
        }
        assert_eq!(count.get(), 0, "outside moves never call out");
        sensor.feed(1437., 300.);
        sensor.feed(1438., 300.);
        assert_eq!(count.get(), 1);
        sensor.feed(500., 300.);
        assert_eq!(count.get(), 2);
    }

    #[test]
    fn the_dwell_needs_200_ms_inside_and_leaving_cancels_it() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut dwell = Dwell::default();
        assert!(!dwell.ready(at(10_000)), "no entry, no dwell");
        dwell.apply(Transition::Entered, at(0));
        assert!(!dwell.ready(at(199)));
        assert!(dwell.ready(at(200)));
        dwell.apply(Transition::Left, at(150));
        assert!(!dwell.ready(at(10_000)), "leaving cancels");
        // Re-entering starts over from the new entry.
        dwell.apply(Transition::Entered, at(1_000));
        assert!(!dwell.ready(at(1_199)));
        assert!(dwell.ready(at(1_200)));
        dwell.reset();
        assert!(!dwell.ready(at(5_000)));
    }
}
