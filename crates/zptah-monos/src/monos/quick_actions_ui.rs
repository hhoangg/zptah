//! Mono actions (`mono::quick_actions`): one-click buttons for operations the user repeats with a
//! Mono. Settings > Actions defines them (name, prompt template), the Overview runs them, and a
//! paired device runs them through `mono.runAction`. A run is the user's message in the Mono's
//! chat.
use super::panels::{button, card, heading, setting};
use super::*;
use monocode_core::mono::quick_actions::{self, QuickAction};

const NAME_FIELD: &str = "quick-action-name";
const PROMPT_FIELD: &str = "quick-action-prompt";

impl Monos {
    /// Sends action `action` of Mono `id` to its chat as the user's message. The id of the
    /// message.
    pub fn run_quick_action(
        &mut self,
        id: &str,
        action: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let mono = self.roster.get(id).ok_or("Mono is no longer available")?;
        let quick = mono
            .quick_actions
            .iter()
            .find(|a| a.id == action)
            .cloned()
            .ok_or("This action no longer exists")?;
        let busy = !mono.outbox.is_empty()
            || self.inflight.contains_key(id)
            || self.chats.get(id).is_some_and(|chat| chat.read(cx).busy);
        if busy {
            return Err(quick_actions::BUSY.into());
        }
        let now = chrono::Local::now();
        let prompt = quick_actions::expand(
            &quick.prompt,
            &mono.label(),
            &now.format("%Y-%m-%d").to_string(),
            &now.format("%H:%M").to_string(),
        );
        let text = quick_actions::message(&quick, &prompt);
        let message = monocode_core::mono::new_id();
        self.send_as_user_with(id, message, text, Vec::new(), cx)
    }

    fn run_quick_action_now(&mut self, id: &str, action: &str, cx: &mut Context<Self>) {
        self.quick_error = self.run_quick_action(id, action, cx).err();
        cx.notify();
    }

    /// Adds the action in the form, or saves the one being edited.
    fn save_quick_action(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active.clone() else {
            return;
        };
        let text = |this: &Self, key: &str, cx: &Context<Self>| {
            this.fields
                .get(key)
                .map(|f| f.read(cx).content.to_string())
                .unwrap_or_default()
        };
        let name = text(self, NAME_FIELD, cx);
        let prompt = text(self, PROMPT_FIELD, cx);
        let Some(mono) = self.roster.get_mut(&id) else {
            return;
        };
        let checked = quick_actions::check(&name, &prompt);
        let result = checked.and_then(|(name, prompt)| {
            match &self.quick_editing {
                Some(editing) => {
                    let action = mono
                        .quick_actions
                        .iter_mut()
                        .find(|a| &a.id == editing)
                        .ok_or("This action no longer exists")?;
                    action.name = name;
                    action.prompt = prompt;
                }
                None if mono.quick_actions.len() >= quick_actions::MAX => {
                    return Err(format!("At most {} actions per Mono", quick_actions::MAX));
                }
                None => mono.quick_actions.push(quick_actions::new(name, prompt)),
            }
            Ok(())
        });
        match result {
            Ok(()) => {
                self.save(cx);
                self.reset_quick_form(cx);
            }
            Err(error) => self.quick_error = Some(error),
        }
        cx.notify();
    }

    fn reset_quick_form(&mut self, cx: &mut Context<Self>) {
        self.quick_editing = None;
        self.quick_error = None;
        for key in [NAME_FIELD, PROMPT_FIELD] {
            if let Some(field) = self.fields.get(key).cloned() {
                field.update(cx, |f, cx| f.set_text(String::new(), cx));
            }
        }
    }

    fn edit_quick_action(&mut self, action: &QuickAction, cx: &mut Context<Self>) {
        self.quick_editing = Some(action.id.clone());
        self.quick_error = None;
        for (key, label, text, multi) in [
            (NAME_FIELD, "Name", action.name.clone(), false),
            (PROMPT_FIELD, "Prompt", action.prompt.clone(), true),
        ] {
            let field = self.field(key, label, String::new(), multi, cx);
            field.update(cx, |f, cx| f.set_text(text, cx));
        }
        cx.notify();
    }

    fn remove_quick_action(&mut self, action: &str, cx: &mut Context<Self>) {
        let Some(id) = self.active.clone() else {
            return;
        };
        if let Some(mono) = self.roster.get_mut(&id) {
            mono.quick_actions.retain(|a| a.id != action);
        }
        if self.quick_editing.as_deref() == Some(action) {
            self.reset_quick_form(cx);
        }
        self.save(cx);
        cx.notify();
    }

    /// The Overview's row of action buttons; nothing when the Mono has none.
    pub(super) fn quick_actions_row(
        &mut self,
        mono: &Mono,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if mono.quick_actions.is_empty() {
            return None;
        }
        let buttons = mono.quick_actions.iter().enumerate().map(|(index, a)| {
            let id = mono.id.clone();
            let action = a.id.clone();
            button(("quick-action-run", index), a.name.clone())
                .debug_selector(move || format!("quick-action-run-{index}"))
                .border_1()
                .border_color(content(0.08))
                .child(icon("zap", 12.).text_color(content(0.5)))
                .on_click(
                    cx.listener(move |this, _, _, cx| this.run_quick_action_now(&id, &action, cx)),
                )
        });
        Some(
            div()
                .id("mono-quick-actions")
                .debug_selector(|| "mono-quick-actions".into())
                .px_3()
                .pt_2()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().flex().flex_wrap().gap_1().children(buttons))
                .children(self.quick_error.clone().map(|error| {
                    div()
                        .text_size(px(12.))
                        .text_color(content(0.6))
                        .child(error)
                }))
                .into_any_element(),
        )
    }

    pub(super) fn quick_actions_page(&mut self, mono: &Mono, cx: &mut Context<Self>) -> AnyElement {
        let mut list = card();
        for (index, action) in mono.quick_actions.iter().enumerate() {
            let preview: String = action.prompt.chars().take(120).collect();
            let (run_id, run, edit, remove) = (
                mono.id.clone(),
                action.id.clone(),
                action.clone(),
                action.id.clone(),
            );
            let controls = div()
                .flex()
                .items_center()
                .gap_1()
                .child(button(("quick-action-page-run", index), "Run").on_click(
                    cx.listener(move |this, _, _, cx| this.run_quick_action_now(&run_id, &run, cx)),
                ))
                .child(
                    button(("quick-action-edit", index), "Edit")
                        .debug_selector(move || format!("quick-action-edit-{index}"))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.edit_quick_action(&edit, cx)),
                        ),
                )
                .child(
                    button(("quick-action-remove", index), "Remove")
                        .debug_selector(move || format!("quick-action-remove-{index}"))
                        .on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.remove_quick_action(&remove, cx)
                            }),
                        ),
                )
                .into_any_element();
            list = list.child(
                setting(&action.name, Some(&preview), controls)
                    .when(index > 0, |d| d.border_t_1().border_color(content(0.04))),
            );
        }
        if mono.quick_actions.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .py_2()
                    .text_size(px(12.))
                    .text_color(content(0.55))
                    .child("No actions yet."),
            );
        }

        let name = self.field(NAME_FIELD, "Name", String::new(), false, cx);
        let prompt = self.field(PROMPT_FIELD, "Prompt", String::new(), true, cx);
        let editing = self.quick_editing.is_some();
        let room = editing || mono.quick_actions.len() < quick_actions::MAX;
        let form = card().child(
            div()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(name)
                .child(div().h(px(120.)).child(prompt))
                .children(self.quick_error.clone().map(|error| {
                    div()
                        .text_size(px(12.))
                        .text_color(content(0.6))
                        .child(error)
                }))
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .child(
                            button("quick-action-save", if editing { "Save" } else { "Add" })
                                .debug_selector(|| "quick-action-save".into())
                                .when(!room, |d| d.opacity(0.4))
                                .on_click(cx.listener(|this, _, _, cx| this.save_quick_action(cx))),
                        )
                        .when(editing, |d| {
                            d.child(
                                button("quick-action-cancel", "Cancel").on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.reset_quick_form(cx);
                                        cx.notify();
                                    },
                                )),
                            )
                        }),
                ),
        );

        div()
            .id("mono-quick-actions-page")
            .debug_selector(|| "mono-quick-actions-page".into())
            .child(heading(
                "Actions",
                Some("One-click buttons for things you ask this Mono often. Each sends its prompt to the Mono's chat as your message; run them from the Overview or the web app. {{date}}, {{time}} and {{mono}} are filled in when it runs."),
            ))
            .child(list)
            .child(heading(
                if editing { "Edit action" } else { "New action" },
                Some("The hard rules always hold: an action that would merge, force-push or delete still asks you first."),
            ))
            .child(form)
            .into_any_element()
    }
}
