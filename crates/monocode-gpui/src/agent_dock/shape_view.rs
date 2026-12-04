//! The shape window's content (spec 8.2, D7): the body that grows from a seat
//! and the neck between the seat and it, painted as one continuous fill in the
//! dock's own colour. The window sits below the dock and the panel (see
//! `platform::GHOST_LEVEL`), so the dock covers the neck's seat end and the
//! panel's content is never clipped by the shape.
//!
//! One `canvas` paints everything. An outline is painted first, slightly
//! larger than the shapes, and the fills go on top, so the outline shows only
//! around the outside of the joined shape: no hairline between the body and the
//! neck. The window is sized to the content (see `neck::scene`), so everything
//! is drawn relative to the window's origin.
use super::neck::{Neck, Scene};
use super::placement::{Point, Rect};
use super::view::face;
use gpui::{
    Bounds, Context, Hsla, IntoElement, ParentElement, PathBuilder, Pixels, Render, Styled, Window,
    canvas, div, fill, hsla, point, prelude::*, px, size,
};

/// The body's corner radius, as the panel's card has.
const BODY_RADIUS_PX: f32 = 12.;
/// How far the outline reaches outside the fill.
const OUTLINE_PX: f32 = 1.;

/// The fill of the whole shape: the dock's colour, made opaque so the body and
/// the neck overlap with no darker seam where two translucent fills would
/// stack.
fn shape_fill() -> Hsla {
    let mut color = face();
    color.a = 1.;
    color
}

/// The line around the outside of the shape, as the dock's own ring.
fn outline() -> Hsla {
    if crate::theme::is_light() {
        hsla(0., 0., 0., 0.18)
    } else {
        hsla(0., 0., 1., 0.22)
    }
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

/// Paints the outline, then the fills of the body and the neck.
fn paint_shape(scene: &Scene, origin: gpui::Point<Pixels>, ox: f32, oy: f32, window: &mut Window) {
    let at = |p: Point| origin + point(px(p.x - ox), px(p.y - oy));
    for (grow, color) in [(OUTLINE_PX, outline()), (0., shape_fill())] {
        if let Some(body) = scene.body {
            let bounds = Bounds {
                origin: at(Point {
                    x: body.x - grow,
                    y: body.y - grow,
                }),
                size: size(px(body.w + 2. * grow), px(body.h + 2. * grow)),
            };
            window.paint_quad(fill(bounds, color).corner_radii(px(BODY_RADIUS_PX + grow)));
        }
        if let Some(neck) = &scene.neck {
            paint_neck(neck, grow, color, &at, window);
        }
    }
}

/// Fills the neck's bridge in `color`, grown by `grow` px on its two curved
/// sides (the ends stay put: one is under the seat, the other inside the body).
fn paint_neck(
    neck: &Neck,
    grow: f32,
    color: Hsla,
    at: &impl Fn(Point) -> gpui::Point<Pixels>,
    window: &mut Window,
) {
    let lift = |p: Point, by: f32| Point {
        x: p.x,
        y: p.y + by,
    };
    let top = neck.top_curve().map(|p| lift(p, -grow));
    let bottom = neck.bottom_curve().map(|p| lift(p, grow));
    let mut path = PathBuilder::fill();
    path.move_to(at(top[0]));
    path.cubic_bezier_to(at(top[3]), at(top[1]), at(top[2]));
    path.line_to(at(bottom[3]));
    path.cubic_bezier_to(at(bottom[0]), at(bottom[2]), at(bottom[1]));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
