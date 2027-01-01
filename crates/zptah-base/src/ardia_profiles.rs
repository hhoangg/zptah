//! "New Ardia profile…": the one button and dialog behind every place a profile can be made
//! (Settings > Browser > Ardia profiles, the Slack Dot contact, a Mono's Browser page). It lives
//! here because `zptah-settings` and `zptah-monos` both need it and neither can use the other.
//!
//! Making a profile never selects it: each place keeps the profile it had.
use crate::{
    input::{self, Input},
    popover::{Anchor, popover},
    theme::*,
};
use gpui::{
    Context, Div, Entity, EventEmitter, FocusHandle, Focusable as _, FontWeight, Role, Stateful,
    Subscription, Window, div, prelude::*, px,
};
use monocode_core::mono::browser::ardia::{ArdiaProfile, Readiness};
use std::sync::Arc;

pub const TITLE: &str = "New Ardia profile";
pub const BUTTON: &str = "New Ardia profile…";
pub const HELP: &str =
    "A separate browser profile with its own sign-ins. Nothing is shared with your other profiles.";
/// Above the Mono Browser dialog's settings modal and its selects.
const PRIORITY: usize = 100;

/// Ardia's profiles: the list and the one way to make one. Both block on an `ardia` process, so
/// callers run them off the UI thread.
pub trait ArdiaProfileOps: Send + Sync {
    /// The profiles of the running Ardia.
    fn ardia_profiles(&self) -> Result<Vec<ArdiaProfile>, Readiness>;
    /// Makes a new, separate profile (see `Controller::create_profile`).
    fn ardia_create_profile(&self, name: &str) -> Result<ArdiaProfile, String>;
    /// Opens Ardia in front of the user, who clicked for it.
    fn ardia_open(&self) -> Result<(), String>;
}

/// Why no profile can be made now, given the last list Ardia answered with.
pub fn unavailable(listing: &Result<Vec<ArdiaProfile>, Readiness>) -> Option<String> {
    match listing {
        Ok(_) => None,
        Err(Readiness::NotRunning) => {
            Some("A new profile can be made while Ardia runs. Open Ardia first.".into())
        }
        Err(why) => Some(format!(
            "No new profile can be made. {} {}",
            why.problem(),
            why.fix()
        )),
    }
}

/// The button. It looks disabled unless `ready`; the caller adds the click only then.
pub fn new_profile_button(id: &'static str, ready: bool) -> Stateful<Div> {
    let button = crate::modal::ghost_button(id, BUTTON)
        .debug_selector(move || id.into())
        .border_1()
        .border_color(content(0.1))
        .text_size(px(12.));
    crate::modal::disabled(button, !ready)
}

pub enum NewProfileEvent {
    Created(ArdiaProfile),
    /// Ardia refused or did not answer. It may have made the profile, so lists are read again.
    Failed,
    /// Cancelled.
    Closed,
}

pub struct NewProfileDialog {
    ops: Arc<dyn ArdiaProfileOps>,
    name: Entity<Input>,
    busy: bool,
    error: Option<String>,
    previous_focus: Option<FocusHandle>,
    _submitted: Subscription,
}

impl EventEmitter<NewProfileEvent> for NewProfileDialog {}

impl NewProfileDialog {
    pub fn new(ops: Arc<dyn ArdiaProfileOps>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = cx.new(|cx| {
            let mut input = Input::field("Name", "Name", content(0.35), cx);
            input.set_font_size(13.);
            input
        });
        let submitted = cx.subscribe_in(
            &name,
            window,
            |this, _, _: &input::Submitted, window, cx| this.create(window, cx),
        );
        let previous_focus = window.focused(cx);
        window.focus(&name.focus_handle(cx), cx);
        Self {
            ops,
            name,
            busy: false,
            error: None,
            previous_focus,
            _submitted: submitted,
        }
    }

    /// The Name field (tests type into it).
    pub fn name_field(&self) -> Entity<Input> {
        self.name.clone()
    }

    fn restore_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = &self.previous_focus {
            window.focus(focus, cx);
        }
    }

    /// Nothing can be abandoned while Ardia is making the profile.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy {
            self.restore_focus(window, cx);
            cx.emit(NewProfileEvent::Closed);
        }
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).content.to_string();
        if self.busy || name.trim().is_empty() {
            return;
        }
        self.busy = true;
        self.error = None;
        let ops = self.ops.clone();
        let work = cx
            .background_executor()
            .spawn(async move { ops.ardia_create_profile(&name) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(made) => {
                        this.restore_focus(window, cx);
                        cx.emit(NewProfileEvent::Created(made));
                    }
                    Err(error) => {
                        this.error = Some(error);
                        cx.emit(NewProfileEvent::Failed);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

impl Render for NewProfileDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let busy = self.busy;
        let width = 360f32.min(window.viewport_size().width.as_f32() - 24.);
        let weak = cx.weak_entity();
        let cancel = crate::modal::disabled(
            crate::modal::ghost_button("ardia-new-profile-cancel", "Cancel")
                .debug_selector(|| "ardia-new-profile-cancel".into()),
            busy,
        )
        .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)));
        let create = crate::modal::disabled(
            crate::modal::primary_button(
                "ardia-new-profile-create",
                if busy { "Creating…" } else { "Create" },
            )
            .debug_selector(|| "ardia-new-profile-create".into()),
            busy,
        )
        .on_click(cx.listener(|this, _, window, cx| this.create(window, cx)));
        div()
            .absolute()
            .size_full()
            .child(crate::modal::barrier(
                "ardia-new-profile-barrier",
                PRIORITY,
                window,
            ))
            .child(
                popover("ardia-new-profile-modal", Anchor::Center)
                    .modal_surface(true)
                    .width(width)
                    .gap(0.)
                    .priority(PRIORITY)
                    .on_dismiss(move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.close(window, cx));
                    })
                    .child(
                        div()
                            .id("ardia-new-profile-dialog")
                            .debug_selector(|| "ardia-new-profile-dialog".into())
                            .role(Role::Dialog)
                            .aria_label(TITLE)
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(content(1.))
                                    .child(TITLE),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .line_height(px(18.))
                                    .text_color(content(0.6))
                                    .child(HELP),
                            )
                            .child(
                                div()
                                    .h(px(30.))
                                    .px_2()
                                    .flex()
                                    .items_center()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(content(0.1))
                                    .child(self.name.clone()),
                            )
                            .children(self.error.clone().map(|error| {
                                crate::cloud_dialog_ui::alert("ardia-new-profile-error", error)
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .gap_2()
                                    .child(cancel)
                                    .child(create),
                            ),
                    ),
            )
    }
}
