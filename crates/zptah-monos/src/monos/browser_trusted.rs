//! Settings > Browser > Trusted sites: the sites where every Mono's browser is fully automatic
//! (`monocode_core::mono::browser::trusted_sites`). The list is kept in the settings store
//! ([`trusted_sites::GLOBAL_KEY`]) and joined with each Mono's own list (its Browser page). The
//! gate reads it on every step, so a change applies at once.
use super::browser_ui::{action, note};
use super::panels::card;
use super::*;
use crate::cloud_dialog_ui::alert;
use monocode_core::mono::browser::{normalize_origin, trusted_sites};

/// The input of the page.
const INPUT_KEY: &str = "global-trusted-add";

impl Monos {
    /// Reads the trusted sites for all Monos from the settings store and makes them the live ones.
    pub(super) fn browser_trusted_load(&mut self) {
        let text = locked(&self.store)
            .ok()
            .and_then(|s| s.setting(trusted_sites::GLOBAL_KEY).ok().flatten());
        trusted_sites::set_global(&text.map(|t| trusted_sites::parse(&t)).unwrap_or_default());
    }

    /// Changes the trusted sites for all Monos and saves them.
    fn browser_trusted_edit(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vec<String>),
    ) {
        let mut next = trusted_sites::global();
        change(&mut next);
        let next = trusted_sites::normalize(&next);
        let saved = serde_json::to_string(&next)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                locked(&self.store).and_then(|s| s.save_setting(trusted_sites::GLOBAL_KEY, &text))
            });
        match saved {
            Ok(()) => {
                trusted_sites::set_global(&next);
                self.browser_ui.trusted_error = None;
            }
            Err(error) => self.browser_ui.trusted_error = Some(error),
        }
        cx.notify();
    }

    /// Adds the origin typed into the page's input to the trusted sites for all Monos.
    pub fn browser_trusted_add(&mut self, cx: &mut Context<Self>) {
        let text = self.value(INPUT_KEY, cx);
        if text.trim().is_empty() {
            return;
        }
        match normalize_origin(&text) {
            Ok(origin) => {
                self.browser_trusted_edit(cx, |list| list.push(origin));
                if let Some(input) = self.fields.get(INPUT_KEY).cloned() {
                    input.update(cx, |f, cx| f.set_text(String::new(), cx));
                }
            }
            Err(error) => {
                self.browser_ui.trusted_error = Some(error);
                cx.notify();
            }
        }
    }

    /// Removes the trusted site at `index` for all Monos.
    pub fn browser_trusted_remove(&mut self, index: usize, cx: &mut Context<Self>) {
        self.browser_trusted_edit(cx, |list| {
            if index < list.len() {
                list.remove(index);
            }
        });
    }

    /// The error of the page, if any.
    pub fn browser_trusted_error(&self) -> Option<&str> {
        self.browser_ui.trusted_error.as_deref()
    }

    fn browser_trusted_sections(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut sections =
            vec![note("global-trusted-subtitle", trusted_sites::NOTE, 0.55).into_any_element()];
        if let Some(error) = self.browser_ui.trusted_error.clone() {
            sections.push(alert("global-trusted-error", error).into_any_element());
        }
        let input = self.field(
            INPUT_KEY,
            "Add a site, for example https://chatgpt.com",
            String::new(),
            false,
            cx,
        );
        if self.field_blurs.insert(input.entity_id()) {
            self.observations
                .push(cx.subscribe(&input, |this, _, _: &input::Submitted, cx| {
                    this.browser_trusted_add(cx)
                }));
        }
        let rows = trusted_sites::global()
            .into_iter()
            .enumerate()
            .map(|(ix, origin)| {
                let row = format!("global-trusted-{ix}");
                let remove = format!("global-trusted-remove-{ix}");
                div()
                    .id(SharedString::from(row.clone()))
                    .debug_selector(move || row.clone())
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .h(px(28.))
                    .text_size(px(12.))
                    .text_color(content(0.8))
                    .child(div().flex_1().min_w_0().truncate().child(origin))
                    .child(
                        crate::modal::ghost_button(SharedString::from(remove.clone()), "Remove")
                            .debug_selector(move || remove.clone())
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.browser_trusted_remove(ix, cx)
                            })),
                    )
            });
        let footer = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .child(
                div()
                    .id("global-trusted-input")
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .border_1()
                    .border_color(content(0.1))
                    .child(input),
            )
            .child(
                action("global-trusted-add", "Add")
                    .on_click(cx.listener(|this, _, _, cx| this.browser_trusted_add(cx))),
            );
        sections.push(
            card()
                .child(
                    div()
                        .px_3()
                        .pt_2()
                        .text_size(px(12.))
                        .text_color(content(0.45))
                        .child("Trusted sites for all Monos (fully automatic). A Mono can add its own on its Browser page."),
                )
                .children(rows)
                .child(footer)
                .into_any_element(),
        );
        sections
    }
}

/// Settings > Browser > Trusted sites: the page of the app's Settings window. It draws and writes
/// through the Monos manager, so the live gate follows a change at once.
pub struct TrustedSitesSettings {
    monos: Entity<Monos>,
    _observe: Subscription,
}

impl TrustedSitesSettings {
    pub fn new(monos: Entity<Monos>, cx: &mut Context<Self>) -> Self {
        monos.update(cx, |m, _| m.browser_trusted_load());
        let observe = cx.observe(&monos, |_, _, cx| cx.notify());
        Self {
            monos,
            _observe: observe,
        }
    }
}

impl Render for TrustedSitesSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sections = self
            .monos
            .update(cx, |m, cx| m.browser_trusted_sections(cx));
        div()
            .id("global-trusted-page")
            .debug_selector(|| "global-trusted-page".into())
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .children(
                sections
                    .into_iter()
                    .map(|section| div().flex_shrink_0().child(section)),
            )
    }
}
