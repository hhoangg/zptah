//! Hide while another app is full screen (spec 10.5, D8). Pure decisions: the
//! platform layer lists the on-screen windows, and these functions decide whether
//! one of them covers the dock's display and whether the dock should hide.
use super::placement::Rect;

/// How far a window edge may be from the display edge and still cover it.
const TOLERANCE: f32 = 1.;

/// One on-screen window as the window server lists it: geometry, layer and
/// owner only. No title, so no Screen Recording permission is needed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScreenWindow {
    pub layer: i32,
    pub pid: i32,
    /// In global coordinates with the origin at the top-left of the primary
    /// display, like the display bounds.
    pub rect: Rect,
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= TOLERANCE
}

/// Whether a normal-layer window of another process covers the whole display.
/// The app's own windows never count: zptah in full screen does not hide its
/// own dock.
pub(crate) fn covers_display(windows: &[ScreenWindow], display: Rect, own_pid: i32) -> bool {
    windows.iter().any(|w| {
        w.layer == 0
            && w.pid != own_pid
            && near(w.rect.x, display.x)
            && near(w.rect.y, display.y)
            && near(w.rect.w, display.w)
            && near(w.rect.h, display.h)
    })
}

/// Whether the dock hides. An unknown detection never hides: a dock that
/// vanishes on a failed call is worse than one that stays over a full screen.
pub(crate) fn should_hide(setting: bool, detection: Option<bool>) -> bool {
    setting && detection == Some(true)
}

/// The new hidden state when it differs from `hidden`, else `None` (nothing to
/// apply). Turning the setting off yields `Some(false)` while hidden, so the
/// dock returns.
pub(crate) fn transition(setting: bool, detection: Option<bool>, hidden: bool) -> Option<bool> {
    let wanted = should_hide(setting, detection);
    (wanted != hidden).then_some(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DISPLAY: Rect = Rect {
        x: 0.,
        y: 0.,
        w: 1512.,
        h: 982.,
    };

    fn window(layer: i32, pid: i32, rect: Rect) -> ScreenWindow {
        ScreenWindow { layer, pid, rect }
    }

    #[test]
    fn a_layer_zero_window_of_another_app_covering_the_display_counts() {
        assert!(covers_display(&[window(0, 7, DISPLAY)], DISPLAY, 1));
    }

    #[test]
    fn a_window_within_the_tolerance_counts_and_beyond_it_does_not() {
        let close = Rect::new(0.5, -0.5, 1512.5, 981.5);
        assert!(covers_display(&[window(0, 7, close)], DISPLAY, 1));
        let off = Rect::new(0., 0., 1512., 900.);
        assert!(!covers_display(&[window(0, 7, off)], DISPLAY, 1));
    }

    #[test]
    fn the_own_app_and_other_layers_never_count() {
        assert!(!covers_display(&[window(0, 1, DISPLAY)], DISPLAY, 1));
        assert!(!covers_display(&[window(24, 7, DISPLAY)], DISPLAY, 1));
        assert!(!covers_display(&[window(-1, 7, DISPLAY)], DISPLAY, 1));
        assert!(!covers_display(&[], DISPLAY, 1));
    }

    #[test]
    fn a_window_covering_another_display_does_not_count() {
        let second = Rect::new(1512., 0., 1920., 1080.);
        assert!(!covers_display(&[window(0, 7, second)], DISPLAY, 1));
        assert!(covers_display(&[window(0, 7, second)], second, 1));
    }

    #[test]
    fn only_a_known_full_screen_hides_and_only_when_the_setting_is_on() {
        assert!(should_hide(true, Some(true)));
        assert!(!should_hide(true, Some(false)));
        assert!(!should_hide(true, None));
        assert!(!should_hide(false, Some(true)));
        assert!(!should_hide(false, None));
    }

    #[test]
    fn a_transition_is_reported_only_when_the_state_changes() {
        assert_eq!(transition(true, Some(true), false), Some(true));
        assert_eq!(transition(true, Some(true), true), None);
        assert_eq!(transition(true, Some(false), true), Some(false));
        assert_eq!(transition(true, Some(false), false), None);
        // An unknown result while hidden brings the dock back.
        assert_eq!(transition(true, None, true), Some(false));
    }

    #[test]
    fn turning_the_setting_off_restores_a_hidden_dock() {
        assert_eq!(transition(false, Some(true), true), Some(false));
        assert_eq!(transition(false, None, true), Some(false));
        assert_eq!(transition(false, Some(true), false), None);
    }
}
