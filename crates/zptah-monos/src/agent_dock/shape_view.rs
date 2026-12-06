//! The shape window's content (spec 8.2, D7): the body that grows from a seat
//! and the neck between the seat and it, painted as one continuous fill in the
//! dock's own colour. The window sits below the dock and the panel (see
//! `platform::GHOST_LEVEL`), so the dock covers the neck's seat end and the
//! panel's content is never clipped by the shape.
//!
//! One `canvas` paints everything, in the one fill, with no outline: the
//! panel, the neck and the rail read as a single shape, like openbot's agent
//! dock (the owner asked for that on 2026-12-05). The window is sized to the
//! content (see `neck::scene`), so everything is drawn relative to the
//! window's origin.
use super::look;
pub use super::neck::{Neck, Scene};
use super::placement::{Point, Rect};
use gpui::{
    Bounds, Context, Hsla, IntoElement, ParentElement, PathBuilder, Pixels, Render, Styled, Window,
    canvas, div, fill, point, prelude::*, px, size,
};

/// The fill of the whole shape: `look::dock_fill()`, the single source of the
/// dock's colour, forced opaque so the body and the neck overlap with no darker
/// seam where two translucent fills would stack.
fn shape_fill() -> Hsla {
    let mut color = look::dock_fill();
    color.a = 1.;
    color
}

/// The shape window's content. It draws nothing while it has no scene.
#[derive(Default)]
pub(crate) struct GhostView {
    scene: Option<Scene>,
    /// The frame last applied to the window, to skip a `setFrame` under 1 px.
    applied: Option<Rect>,
}

impl GhostView {
    /// Takes the next scene. Returns the window frame to set, when it moved by
    /// 1 px or more. Repaints only when something changed, so a resting panel
    /// costs no frames.
    pub(crate) fn set_scene(
        &mut self,
        scene: Option<Scene>,
        cx: &mut Context<Self>,
    ) -> Option<Rect> {
        let frame = scene
            .and_then(|s| super::ghost::needs_frame(self.applied, s.window).then_some(s.window));
        if let Some(frame) = frame {
            self.applied = Some(frame);
        }
        if scene.is_none() {
            self.applied = None;
        }
        if self.scene != scene {
            self.scene = scene;
            cx.notify();
        }
        frame
    }
}

impl Render for GhostView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let root = div().id("dock-ghost").size_full().relative();
        let Some(scene) = self.scene else {
            return root;
        };
        // Relative to the frame the window really has: it keeps its last frame
        // while a new one is under 1 px away.
        let frame = self.applied.unwrap_or(scene.window);
        let (ox, oy) = (frame.x, frame.y);
        root.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| paint_shape(&scene, bounds.origin, ox, oy, window),
            )
            .absolute()
            .size_full(),
        )
    }
}

/// Paints the body and the neck, both in the shape's fill.
fn paint_shape(scene: &Scene, origin: gpui::Point<Pixels>, ox: f32, oy: f32, window: &mut Window) {
    let at = |p: Point| origin + point(px(p.x - ox), px(p.y - oy));
    let color = shape_fill();
    if let Some(body) = scene.body {
        let bounds = Bounds {
            origin: at(Point {
                x: body.x,
                y: body.y,
            }),
            size: size(px(body.w), px(body.h)),
        };
        window.paint_quad(fill(bounds, color).corner_radii(px(scene.radius)));
    }
    if let Some(neck) = &scene.neck {
        paint_neck(neck, color, &at, window);
    }
}

/// Fills the neck's hourglass in `color`: its two ends run into the panel and
/// into the rail, which are the same fill.
fn paint_neck(
    neck: &Neck,
    color: Hsla,
    at: &impl Fn(Point) -> gpui::Point<Pixels>,
    window: &mut Window,
) {
    let [top_a, top_b] = neck.top_curves();
    let [bottom_a, bottom_b] = neck.bottom_curves();
    let (panel_in, rail_in) = (neck.panel_inner_x(), neck.rail_inner_x());
    let (top_y, bottom_y) = (top_a[0].y, bottom_a[0].y);
    let mut path = PathBuilder::fill();
    path.move_to(at(Point {
        x: panel_in,
        y: top_y,
    }));
    path.line_to(at(top_a[0]));
    path.cubic_bezier_to(at(top_a[3]), at(top_a[1]), at(top_a[2]));
    path.cubic_bezier_to(at(top_b[3]), at(top_b[1]), at(top_b[2]));
    path.line_to(at(Point {
        x: rail_in,
        y: top_y,
    }));
    path.line_to(at(Point {
        x: rail_in,
        y: bottom_y,
    }));
    path.line_to(at(bottom_b[3]));
    path.cubic_bezier_to(at(bottom_b[0]), at(bottom_b[2]), at(bottom_b[1]));
    path.cubic_bezier_to(at(bottom_a[0]), at(bottom_a[2]), at(bottom_a[1]));
    path.line_to(at(Point {
        x: panel_in,
        y: bottom_y,
    }));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
