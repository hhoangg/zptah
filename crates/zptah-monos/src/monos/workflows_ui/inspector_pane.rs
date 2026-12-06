//! The docked inspector as a view of its own. The form is long (and the page above it rebuilds
//! on every pan, drag or scroll of something else), so it is drawn through a cached view: the
//! page keeps the last drawing until something the form shows changes (the page's state, or one of
//! its own fields). Without it every frame of a canvas pan rebuilt the whole form.
use super::super::*;
use gpui::{StyleRefinement, WeakEntity};

pub(super) struct InspectorPane {
    monos: WeakEntity<Monos>,
    /// Draws the form again whenever the page state changes.
    _observation: Subscription,
}

impl InspectorPane {
    pub(super) fn new(monos: &Entity<Monos>, cx: &mut Context<Self>) -> Self {
        Self {
            monos: monos.downgrade(),
            _observation: cx.observe(monos, |_, _, cx| cx.notify()),
        }
    }

    /// How the page lays the pane out: the inspector's width, the full height.
    pub(super) fn style() -> StyleRefinement {
        StyleRefinement::default()
            .w(px(super::layout::INSPECTOR_W))
            .h_full()
            .flex_shrink_0()
    }
}

impl Render for InspectorPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(monos) = self.monos.upgrade() else {
            return div().into_any_element();
        };
        monos.update(cx, |monos, cx| {
            let scope = monos.wf.scope.clone();
            let view = monos.wf.board.as_ref().and_then(|b| b.view.clone());
            monos.board_inspector(&scope, view, window, cx)
        })
    }
}
