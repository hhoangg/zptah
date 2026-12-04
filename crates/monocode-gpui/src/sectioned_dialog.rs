//! The frame of a sectioned settings dialog: a scrim, a centered modal card
//! (880 x 680, clamped to the window), a left navigation of icon rows, a close
//! button and the page helpers (`heading`, `setting`, `switch_setting`, `card`)
//! a section's body is built from. Mono settings and Project settings share it.
use crate::{
    popover::{Anchor, AnchorSlot, popover},
    theme::*,
};
use gpui::{
    AnyElement, App, ClickEvent, Div, FocusHandle, FontWeight, KeyDownEvent, Role, SharedString,
    Window, div, prelude::*, px,
};
use std::rc::Rc;

pub(crate) use crate::emoji_library::card;

pub(crate) const DIALOG_WIDTH: f32 = 880.;
pub(crate) const DIALOG_HEIGHT: f32 = 680.;
pub(crate) const NAV_WIDTH: f32 = 192.;

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type DismissHandler = Rc<dyn Fn(&mut Window, &mut App)>;
type KeyHandler = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>;

/// One row of the left navigation.
pub(crate) struct NavItem {
    pub(crate) label: &'static str,
    pub(crate) icon: &'static str,
    pub(crate) selected: bool,
    /// The element id of a Beta badge after the label, if the row has one.
    pub(crate) beta: Option<&'static str>,
    pub(crate) on_click: ClickHandler,
}

impl NavItem {
    pub(crate) fn new(
        label: &'static str,
        icon: &'static str,
        selected: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            label,
            icon,
            selected,
            beta: None,
            on_click: Rc::new(on_click),
        }
    }

    pub(crate) fn beta(mut self, badge_id: Option<&'static str>) -> Self {
        self.beta = badge_id;
        self
    }
}

/// The dialog frame. `prefix` names every element (`<prefix>-modal`, `-dialog`,
/// `-navigation`, `-<label>`, `-icon-<label>`, `-label-<label>`), so tests and
/// accessibility tooling find the same parts in every dialog built on it.
pub(crate) struct SectionedDialog {
    prefix: &'static str,
    aria_label: SharedString,
    nav_title: SharedString,
    close_id: &'static str,
    close_label: &'static str,
    nav: Vec<NavItem>,
    focus: FocusHandle,
    priority: usize,
    max_height: f32,
    classic: bool,
    themed_scrim: bool,
    animate: bool,
    ignore: Vec<AnchorSlot>,
    on_dismiss: Option<DismissHandler>,
    on_close: Option<ClickHandler>,
    on_key_down: Option<KeyHandler>,
    body: Option<AnyElement>,
}

impl SectionedDialog {
    pub(crate) fn new(
        prefix: &'static str,
        aria_label: impl Into<SharedString>,
        focus: &FocusHandle,
    ) -> Self {
        Self {
            prefix,
            aria_label: aria_label.into(),
            nav_title: "Settings".into(),
            close_id: "sectioned-dialog-close",
            close_label: "Close settings",
            nav: Vec::new(),
            focus: focus.clone(),
            priority: 70,
            max_height: DIALOG_HEIGHT,
            classic: true,
            themed_scrim: false,
            animate: false,
            ignore: Vec::new(),
            on_dismiss: None,
            on_close: None,
            on_key_down: None,
            body: None,
        }
    }
    pub(crate) fn nav_title(mut self, title: impl Into<SharedString>) -> Self {
        self.nav_title = title.into();
        self
    }
    /// The close button's element id and accessible label.
    pub(crate) fn close_button(mut self, id: &'static str, label: &'static str) -> Self {
        self.close_id = id;
        self.close_label = label;
        self
    }
    pub(crate) fn nav(mut self, items: impl IntoIterator<Item = NavItem>) -> Self {
        self.nav.extend(items);
        self
    }
    /// The modal's draw priority; the scrim sits one below.
    pub(crate) fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }
    /// The tallest the card grows when the window allows. Only tests raise it above 680.
    #[cfg(test)]
    pub(crate) fn max_height(mut self, height: f32) -> Self {
        self.max_height = height;
        self
    }
    /// The card style: true for the classic (boxy) layout.
    pub(crate) fn classic(mut self, classic: bool) -> Self {
        self.classic = classic;
        self
    }
    /// The shared modal barrier (theme-aware color, fades in) instead of Mono settings' flat
    /// black.
    pub(crate) fn themed_scrim(mut self, themed: bool) -> Self {
        self.themed_scrim = themed;
        self
    }
    pub(crate) fn animated(mut self, animate: bool) -> Self {
        self.animate = animate;
        self
    }
    /// A region whose presses do not dismiss the dialog.
    pub(crate) fn ignore(mut self, slot: AnchorSlot) -> Self {
        self.ignore.push(slot);
        self
    }
    /// A press outside the card.
    pub(crate) fn on_dismiss(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(f));
        self
    }
    pub(crate) fn on_close(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some(Rc::new(f));
        self
    }
    pub(crate) fn on_key_down(
        mut self,
        f: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_key_down = Some(Rc::new(f));
        self
    }
    pub(crate) fn body(mut self, body: AnyElement) -> Self {
        self.body = Some(body);
        self
    }

    pub(crate) fn render(self, window: &Window) -> AnyElement {
        let prefix = self.prefix;
        let size = window.viewport_size();
        let width = DIALOG_WIDTH.min(size.width.as_f32() - 24.);
        let height = self.max_height.min(size.height.as_f32() - 32.);
        let mut card = popover(
            SharedString::from(format!("{prefix}-modal")),
            Anchor::Point(gpui::point(
                px((size.width.as_f32() - width) / 2.),
                px((size.height.as_f32() - height) / 2.),
            )),
        )
        .modal_surface(self.classic)
        .priority(self.priority)
        .width(width)
        .height(height)
        .gap(0.);
        if !self.animate {
            card = card.without_animation();
        }
        for slot in self.ignore {
            card = card.ignore(slot);
        }
        if let Some(dismiss) = self.on_dismiss {
            card = card.on_dismiss(move |window, cx| dismiss(window, cx));
        }
        let navigation = div()
            .id(SharedString::from(format!("{prefix}-navigation")))
            .debug_selector(move || format!("{prefix}-navigation"))
            .role(Role::Navigation)
            .aria_label("Settings sections")
            .w(px(NAV_WIDTH))
            .flex_shrink_0()
            .h_full()
            .border_r_1()
            .border_color(content(0.04))
            .p_2()
            .flex()
            .flex_col()
            .gap_px()
            .child(
                div()
                    .px_2p5()
                    .pt_1p5()
                    .pb_2()
                    .text_size(px(11.))
                    .text_color(content(0.45))
                    .child(self.nav_title),
            )
            .children(self.nav.into_iter().map(|item| nav_row(prefix, item)));
        let close = self.on_close;
        let close_id = self.close_id;
        let dialog = div()
            .id(SharedString::from(format!("{prefix}-dialog")))
            .debug_selector(move || format!("{prefix}-dialog"))
            .role(Role::Dialog)
            .track_focus(&self.focus)
            .aria_label(self.aria_label)
            .h_full()
            .w_full()
            .flex()
            .relative()
            .when_some(self.on_key_down, |d, handler| {
                d.on_key_down(move |event, window, cx| handler(event, window, cx))
            })
            .child(navigation)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .children(self.body),
            )
            .child(
                div().absolute().right_3().top_1p5().child(
                    icon_button(self.close_id, self.close_label, "close")
                        .debug_selector(move || close_id.to_string())
                        .size(px(28.))
                        .when_some(close, |button, close| {
                            button.on_click(move |event, window, cx| close(event, window, cx))
                        }),
                ),
            );
        let scrim = if self.themed_scrim {
            crate::modal::barrier(
                SharedString::from(format!("{prefix}-scrim")),
                self.priority,
                window,
            )
            .into_any_element()
        } else {
            gpui::deferred(
                gpui::anchored()
                    .position(gpui::point(px(0.), px(0.)))
                    .child(
                        div()
                            .w(size.width)
                            .h(size.height)
                            .bg(gpui::black().opacity(0.4))
                            .occlude(),
                    ),
            )
            .with_priority(self.priority.saturating_sub(1))
            .into_any_element()
        };
        div()
            .absolute()
            .size_full()
            .child(scrim)
            .child(card.child(dialog))
            .into_any_element()
    }
}

fn nav_row(prefix: &'static str, item: NavItem) -> impl IntoElement {
    let NavItem {
        label,
        icon: glyph,
        selected,
        beta,
        on_click,
    } = item;
    let row_id = format!("{prefix}-{label}");
    let tone = if selected { 1. } else { 0.65 };
    div()
        .id(SharedString::from(row_id.clone()))
        .debug_selector(move || row_id.clone())
        .role(Role::Button)
        .aria_label(if beta.is_some() {
            format!("{label}, Beta")
        } else {
            label.to_string()
        })
        .w_full()
        .h(px(32.))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .justify_start()
        .text_align(gpui::TextAlign::Left)
        .gap(px(10.))
        .px(px(10.))
        .py(px(6.))
        .rounded_lg()
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(content(tone))
        .when(selected, |d| d.bg(content(0.08)))
        .when(!selected, |d| {
            d.hover(|d| d.bg(content(0.05)).text_color(content(1.)))
        })
        .child(
            div()
                .id(SharedString::from(format!("{prefix}-icon-{label}")))
                .debug_selector(move || format!("{prefix}-icon-{label}"))
                .size(px(14.))
                .flex_shrink_0()
                .child(icon(glyph, 14.).text_color(content(tone))),
        )
        .child(
            div()
                .id(SharedString::from(format!("{prefix}-label-{label}")))
                .debug_selector(move || format!("{prefix}-label-{label}"))
                .child(label),
        )
        .when_some(beta, |d, id| d.child(crate::beta_badge::beta_badge(id)))
        .on_click(move |event, window, cx| on_click(event, window, cx))
}

pub(crate) fn setting(label: &str, description: Option<&str>, control: AnyElement) -> Div {
    div()
        .min_h(px(48.))
        .flex()
        .items_center()
        .gap_4()
        .px_3()
        .py_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(content(0.9))
                        .child(label.to_string()),
                )
                .when_some(description, |d, text| {
                    d.child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(20.))
                            .text_color(content(0.4))
                            .child(text.to_string()),
                    )
                }),
        )
        .child(
            div()
                .w(px(224.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_end()
                .pr_1p5()
                .text_size(px(12.))
                .text_color(content(0.85))
                .child(control),
        )
}

pub(crate) fn switch_setting(
    label: &str,
    description: &str,
    disabled: bool,
    control: AnyElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .when(disabled, |d| d.opacity(0.4))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(content(0.9))
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(20.))
                        .text_color(content(0.4))
                        .truncate()
                        .child(description.to_string()),
                ),
        )
        .child(control)
}

pub(crate) fn heading(title: &str, description: Option<&str>) -> Div {
    div()
        .pt_7()
        .pb_2()
        .px_1()
        .text_size(px(12.))
        .text_color(content(0.7))
        .font_weight(FontWeight::MEDIUM)
        .child(title.to_string())
        .when_some(description, |d, text| {
            d.child(
                div()
                    .line_height(px(20.))
                    .text_color(content(0.4))
                    .font_weight(FontWeight::NORMAL)
                    .child(text.to_string()),
            )
        })
}
