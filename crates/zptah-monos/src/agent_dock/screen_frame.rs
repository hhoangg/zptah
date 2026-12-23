//! Where a window of the dock goes in AppKit's global space. Every rect the
//! dock, the ghost and the panel use is relative to the top-left of its display
//! (GPUI's convention); AppKit wants a global frame whose origin is the
//! bottom-left of the primary display with y up. The conversion needs the frame
//! of the display the rect is relative to, and that must be the dock's display,
//! never "the screen the window happens to be on": a panel made on the main
//! display and reused for a dock on another one would otherwise land on the
//! main display forever. This module is pure (no AppKit types, points only), so
//! it is tested on every platform. Frames are in points, so the scale factor of
//! a display never enters the math.

/// A rect in AppKit's global space, in points: origin at the bottom-left of the
/// primary display, y up.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlobalRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl GlobalRect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
}

/// One connected screen: its display id (the `CGDirectDisplayID`) and its frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenEntry {
    pub display: u64,
    pub frame: GlobalRect,
}

/// The frame of the screen a display-relative rect is relative to: the screen of
/// `target` when it is connected, else the screen the window is on now
/// (`current`), else the main screen (`main`). `None` when none is known.
pub fn pick_screen(
    target: Option<u64>,
    screens: &[ScreenEntry],
    current: Option<GlobalRect>,
    main: Option<GlobalRect>,
) -> Option<GlobalRect> {
    target
        .and_then(|id| screens.iter().find(|s| s.display == id))
        .map(|s| s.frame)
        .or(current)
        .or(main)
}

/// The global frame of `rect`, a top-left rect relative to `screen`.
pub fn global_frame(screen: GlobalRect, rect: GlobalRect) -> GlobalRect {
    GlobalRect {
        x: screen.x + rect.x,
        y: screen.y + screen.h - rect.y - rect.h,
        w: rect.w,
        h: rect.h,
    }
}

/// The global bottom-left origin of a window of height `height` whose top-left
/// is at `(x, y)` relative to `screen`: what `setFrameOrigin:` wants.
pub fn global_origin(screen: GlobalRect, x: f64, y: f64, height: f64) -> (f64, f64) {
    (screen.x + x, screen.y + screen.h - y - height)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::placement::{self, Edge, Rect};

    const MAIN: GlobalRect = GlobalRect {
        x: 0.,
        y: 0.,
        w: 1440.,
        h: 900.,
    };

    fn entry(display: u64, x: f64, y: f64, w: f64, h: f64) -> ScreenEntry {
        ScreenEntry {
            display,
            frame: GlobalRect::new(x, y, w, h),
        }
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> GlobalRect {
        GlobalRect::new(x, y, w, h)
    }

    #[test]
    fn the_main_display_flips_y_against_its_height() {
        let frame = global_frame(MAIN, rect(100., 50., 300., 200.));
        assert_eq!(frame, rect(100., 650., 300., 200.));
    }

    #[test]
    fn a_display_to_the_left_has_negative_x() {
        let left = GlobalRect::new(-1920., 0., 1920., 1080.);
        let frame = global_frame(left, rect(10., 20., 100., 100.));
        assert_eq!(frame, rect(-1910., 960., 100., 100.));
        assert!(frame.x + frame.w <= 0.);
    }

    #[test]
    fn a_display_to_the_right_starts_past_the_main_one() {
        let right = GlobalRect::new(1440., -180., 1920., 1080.);
        let frame = global_frame(right, rect(1820., 0., 100., 100.));
        assert_eq!(frame, rect(3260., 800., 100., 100.));
    }

    #[test]
    fn a_display_above_has_positive_y_and_one_below_negative() {
        let above = GlobalRect::new(0., 900., 1440., 900.);
        assert_eq!(
            global_frame(above, rect(0., 0., 50., 50.)),
            rect(0., 1750., 50., 50.)
        );
        let below = GlobalRect::new(0., -1080., 1920., 1080.);
        // The top-left of the display is its top edge, at y = 0 in AppKit.
        assert_eq!(
            global_frame(below, rect(0., 0., 50., 50.)),
            rect(0., -50., 50., 50.)
        );
    }

    #[test]
    fn the_scale_factor_never_enters_the_math() {
        // A 1x external display next to a 2x built-in one: both frames are in
        // points, so the same relative rect lands the same distance from its
        // own display's corner.
        let retina = global_frame(MAIN, rect(20., 30., 100., 100.));
        let plain = global_frame(
            GlobalRect::new(1440., 0., 1440., 900.),
            rect(20., 30., 100., 100.),
        );
        assert_eq!(plain.x - retina.x, 1440.);
        assert_eq!(plain.y, retina.y);
    }

    #[test]
    fn the_origin_form_agrees_with_the_frame_form() {
        let screen = GlobalRect::new(-1920., -120., 1920., 1080.);
        let frame = global_frame(screen, rect(40., 70., 370., 560.));
        let (x, y) = global_origin(screen, 40., 70., 560.);
        assert_eq!((x, y), (frame.x, frame.y));
    }

    #[test]
    fn the_target_display_wins_over_the_screen_the_window_is_on() {
        let screens = [
            entry(1, 0., 0., 1440., 900.),
            entry(2, -1920., 0., 1920., 1080.),
        ];
        let picked = pick_screen(Some(2), &screens, Some(MAIN), Some(MAIN));
        assert_eq!(picked, Some(screens[1].frame));
    }

    #[test]
    fn an_unplugged_target_falls_back_to_the_current_then_the_main_screen() {
        let screens = [entry(1, 0., 0., 1440., 900.)];
        let current = GlobalRect::new(5., 5., 5., 5.);
        assert_eq!(
            pick_screen(Some(9), &screens, Some(current), Some(MAIN)),
            Some(current)
        );
        assert_eq!(pick_screen(Some(9), &screens, None, Some(MAIN)), Some(MAIN));
        assert_eq!(pick_screen(None, &screens, None, Some(MAIN)), Some(MAIN));
        assert_eq!(pick_screen(Some(9), &screens, None, None), None);
    }

    #[test]
    fn a_panel_next_to_a_dock_on_a_secondary_display_stays_on_that_display() {
        // A secondary display to the left of the main one, with a menu bar
        // (and a notch) inset at its top: the visible bounds start 38 pt down.
        let secondary = GlobalRect::new(-1920., -100., 1920., 1080.);
        let work = Rect::new(0., 38., 1920., 1042.);
        let dock = Rect::new(1920. - placement::DOCK_W, 400., placement::DOCK_W, 500.);
        let seat = Rect::new(dock.x, 600., placement::SLOT, placement::SLOT);
        let panel = placement::panel_rect(work, (seat.y, seat.bottom()), seat, Edge::Right);
        assert!(work.contains_rect(&panel), "{panel:?} outside {work:?}");
        let frame = global_frame(
            secondary,
            rect(
                f64::from(panel.x),
                f64::from(panel.y),
                f64::from(panel.w),
                f64::from(panel.h),
            ),
        );
        // Inside the secondary display's global frame, below its menu bar.
        assert!(frame.x >= secondary.x);
        assert!(frame.x + frame.w <= secondary.x + secondary.w);
        assert!(frame.y >= secondary.y);
        assert!(frame.y + frame.h <= secondary.y + secondary.h - 38.);
        // And nowhere near the main display.
        assert!(frame.x + frame.w <= 0.);
    }
}
