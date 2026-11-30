//! The Beta badge: one small outlined pill that marks a feature still settling. Every surface that
//! carries it (Workflows, Browser, the Chief) draws this one element, so the look and the label
//! stay the same everywhere.
use crate::theme::*;
use gpui::{Div, ElementId, FontWeight, Role, Stateful, div, prelude::*, px};

/// The badge, outlined and quiet so it never competes with the name it sits beside. It is a
/// fixed 14px tall pill that does not shrink, so a long name truncates before the badge does.
///
/// `place` names where it sits; the test selector is `beta-badge-<place>`, so a screen with
/// several badges can tell them apart.
pub(crate) fn beta_badge(place: &'static str) -> Stateful<Div> {
    div()
        .id(ElementId::Name("beta-badge".into()))
        .debug_selector(move || format!("beta-badge-{place}"))
        .role(Role::Label)
        .aria_label("Beta")
        .flex_shrink_0()
        .px(px(5.))
        .h(px(14.))
        .flex()
        .items_center()
        .rounded_sm()
        .border_1()
        .border_color(content(0.2))
        .text_size(px(9.))
        .line_height(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(content(0.55))
        .child("Beta")
}
