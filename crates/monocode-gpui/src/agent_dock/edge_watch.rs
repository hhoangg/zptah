//! The hidden edge (spec 9): when the dock is tucked on macOS its window is
//! ordered out, so nothing shows at the screen edge. The dock comes back when
//! the pointer rests in the edge zone, the rect the strip used to occupy.
//!
//! Everything here is pure and platform independent: the zone, the transition
//! detector the mouse tap feeds, and the dwell. Only the monitor itself
//! (`platform/macos.rs`) is macOS-only, so Linux and Windows test this too.
use super::placement::Rect;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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

    /// The same zone for a source that reports global top-left coordinates
    /// (y down, origin at the primary display's top-left, what `CGDisplayBounds`
    /// and a Quartz event tap use), so no y flip is needed. `display` and `zone`
    /// are as in `from_display`. The edges keep the semantics of `contains`.
    pub(crate) fn from_display_top_left(zone: Rect, display: Rect) -> Self {
        let left = f64::from(display.x) + f64::from(zone.x);
        let top = f64::from(display.y) + f64::from(zone.y);
        Self {
            x0: left,
            x1: left + f64::from(zone.w),
            y0: top,
            y1: top + f64::from(zone.h),
        }
    }

    /// Inclusive at the start of x and at both ends of y, exclusive at the end
    /// of x: for a right-edge dock that end is the first column of a display
    /// flush to the right, which is not ours.
    pub(crate) fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y <= self.y1
    }
}

/// Tells when the pointer enters or leaves the zone, from any thread and with
/// no lock. A move that changes nothing returns `None`, so a mouse callback does
/// no more than a few atomic loads and a compare.
///
/// The zone is four `f64` stored as bits behind a seqlock: a reader retries
/// while a write is in progress or finished under it, so it never sees a zone
/// made of two writes. All operations are `SeqCst`, which keeps the reasoning
/// simple; the cost is irrelevant next to a mouse event.
#[derive(Debug)]
pub(crate) struct AtomicEdgeWatch {
    /// Even: stable. Odd: a `set_zone` is writing.
    version: AtomicU64,
    x0: AtomicU64,
    y0: AtomicU64,
    x1: AtomicU64,
    y1: AtomicU64,
    inside: AtomicBool,
}

impl AtomicEdgeWatch {
    /// Starts from where the pointer is now, so a pointer that already rests in
    /// the zone is not an entry.
    pub(crate) fn new(zone: EdgeZone, x: f64, y: f64) -> Self {
        Self {
            version: AtomicU64::new(0),
            x0: AtomicU64::new(zone.x0.to_bits()),
            y0: AtomicU64::new(zone.y0.to_bits()),
            x1: AtomicU64::new(zone.x1.to_bits()),
            y1: AtomicU64::new(zone.y1.to_bits()),
            inside: AtomicBool::new(zone.contains(x, y)),
        }
    }

    /// Replaces the zone and re-derives the inside state from the pointer at
    /// `x`, `y`, without reporting a transition. Any thread may call it, also
    /// while another thread calls `moved`. A concurrent `moved` may still see
    /// the old inside state and report one spurious `Left`/`Entered` pair, which
    /// corrects itself on the next move. Production does not rely on this: it
    /// rebuilds the watch when the zone changes.
    pub(crate) fn set_zone(&self, zone: EdgeZone, x: f64, y: f64) {
        // Take the write side: even to odd. A second writer waits its turn.
        let mut version = self.version.load(Ordering::SeqCst);
        loop {
            if version % 2 == 1 {
                std::hint::spin_loop();
                version = self.version.load(Ordering::SeqCst);
                continue;
            }
            match self.version.compare_exchange(
                version,
                version + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => break,
                Err(current) => version = current,
            }
        }
        self.x0.store(zone.x0.to_bits(), Ordering::SeqCst);
        self.y0.store(zone.y0.to_bits(), Ordering::SeqCst);
        self.x1.store(zone.x1.to_bits(), Ordering::SeqCst);
        self.y1.store(zone.y1.to_bits(), Ordering::SeqCst);
        self.inside.store(zone.contains(x, y), Ordering::SeqCst);
        self.version.store(version + 2, Ordering::SeqCst);
    }

    fn zone(&self) -> EdgeZone {
        loop {
            let before = self.version.load(Ordering::SeqCst);
            if before % 2 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let zone = EdgeZone {
                x0: f64::from_bits(self.x0.load(Ordering::SeqCst)),
                y0: f64::from_bits(self.y0.load(Ordering::SeqCst)),
                x1: f64::from_bits(self.x1.load(Ordering::SeqCst)),
                y1: f64::from_bits(self.y1.load(Ordering::SeqCst)),
            };
            if self.version.load(Ordering::SeqCst) == before {
                return zone;
            }
        }
    }

    /// The pointer is at `x`, `y` (the zone's coordinate space). Returns the
    /// crossing, if any. Each crossing is reported once even when several
    /// threads call this: the swap hands it to exactly one of them.
    pub(crate) fn moved(&self, x: f64, y: f64) -> Option<Transition> {
        let inside = self.zone().contains(x, y);
        if self.inside.swap(inside, Ordering::SeqCst) == inside {
            return None;
        }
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
    watch: AtomicEdgeWatch,
    notify: Arc<dyn Fn(Transition) + Send + Sync>,
}

impl EdgeSensor {
    pub(crate) fn new(
        watch: AtomicEdgeWatch,
        notify: Arc<dyn Fn(Transition) + Send + Sync>,
    ) -> Self {
        Self { watch, notify }
    }

    pub(crate) fn feed(&self, x: f64, y: f64) {
        if let Some(transition) = self.watch.moved(x, y) {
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
    use std::sync::atomic::AtomicUsize;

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
        let watch = AtomicEdgeWatch::new(zone(), 700., 400.);
        for i in 0..10_000 {
            let x = f64::from(i % 1400);
            assert_eq!(watch.moved(x, f64::from(i % 900)), None, "{x}");
        }
    }

    #[test]
    fn only_crossing_the_border_transitions() {
        let watch = AtomicEdgeWatch::new(zone(), 700., 400.);
        assert_eq!(watch.moved(1436., 300.), Some(Transition::Entered));
        assert_eq!(watch.moved(1437., 301.), None, "still inside");
        assert_eq!(watch.moved(1439.5, 300.), None);
        assert_eq!(watch.moved(1000., 300.), Some(Transition::Left));
        assert_eq!(watch.moved(900., 300.), None);
    }

    #[test]
    fn a_pointer_already_in_the_zone_is_not_an_entry() {
        let watch = AtomicEdgeWatch::new(zone(), 1437., 300.);
        assert_eq!(watch.moved(1438., 300.), None);
        assert_eq!(watch.moved(10., 300.), Some(Transition::Left));
        assert_eq!(watch.moved(1437., 300.), Some(Transition::Entered));
    }

    #[test]
    fn the_sensor_notifies_only_on_a_transition() {
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let sensor = EdgeSensor::new(
            AtomicEdgeWatch::new(zone(), 700., 400.),
            Arc::new(move |_| {
                seen.fetch_add(1, Ordering::SeqCst);
            }),
        );
        for i in 0..5_000 {
            sensor.feed(f64::from(i % 1400), f64::from(i % 900));
        }
        assert_eq!(
            count.load(Ordering::SeqCst),
            0,
            "outside moves never call out"
        );
        sensor.feed(1437., 300.);
        sensor.feed(1438., 300.);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        sensor.feed(500., 300.);
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    /// The same strip as `zone`, in global top-left coordinates (y down).
    fn top_left_zone() -> EdgeZone {
        let dock = Rect::new(1396., 300., 44., 600.);
        let strip = super::super::autohide::tucked_frame(dock, Edge::Right, 1.);
        EdgeZone::from_display_top_left(strip, Rect::new(0., 0., 1440., 900.))
    }

    #[test]
    fn the_top_left_zone_is_the_strip_without_a_y_flip() {
        let z = top_left_zone();
        assert_eq!((z.x0, z.x1), (1434., 1440.));
        assert_eq!((z.y0, z.y1), (300., 900.));
    }

    #[test]
    fn the_top_left_zone_has_the_same_edge_semantics() {
        let z = top_left_zone();
        assert!(z.contains(1434., 600.), "inner border");
        assert!(z.contains(1439.99, 600.), "the last column of the display");
        assert!(!z.contains(1440., 600.), "x end is exclusive");
        assert!(!z.contains(1433.99, 600.));
        assert!(
            z.contains(1439., 300.) && z.contains(1439., 900.),
            "y ends are inclusive"
        );
        assert!(!z.contains(1439., 299.99) && !z.contains(1439., 900.01));
    }

    #[test]
    fn a_secondary_display_top_left_zone_is_offset_by_its_global_origin() {
        let display = Rect::new(1440., -1080., 1920., 1080.);
        let strip = Rect::new(1914., 200., 6., 300.);
        let z = EdgeZone::from_display_top_left(strip, display);
        assert_eq!((z.x0, z.x1), (3354., 3360.));
        assert_eq!((z.y0, z.y1), (-880., -580.));
    }

    #[test]
    fn the_atomic_watch_ignores_many_moves_outside_the_zone() {
        let watch = AtomicEdgeWatch::new(zone(), 700., 400.);
        let calls = AtomicUsize::new(0);
        for i in 0..10_000 {
            let x = f64::from(i % 1400);
            if watch.moved(x, f64::from(i % 900)).is_some() {
                calls.fetch_add(1, Ordering::SeqCst);
            }
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn set_zone_moves_the_zone_and_rederives_inside_without_a_transition() {
        let watch = AtomicEdgeWatch::new(zone(), 700., 400.);
        // The display moved: the strip is now 100 pt to the left.
        let moved_zone = EdgeZone {
            x0: 1334.,
            x1: 1340.,
            ..zone()
        };
        watch.set_zone(moved_zone, 700., 400.);
        assert_eq!(watch.moved(1437., 300.), None, "the old zone is dead");
        assert_eq!(watch.moved(1337., 300.), Some(Transition::Entered));
        assert_eq!(watch.moved(1000., 300.), Some(Transition::Left));
        // A pointer already inside the new zone at the update is not an entry.
        watch.set_zone(zone(), 1437., 300.);
        assert_eq!(watch.moved(1438., 300.), None);
        assert_eq!(watch.moved(10., 300.), Some(Transition::Left));
    }

    #[test]
    fn the_atomic_watch_reports_transitions_from_another_thread() {
        let watch = Arc::new(AtomicEdgeWatch::new(zone(), 700., 400.));
        let worker = watch.clone();
        let seen = std::thread::spawn(move || {
            [(1437., 300.), (1438., 300.), (700., 300.), (700., 301.)]
                .map(|(x, y)| worker.moved(x, y))
        })
        .join()
        .expect("the worker does not panic");
        assert_eq!(
            seen,
            [
                Some(Transition::Entered),
                None,
                Some(Transition::Left),
                None
            ]
        );
        // The state the thread left is visible here.
        assert_eq!(watch.moved(1437., 300.), Some(Transition::Entered));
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
