//! The tucked look of the dock (spec 9): the layer that slides the seat column
//! toward its edge (it only slides, it does not fade), the straight edge strip,
//! and the hover hook that brings the dock back. Used by `DockView` through one
//! `wrap` call.
use super::autohide::{STRIP_WIDTH, content_offset, hidden_content_offset};
use super::placement::{DOCK_W, Edge, FLARE, HANDLE_ZONE};
use gpui::{
    AnyElement, App, Hsla, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, div, hsla, px,
};
use std::rc::Rc;

/// Told when the pointer enters or leaves the dock window.
pub(crate) type HoverSink = Rc<dyn Fn(bool, &mut App)>;

/// How thick the straight strip is, measured from the screen edge.
const STRIP_THICKNESS: f32 = STRIP_WIDTH * 0.7;
/// Below this the seats are not drawn at all.
const SEATS_GONE_AT: f32 = 0.99;

/// What the controller tells the view about the tuck.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TuckPose {
    /// Auto-hide is on: the layer and the hover hook exist.
    pub enabled: bool,
    /// 0 shown, 1 tucked.
    pub progress: f32,
    pub edge: Edge,
    /// The full dock width, which the column keeps while the window shrinks.
    pub dock_w: f32,
    /// Draw the edge strip while tucked. Off when the dock slides straight off
    /// the screen edge and its window is ordered out, so no strip frame shows.
    pub strip: bool,
}

impl Default for TuckPose {
    fn default() -> Self {
        Self {
            enabled: false,
            progress: 0.,
            edge: Edge::Right,
            dock_w: 0.,
            strip: true,
        }
    }
}

#[derive(Default)]
pub(crate) struct TuckLayer {
    pose: TuckPose,
    sink: Option<HoverSink>,
}

fn strip_color(alpha: f32) -> Hsla {
    let mut color = super::look::dock_fill();
    color.a = alpha.clamp(0., 1.);
    color
}

/// The hairline along the strip's inner side. The strip has the dock's opaque
/// fill, which on a dark theme over a dark wallpaper (or a light one over a
/// light wallpaper) nearly vanishes, and it is the only way to bring the dock
/// back. The line contrasts with the fill: light on a dark fill, dark on a
/// light one, and fades in with the tuck like the fill does.
pub(crate) fn strip_edge_color(fill: Hsla, alpha: f32) -> Hsla {
    let (lightness, line_alpha) = if fill.l >= 0.5 { (0., 0.45) } else { (1., 0.5) };
    hsla(0., 0., lightness, line_alpha * alpha.clamp(0., 1.))
}

/// How wide the hairline is, in px.
const STRIP_EDGE_PX: f32 = 1.;

/// Where the strip starts, from the top of the window: at the band's top end,
/// below the flare zone, like the band it stands for. `dock_w` is the full dock
/// width, `DOCK_W` at 100 percent, so it also gives the scale.
pub(crate) fn strip_top(dock_w: f32) -> f32 {
    if dock_w <= 0. {
        return 0.;
    }
    FLARE * dock_w / DOCK_W
}

/// How far the strip stops above the bottom of the window: the handle zone
/// below the band's bottom end.
pub(crate) fn strip_bottom(dock_w: f32) -> f32 {
    if dock_w <= 0. {
        return 0.;
    }
    HANDLE_ZONE * dock_w / DOCK_W
}

impl TuckLayer {
    pub(crate) fn set_sink(&mut self, sink: HoverSink) {
        self.sink = Some(sink);
    }

    /// Returns whether the pose changed, so the caller notifies only then.
    pub(crate) fn set_pose(&mut self, pose: TuckPose) -> bool {
        if self.pose == pose {
            return false;
        }
        self.pose = pose;
        true
    }

    /// Wraps the seat column. With auto-hide off the column is returned as it
    /// is, so the dock draws exactly as before.
    pub(crate) fn wrap(&self, column: AnyElement, _: &mut Window, _: &mut App) -> AnyElement {
        let pose = self.pose;
        if !pose.enabled {
            return column;
        }
        let progress = pose.progress.clamp(0., 1.);
        let mut root = div()
            .id("dock-root")
            .relative()
            .size_full()
            .overflow_hidden();
        if progress < SEATS_GONE_AT {
            root = root.child(
                div()
                    .absolute()
                    .top(px(0.))
                    .left(px(if pose.strip {
                        content_offset(pose.dock_w, pose.edge, progress)
                    } else {
                        hidden_content_offset(pose.dock_w, pose.edge, progress)
                    }))
                    .w(px(pose.dock_w))
                    .h_full()
                    .child(column),
            );
        }
        if progress > 0. && pose.strip {
            let mut strip = div()
                .debug_selector(|| "dock-strip".into())
                .absolute()
                .top(px(strip_top(pose.dock_w)))
                .bottom(px(strip_bottom(pose.dock_w)))
                .w(px(STRIP_THICKNESS))
                .bg(strip_color(progress))
                .border_color(strip_edge_color(super::look::dock_fill(), progress));
            strip = match pose.edge {
                Edge::Left => strip.left(px(0.)).border_r(px(STRIP_EDGE_PX)),
                Edge::Right => strip.right(px(0.)).border_l(px(STRIP_EDGE_PX)),
            };
            root = root.child(strip);
        }
        if let Some(sink) = self.sink.clone() {
            root = root.on_hover(move |hovering, _, cx| sink(*hovering, cx));
        }
        root.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_dock::hover_card::HoverEvent;
    use crate::agent_dock::model::{DockPresentation, SeatId, SeatInput, build_presentation};
    use crate::agent_dock::status::SeatFlags;
    use crate::agent_dock::view::{ActionSink, DockAction, DockView};
    use gpui::{Modifiers, MouseExitEvent, TestAppContext, point};
    use std::cell::RefCell;

    #[test]
    fn the_strip_hairline_contrasts_with_the_fill_on_light_and_dark() {
        let dark = hsla(0.6, 0.1, 0.1, 1.);
        let light = hsla(0.6, 0.1, 0.95, 1.);
        let on_dark = strip_edge_color(dark, 1.);
        let on_light = strip_edge_color(light, 1.);
        // Light line on a dark fill, dark line on a light one, visibly opaque.
        assert!(on_dark.l > 0.9 && on_dark.a >= 0.4, "{on_dark:?}");
        assert!(on_light.l < 0.1 && on_light.a >= 0.4, "{on_light:?}");
        assert!((on_dark.l - dark.l).abs() > 0.5);
        assert!((on_light.l - light.l).abs() > 0.5);
        // It fades in with the tuck and is gone when there is none.
        assert_eq!(strip_edge_color(dark, 0.).a, 0.);
        assert!(strip_edge_color(dark, 0.5).a < on_dark.a);
        assert_eq!(strip_edge_color(dark, 7.), on_dark);
    }

    #[test]
    fn the_strip_has_the_shape_fill_and_spans_the_band_between_the_flare_and_handle_zones() {
        let fill = super::super::look::dock_fill();
        let c = strip_color(1.);
        assert_eq!((c.h, c.s, c.l, c.a), (fill.h, fill.s, fill.l, 1.));
        assert_eq!(strip_color(0.5).a, 0.5);
        assert_eq!(strip_top(DOCK_W), FLARE);
        assert!((strip_top(DOCK_W * 1.4) - FLARE * 1.4).abs() < 1e-3);
        assert_eq!(strip_top(0.), 0.);
        assert_eq!(strip_bottom(DOCK_W), HANDLE_ZONE);
        assert!((strip_bottom(DOCK_W * 1.4) - HANDLE_ZONE * 1.4).abs() < 1e-3);
        assert_eq!(strip_bottom(0.), 0.);
    }

    fn presentation() -> DockPresentation {
        let input = SeatInput {
            id: SeatId::Mono("a".into()),
            name: "a".into(),
            mascot: "cat".into(),
            color: "#6f84a3".into(),
            flags: SeatFlags::default(),
            hidden: false,
            open: false,
        };
        build_presentation(true, &[input], None)
    }

    fn view(
        pose: TuckPose,
        cx: &mut TestAppContext,
    ) -> (Rc<RefCell<Vec<bool>>>, gpui::VisualTestContext) {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = seen.clone();
        let hover: HoverSink = Rc::new(move |hovering, _| log.borrow_mut().push(hovering));
        let sink: ActionSink = Rc::new(|_, _| {});
        let (_view, cx) = cx.add_window_view(|_, _| {
            let mut view = DockView::new(sink, presentation(), 1.).with_autohide(hover);
            view.set_tuck(pose);
            view
        });
        (seen, cx.clone())
    }

    fn tucked() -> TuckPose {
        TuckPose {
            enabled: true,
            progress: 1.,
            edge: Edge::Right,
            dock_w: DOCK_W,
            strip: true,
        }
    }

    #[gpui::test]
    fn hovering_the_tucked_strip_reports_a_hover_and_leaving_reports_it_gone(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let (seen, mut cx) = view(tucked(), cx);
        assert!(cx.debug_bounds("dock-strip").is_some());
        assert!(cx.debug_bounds("dock-seat-a").is_none(), "tucked: no seats");
        let strip = cx.debug_bounds("dock-strip").unwrap();
        cx.simulate_mouse_move(strip.center(), None, Modifiers::default());
        assert_eq!(*seen.borrow(), vec![true]);
        cx.simulate_mouse_move(point(px(-50.), px(-50.)), None, Modifiers::default());
        assert_eq!(*seen.borrow(), vec![true, false]);
    }

    #[gpui::test]
    fn without_the_strip_pose_no_strip_bar_is_drawn_at_any_progress(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        for progress in [0.4, 1.] {
            let pose = TuckPose {
                progress,
                strip: false,
                ..tucked()
            };
            let (_, mut cx) = view(pose, cx);
            assert!(cx.debug_bounds("dock-strip").is_none(), "{progress}");
        }
        let (_, mut cx) = view(tucked(), cx);
        assert!(cx.debug_bounds("dock-strip").is_some(), "strip on: drawn");
    }

    #[gpui::test]
    fn without_a_strip_the_column_is_outside_the_shrunken_window_at_0_9(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let progress = 0.9;
        for edge in [Edge::Left, Edge::Right] {
            let pose = TuckPose {
                edge,
                progress,
                strip: false,
                ..tucked()
            };
            let (_, mut cx) = view(pose, cx);
            let shape = cx.debug_bounds("dock-shape").unwrap();
            // The dock window at this progress is `dock_w - travel * p` wide;
            // the test window is wider, so compare with that width.
            let window_w = DOCK_W - crate::agent_dock::autohide::tuck_travel(DOCK_W) * progress;
            match edge {
                Edge::Left => assert!(shape.right().as_f32() <= 0., "{shape:?}"),
                Edge::Right => assert!(shape.origin.x.as_f32() >= window_w, "{shape:?} {window_w}"),
            }
        }
    }

    #[gpui::test]
    fn a_shown_dock_has_its_seats_and_no_strip(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let shown = TuckPose {
            progress: 0.,
            ..tucked()
        };
        let (seen, mut cx) = view(shown, cx);
        assert!(cx.debug_bounds("dock-seat-a").is_some());
        assert!(cx.debug_bounds("dock-strip").is_none());
        // The hover hook is on while shown, to tuck again after leaving.
        cx.simulate_mouse_move(point(px(10.), px(10.)), None, Modifiers::default());
        assert_eq!(*seen.borrow(), vec![true]);
    }

    #[gpui::test]
    fn with_auto_hide_off_the_view_has_no_layer_and_reports_no_hover(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let off = TuckPose {
            enabled: false,
            progress: 0.,
            ..tucked()
        };
        let (seen, mut cx) = view(off, cx);
        assert!(cx.debug_bounds("dock-seat-a").is_some());
        assert!(cx.debug_bounds("dock-strip").is_none());
        cx.simulate_mouse_move(point(px(10.), px(10.)), None, Modifiers::default());
        assert!(seen.borrow().is_empty());
    }

    #[gpui::test]
    fn the_tucked_column_slides_and_the_strip_is_a_straight_bar(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let left = |progress: f32| TuckPose {
            edge: Edge::Left,
            progress,
            ..tucked()
        };
        let (_, mut shown) = view(left(0.), cx);
        let x0 = shown.debug_bounds("dock-seat-a").unwrap().origin.x.as_f32();
        let (_, mut half) = view(left(0.5), cx);
        let x1 = half.debug_bounds("dock-seat-a").unwrap().origin.x.as_f32();
        let want = content_offset(DOCK_W, Edge::Left, 0.5);
        assert_eq!(want, -DOCK_W * 0.5);
        assert!((x1 - x0 - want).abs() < 0.5, "{x0} {x1} {want}");
        // The strip hugs the screen edge of the window and spans its height
        // below the handle zone.
        let (_, mut cx) = view(left(1.), cx);
        let strip = cx.debug_bounds("dock-strip").unwrap();
        assert_eq!(strip.origin.x.as_f32(), 0.);
        // Layout rounds to whole pixels.
        assert!((strip.size.width.as_f32() - STRIP_THICKNESS).abs() <= 0.5);
        let window_h = cx.update(|window, _| window.viewport_size().height.as_f32());
        let (top, bottom) = (strip_top(DOCK_W), strip_bottom(DOCK_W));
        assert!((strip.origin.y.as_f32() - top).abs() <= 0.5);
        assert!((strip.size.height.as_f32() - (window_h - top - bottom)).abs() <= 0.5);
    }

    #[gpui::test]
    fn a_pointer_that_left_the_window_does_not_hover_again_on_later_frames(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| cx.set_reduce_motion(true));
        let actions = Rc::new(RefCell::new(Vec::new()));
        let log = actions.clone();
        let sink: ActionSink = Rc::new(move |action, _| log.borrow_mut().push(action));
        let hovers = Rc::new(RefCell::new(Vec::new()));
        let log = hovers.clone();
        let hover: HoverSink = Rc::new(move |hovering, _| log.borrow_mut().push(hovering));
        let shown = TuckPose {
            progress: 0.,
            ..tucked()
        };
        let (view, cx) = cx.add_window_view(|_, _| {
            let mut view = DockView::new(sink, presentation(), 1.).with_autohide(hover);
            view.set_tuck(shown);
            view
        });
        let on_seat = cx.debug_bounds("dock-seat-a").unwrap().center();
        cx.simulate_mouse_move(on_seat, None, Modifiers::default());
        assert_eq!(hovers.borrow().last(), Some(&true));
        assert!(
            actions
                .borrow()
                .contains(&DockAction::Hover(HoverEvent::Enter("a".into())))
        );
        cx.simulate_event(MouseExitEvent {
            position: point(px(-50.), px(-50.)),
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        assert_eq!(hovers.borrow().last(), Some(&false));
        let enters = |actions: &RefCell<Vec<DockAction>>| {
            actions
                .borrow()
                .iter()
                .filter(|a| matches!(a, DockAction::Hover(HoverEvent::Enter(_))))
                .count()
        };
        let before = (enters(&actions), hovers.borrow().len());
        // Later frames must not hit-test the old in-window position again.
        for _ in 0..3 {
            view.update(cx, |_, cx| cx.notify());
            cx.run_until_parked();
        }
        assert_eq!((enters(&actions), hovers.borrow().len()), before);
        assert_eq!(hovers.borrow().last(), Some(&false));
    }

    #[test]
    fn setting_the_same_pose_changes_nothing() {
        let mut layer = TuckLayer::default();
        assert!(!layer.set_pose(TuckPose::default()));
        assert!(layer.set_pose(tucked()));
        assert!(!layer.set_pose(tucked()));
    }
}
