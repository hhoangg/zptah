//! The vendored window remembers where the pointer left, so hover does not come
//! back when the pointer leaves exactly across the top or left edge (the
//! platform reports `0` there, which a bounds check counts as inside).
use gpui::{
    Context, HitboxBehavior, IntoElement, MouseExitEvent, MouseMoveEvent, Render, TestAppContext,
    VisualTestContext, Window, canvas, point, prelude::*, px, size,
};
use std::{cell::Cell, rc::Rc};

/// Records, at every paint, whether the window's hit test says the area is
/// hovered (this follows the remembered pointer position, unlike `on_hover`,
/// which only fires on move and exit events).
struct Area(Rc<Cell<bool>>);
impl Render for Area {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let hovered = self.0.clone();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| hovered.set(hitbox.is_hovered(window)),
        )
        .size_full()
    }
}

fn exit_at(x: f32, y: f32) -> MouseExitEvent {
    MouseExitEvent {
        position: point(px(x), px(y)),
        ..Default::default()
    }
}

#[gpui::test]
fn a_pointer_that_exits_on_a_window_edge_does_not_stay_hovering(cx: &mut TestAppContext) {
    // Exit positions on the top, left, right and bottom edges of a 100 x 100
    // window, and one inside it. The top and left edges (0) are the ones a
    // bounds check counts as inside.
    for (x, y) in [(50., 0.), (0., 50.), (100., 50.), (50., 100.), (50., 50.)] {
        let hovered = Rc::new(Cell::new(false));
        let state = hovered.clone();
        let handle = cx.open_window(size(px(100.), px(100.)), |_, _| Area(state));
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.run_until_parked();
        vcx.simulate_event(MouseMoveEvent {
            position: point(px(50.), px(50.)),
            ..Default::default()
        });
        vcx.run_until_parked();
        assert!(hovered.get(), "hovering before the exit");
        vcx.simulate_event(exit_at(x, y));
        let outside = vcx.update(|window, _| {
            let p = window.mouse_position();
            let w = window.viewport_size();
            p.x < px(0.) || p.y < px(0.) || p.x >= w.width || p.y >= w.height
        });
        assert!(
            outside,
            "the remembered position must be outside ({x}, {y})"
        );
        // A redraw hit-tests the remembered position: hover must stay cleared.
        // Twice: a draw hit-tests with the frame before it.
        for _ in 0..2 {
            vcx.update(|window, _| window.refresh());
            vcx.run_until_parked();
        }
        assert!(
            !hovered.get(),
            "hover came back after an exit at ({x}, {y})"
        );
    }
}
