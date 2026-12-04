//! The tucked look of the dock (spec 9): the layer that slides the seat column
//! toward its edge, the edge strip with its waves, and the hover hook that
//! brings the dock back. Used by `DockView` through one `wrap` call.
//!
//! The strip is a canvas. Its waves run on the shared pulse clock at a low
//! rate, only while the dock is tucked, and not at all under reduced motion,
//! where the strip is drawn flat (spec 10.2).
use super::autohide::{STRIP_WIDTH, content_offset};
use super::placement::{DOCK_W, Edge, HANDLE_ZONE};
use crate::pulse::{self, Rate};
use gpui::{
    AnyElement, App, Hsla, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Window, canvas, div, px,
};
use std::rc::Rc;

/// Told when the pointer enters or leaves the dock window.
pub(crate) type HoverSink = Rc<dyn Fn(bool, &mut App)>;

/// One wave period, in seconds.
pub(crate) const WAVE_PERIOD_SECS: f32 = 3.2;
/// Distance between two wave crests along the strip, in px.
const WAVELENGTH: f32 = 72.;
/// Distance between two sampled points of the outline, in px.
const SAMPLE_STEP: f32 = 4.;
/// Waves start only once the dock is tucked at rest.
const WAVES_FROM: f32 = 0.999;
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
    /// The window is on screen. An ordered-out dock must not keep the pulse
    /// clock running for its waves.
    pub visible: bool,
}

impl TuckPose {
    /// Waves run only while the strip is visible and fully tucked, so a dock
    /// that is moving or hidden costs nothing extra.
    pub(crate) fn waves(&self) -> bool {
        self.enabled && self.visible && self.progress >= WAVES_FROM
    }
}

impl Default for TuckPose {
    fn default() -> Self {
        Self {
            enabled: false,
            progress: 0.,
            edge: Edge::Right,
            dock_w: 0.,
            visible: true,
        }
    }
}

#[derive(Default)]
pub(crate) struct TuckLayer {
    pose: TuckPose,
    sink: Option<HoverSink>,
}

/// The wave amplitude for a strip `width` px wide.
pub(crate) fn wave_amplitude(width: f32) -> f32 {
    width * 0.2
}

/// How thick the strip is, measured from the screen edge, at `y`. Always in
/// `0..=width`. With `amp` 0 it is flat.
pub(crate) fn wave_depth(width: f32, y: f32, phase: f32, amp: f32) -> f32 {
    let base = width * 0.7;
    let amp = amp.clamp(0., width * 0.3);
    let angle = std::f32::consts::TAU * (y / WAVELENGTH - phase);
    (base + amp * angle.sin()).clamp(0., width)
}

/// The outline of the strip in local coordinates (`0..width` by `0..height`):
/// its screen-edge side is straight and its inner side follows the wave.
pub(crate) fn wave_polygon(
    width: f32,
    height: f32,
    edge: Edge,
    phase: f32,
    amp: f32,
) -> Vec<[f32; 2]> {
    let mut ys = vec![0.];
    let mut y = SAMPLE_STEP;
    while y < height {
        ys.push(y);
        y += SAMPLE_STEP;
    }
    if height > 0. {
        ys.push(height);
    }
    let inner = |y: f32| {
        let depth = wave_depth(width, y, phase, amp);
        match edge {
            Edge::Left => depth,
            Edge::Right => width - depth,
        }
    };
    let screen_x = match edge {
        Edge::Left => 0.,
        Edge::Right => width,
    };
    let mut points = vec![[screen_x, 0.]];
    points.extend(ys.iter().map(|&y| [inner(y), y]));
    points.push([screen_x, height]);
    points
}

/// The strip is the shape tucked against the edge, so it has the shape's fill.
fn strip_color(alpha: f32) -> Hsla {
    let mut color = super::look::dock_fill();
    color.a = alpha.clamp(0., 1.);
    color
}

/// Where the strip starts, from the top of the window: below the handle zone,
/// like the shape it stands for. `dock_w` is the full dock width, `DOCK_W` at
/// 100 percent, so it also gives the scale.
pub(crate) fn strip_top(dock_w: f32) -> f32 {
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
    pub(crate) fn wrap(&self, column: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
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
                    .left(px(content_offset(pose.dock_w, pose.edge, progress)))
                    .w(px(pose.dock_w))
                    .h_full()
                    .opacity(1. - progress)
                    .child(column),
            );
        }
        if progress > 0. {
            // The lease is refused under reduced motion: the strip stays flat.
            let waving = pose.waves() && pulse::request(Rate::Half, window, cx);
            let phase = if waving {
                (pulse::elapsed(cx).as_secs_f32() / WAVE_PERIOD_SECS).fract()
            } else {
                0.
            };
            let amp = if waving {
                wave_amplitude(STRIP_WIDTH)
            } else {
                0.
            };
            let edge = pose.edge;
            let color = strip_color(progress);
            let mut strip = div()
                .debug_selector(|| "dock-strip".into())
                .absolute()
                .top(px(strip_top(pose.dock_w)))
                .bottom(px(0.))
                .w(px(STRIP_WIDTH));
            strip = match edge {
                Edge::Left => strip.left(px(0.)),
                Edge::Right => strip.right(px(0.)),
            };
            root = root.child(
                strip.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let points = wave_polygon(
                                bounds.size.width.as_f32(),
                                bounds.size.height.as_f32(),
                                edge,
                                phase,
                                amp,
                            );
                            crate::visuals::paint_path(
                                &points,
                                bounds.origin,
                                1.,
                                0.,
                                true,
                                color,
                                window,
                            );
                        },
                    )
                    .size_full(),
                ),
            );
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
    use crate::agent_dock::model::{DockPresentation, SeatId, SeatInput, build_presentation};
    use crate::agent_dock::status::SeatFlags;
    use crate::agent_dock::view::{ActionSink, DockView};
    use gpui::{Modifiers, TestAppContext, point};
    use std::cell::RefCell;

    #[test]
    fn the_strip_has_the_shape_fill_and_starts_below_the_handle_zone() {
        let fill = super::super::look::dock_fill();
        let c = strip_color(1.);
        assert_eq!((c.h, c.s, c.l, c.a), (fill.h, fill.s, fill.l, 1.));
        assert_eq!(strip_color(0.5).a, 0.5);
        assert_eq!(strip_top(DOCK_W), HANDLE_ZONE);
        assert!((strip_top(DOCK_W * 1.4) - HANDLE_ZONE * 1.4).abs() < 1e-3);
        assert_eq!(strip_top(0.), 0.);
    }

    #[test]
    fn the_wave_stays_inside_the_strip() {
        for step in 0..64 {
            let y = step as f32 * 13.7;
            for phase in [0., 0.25, 0.5, 0.99] {
                let depth = wave_depth(STRIP_WIDTH, y, phase, wave_amplitude(STRIP_WIDTH));
                assert!((0. ..=STRIP_WIDTH).contains(&depth), "{depth}");
            }
        }
    }

    #[test]
    fn a_zero_amplitude_strip_is_flat_and_a_wave_is_not() {
        let flat = wave_polygon(STRIP_WIDTH, 200., Edge::Right, 0.3, 0.);
        let inner: Vec<f32> = flat[1..flat.len() - 1].iter().map(|p| p[0]).collect();
        assert!(inner.iter().all(|x| *x == inner[0]), "{inner:?}");
        let waved = wave_polygon(
            STRIP_WIDTH,
            200.,
            Edge::Right,
            0.3,
            wave_amplitude(STRIP_WIDTH),
        );
        let inner: Vec<f32> = waved[1..waved.len() - 1].iter().map(|p| p[0]).collect();
        assert!(inner.iter().any(|x| (*x - inner[0]).abs() > 0.1));
    }

    #[test]
    fn the_wave_moves_with_the_phase() {
        let amp = wave_amplitude(STRIP_WIDTH);
        let a = wave_polygon(STRIP_WIDTH, 100., Edge::Left, 0., amp);
        let b = wave_polygon(STRIP_WIDTH, 100., Edge::Left, 0.25, amp);
        assert_ne!(a, b);
        // A whole period later it is the same wave.
        let c = wave_polygon(STRIP_WIDTH, 100., Edge::Left, 1., amp);
        for (p, q) in a.iter().zip(&c) {
            assert!((p[0] - q[0]).abs() < 1e-3 && p[1] == q[1]);
        }
    }

    #[test]
    fn the_straight_side_is_the_screen_edge_and_the_outline_fits_its_box() {
        for edge in [Edge::Left, Edge::Right] {
            let points = wave_polygon(STRIP_WIDTH, 90., edge, 0.1, wave_amplitude(STRIP_WIDTH));
            let screen_x = if edge == Edge::Left { 0. } else { STRIP_WIDTH };
            assert_eq!(points.first().unwrap(), &[screen_x, 0.]);
            assert_eq!(points.last().unwrap(), &[screen_x, 90.]);
            assert!(
                points
                    .iter()
                    .all(|p| (0. ..=STRIP_WIDTH).contains(&p[0]) && (0. ..=90.).contains(&p[1]))
            );
        }
        assert_eq!(wave_polygon(STRIP_WIDTH, 0., Edge::Left, 0., 1.).len(), 3);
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
            visible: true,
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

    #[test]
    fn waves_run_only_for_a_visible_dock_that_is_tucked_at_rest() {
        assert!(tucked().waves());
        assert!(
            !TuckPose {
                visible: false,
                ..tucked()
            }
            .waves()
        );
        assert!(
            !TuckPose {
                progress: 0.8,
                ..tucked()
            }
            .waves()
        );
        assert!(
            !TuckPose {
                enabled: false,
                ..tucked()
            }
            .waves()
        );
    }

    #[test]
    fn setting_the_same_pose_changes_nothing() {
        let mut layer = TuckLayer::default();
        assert!(!layer.set_pose(TuckPose::default()));
        assert!(layer.set_pose(tucked()));
        assert!(!layer.set_pose(tucked()));
    }
}
