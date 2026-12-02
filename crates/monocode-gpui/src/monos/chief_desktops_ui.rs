//! Settings > Chief > Desktops: the owner's other desktops this one can read and command as a
//! primary, with their state and when they were last seen, Unlink, and "Link a desktop", where
//! the owner pastes the claim ticket the web app showed once. There is no Send switch here: a
//! command for another desktop is only ever sent by a click on its card on this desktop.
//! Dialogs use the shared modal. "Queue offline" lets a Send while a desktop is offline wait in a
//! queue; a queued command is sent only after a second click when the desktop is back.
use super::chief_settings::ChiefSettings;
use super::panels::{button, card, heading};
use super::peer_primary::DesktopRow;
use super::*;
use crate::modal;
use monocode_core::mobile::{peer_link::LinkState, policy::Permission};

/// What the Desktops card has open.
#[derive(Default)]
pub(super) struct DesktopsUi {
    /// The Link a desktop dialog and its ticket field.
    pub(super) link: Option<Entity<Input>>,
    /// The desktop an Unlink confirmation is open for: its id and name.
    pub(super) unlinking: Option<(String, String)>,
}

/// How long ago a time was, as one short phrase.
pub(super) fn age_text(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", seconds / 60),
        3600..=86_399 => format!("{} h ago", seconds / 3600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

/// What a row says of its desktop, from its link state, its permission and why it is not up.
pub(super) fn state_text(row: &DesktopRow) -> String {
    let base = match row.state {
        LinkState::Connected => match row.permission {
            Some(Permission::Control) => "Connected, can command".to_owned(),
            Some(Permission::Read) => "Connected, read only".to_owned(),
            None => "Connected".to_owned(),
        },
        LinkState::Pending => "Waiting for that desktop to confirm this one".to_owned(),
        LinkState::Connecting => "Connecting".to_owned(),
        LinkState::Offline => "Offline".to_owned(),
        LinkState::Off => "Off".to_owned(),
        LinkState::Revoked => "Revoked".to_owned(),
    };
    match (&row.reason, row.state) {
        (Some(reason), LinkState::Off | LinkState::Revoked | LinkState::Offline) => {
            format!("{base}: {reason}")
        }
        _ => base,
    }
}

impl ChiefSettings {
    fn open_link_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| {
            let mut field =
                Input::field("Claim ticket", "Paste the claim ticket", content(0.35), cx);
            field.set_font_size(13.);
            field
        });
        window.focus(&input.focus_handle(cx), cx);
        self.desktops.link = Some(input);
        // A notice of an earlier attempt must not read as the answer to this one.
        self.monos.update(cx, |monos, _| monos.peer.notice = None);
        cx.notify();
    }

    fn close_desktop_dialogs(&mut self, cx: &mut Context<Self>) {
        self.desktops.link = None;
        self.desktops.unlinking = None;
        cx.notify();
    }

    fn submit_link(&mut self, cx: &mut Context<Self>) {
        let Some(input) = self.desktops.link.clone() else {
            return;
        };
        let ticket = input.read(cx).content.to_string();
        // The ticket is one-time: the dialog (and the text in it) closes only once the claim was
        // sent, so a busy sync or a down service does not cost the owner a new ticket.
        let done = self
            .monos
            .update(cx, |monos, cx| monos.peer_link_ticket(&ticket, cx));
        if done {
            self.desktops.link = None;
        }
        cx.notify();
    }

    fn confirm_unlink(&mut self, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.desktops.unlinking.take() {
            self.monos
                .update(cx, |monos, cx| monos.peer_unlink(&id, cx));
        }
        cx.notify();
    }

    /// The Desktops card.
    pub(super) fn desktops_section(&self, cx: &mut Context<Self>) -> gpui::Div {
        let (rows, now, notice) = {
            let monos = self.monos.read(cx);
            (
                monos.peer_desktop_rows(),
                monos.peer_now(),
                monos.peer.notice.clone(),
            )
        };
        let empty = rows.is_empty();
        div()
            .child(heading(
                "Desktops",
                Some(
                    "Your other desktops that allowed this one to read their status and, when they grant control, to command their Monos. A command always needs your Send on its card here; the other desktop checks it again.",
                ),
            ))
            .child(
                card()
                    .id("chief-desktops")
                    .debug_selector(|| "chief-desktops".into())
                    .flex()
                    .flex_col()
                    .when(empty, |d| {
                        d.child(
                            div()
                                .debug_selector(|| "chief-desktops-empty".into())
                                .px_3()
                                .py_4()
                                .text_size(px(12.))
                                .text_color(content(0.45))
                                .child("No desktop is linked"),
                        )
                    })
                    .children(rows.into_iter().enumerate().map(|(ix, row)| {
                        let seen = row
                            .last_seen
                            .map(|at| format!("last seen {}", age_text(now.saturating_sub(at))))
                            .unwrap_or_else(|| "not seen yet".into());
                        let (id, name) = (row.id.clone(), row.name.clone());
                        div()
                            .id(("chief-desktop", ix))
                            .debug_selector(move || format!("chief-desktop-{ix}"))
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_3()
                            .py_2()
                            .when(ix > 0, |d| d.border_t_1().border_color(content(0.04)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .debug_selector(move || format!("chief-desktop-name-{ix}"))
                                            .truncate()
                                            .text_size(px(13.))
                                            .line_height(px(20.))
                                            .text_color(content(0.9))
                                            .child(row.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .debug_selector(move || format!("chief-desktop-state-{ix}"))
                                            .text_size(px(12.))
                                            .line_height(px(18.))
                                            .text_color(content(0.5))
                                            .child(format!("{}, {seen}", state_text(&row))),
                                    ),
                            )
                            .child({
                                let (queue_id, on) = (row.id.clone(), row.queue_offline);
                                button(
                                    ("chief-desktop-queue", ix),
                                    if on { "Queue offline: on" } else { "Queue offline: off" },
                                )
                                .debug_selector(move || format!("chief-desktop-queue-{ix}"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.monos.update(cx, |monos, cx| {
                                        monos.peer_set_queue_offline(&queue_id, !on, cx)
                                    });
                                }))
                            })
                            .child(
                                button(("chief-desktop-unlink", ix), "Unlink")
                                    .debug_selector(move || format!("chief-desktop-unlink-{ix}"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.desktops.unlinking = Some((id.clone(), name.clone()));
                                        cx.notify();
                                    })),
                            )
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .px_2()
                            .py_1()
                            .when(!empty, |d| d.border_t_1().border_color(content(0.04)))
                            .child(
                                button("chief-desktop-link", "Link a desktop")
                                    .debug_selector(|| "chief-desktop-link".into())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_link_dialog(window, cx)
                                    })),
                            ),
                    ),
            )
            .when_some(notice, |d, notice| {
                d.child(
                    div()
                        .debug_selector(|| "chief-desktops-notice".into())
                        .px_1()
                        .pt_2()
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(content(0.6))
                        .child(notice),
                )
            })
    }

    /// The Link a desktop and Unlink dialogs, over the window.
    pub(super) fn desktops_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let weak = cx.weak_entity();
        let dismiss = move |_: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |this, cx| this.close_desktop_dialogs(cx));
        };
        if let Some(input) = self.desktops.link.clone() {
            // A refused Link ("A sync is running") is shown here: the dialog stays open and covers the card.
            let notice = self.monos.read(cx).peer.notice.clone();
            let card = modal::card()
                .id("chief-link-dialog")
                .debug_selector(|| "chief-link-dialog".into())
                .role(Role::Dialog)
                .aria_label("Link a desktop")
                .child(
                    modal::card_body()
                        .child(modal::title("Link a desktop"))
                        .child(div().mt(px(8.)).child(modal::body(
                            "In the web app, open the other desktop's page and choose \"Allow another desktop to read this one\". It shows a claim ticket once: paste it here. Then confirm this desktop in the other desktop's Settings.",
                        )))
                        .child(
                            div()
                                .debug_selector(|| "chief-link-ticket".into())
                                .mt(px(12.))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(content(0.15))
                                .child(input),
                        )
                        .when_some(notice, |d, notice| {
                            d.child(
                                div()
                                    .debug_selector(|| "chief-link-notice".into())
                                    .mt(px(8.))
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(content(0.6))
                                    .child(notice),
                            )
                        })
                        .child(
                            modal::actions()
                                .child(
                                    modal::ghost_button("chief-link-cancel", "Cancel")
                                        .debug_selector(|| "chief-link-cancel".into())
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.close_desktop_dialogs(cx)
                                        })),
                                )
                                .child(
                                    modal::primary_button("chief-link-confirm", "Link")
                                        .debug_selector(|| "chief-link-confirm".into())
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.submit_link(cx)
                                        })),
                                ),
                        ),
                );
            return Some(
                modal::window_overlay(window, modal::overlay("chief-link", card, dismiss))
                    .into_any_element(),
            );
        }
        let (_, name) = self.desktops.unlinking.clone()?;
        let card = modal::card()
            .id("chief-unlink-dialog")
            .debug_selector(|| "chief-unlink-dialog".into())
            .role(Role::Dialog)
            .aria_label("Unlink a desktop")
            .child(
                modal::card_body()
                    .child(modal::title(format!("Unlink {name}?")))
                    .child(div().mt(px(8.)).child(modal::body(
                        "This desktop forgets the link and stops connecting to it. Revoke the link on the other desktop or in the web app to end it there as well.",
                    )))
                    .child(
                        modal::actions()
                            .child(
                                modal::ghost_button("chief-unlink-cancel", "Cancel")
                                    .debug_selector(|| "chief-unlink-cancel".into())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_desktop_dialogs(cx)
                                    })),
                            )
                            .child(
                                modal::danger_button("chief-unlink-confirm", "Unlink")
                                    .debug_selector(|| "chief-unlink-confirm".into())
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirm_unlink(cx)
                                    })),
                            ),
                    ),
            );
        Some(
            modal::window_overlay(window, modal::overlay("chief-unlink", card, dismiss))
                .into_any_element(),
        )
    }
}
