//! Settings > Vault: the zptah Vault (`monocode_core::mono::vault`), one store of secrets for the
//! whole app that every Mono can use. One row per entry (name, site, username, note, last change)
//! with its value hidden, plus Add, Edit, Delete and Reveal.
//!
//! Every vault call runs on the background executor. A value lives only in the masked input until
//! Save hands it to the store, and the input is emptied after a save, on Cancel and when the page
//! is left. Reveal and Copy read a value back only after the user confirms in the shared modal; the value
//! is hidden again by Hide, by leaving the page and when Settings closes. A value is never put in
//! an error, a log line or a debug string (`Secret` prints `Secret(***)`). Copy, Export and Import
//! live in `transfer_ui`.
use crate::{
    cloud_dialog_ui::{field_box, labelled},
    input::{self, Input},
    runtime::{Database, locked},
    settings::{
        SettingsView,
        widgets::{note, primary_button, secondary_button},
    },
    theme::*,
};
use gpui::{
    AnyElement, Context, Entity, Focusable, FontWeight, Role, SharedString, Subscription, Task,
    Window, div, prelude::*, px,
};
use monocode_core::{
    git_credentials::Secret,
    mono::vault::{EntryChange, EntryMeta, NewEntry, Vault},
};

pub(in crate::settings) mod transfer_ui;
use transfer_ui::{TransferKind, TransferState};

const NO_STORE: &str = "The vault needs the zptah database, which is not available here.";
const EMPTY: &str = "No entries yet. Add a password, a code or another secret for your Monos.";
const HIDDEN: &str = "••••••••";

pub(in crate::settings) enum VaultList {
    Idle,
    Loading,
    Ready(Vec<EntryMeta>),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::settings) enum VaultForm {
    Add,
    /// Edits the entry `id`; an empty value keeps the stored one.
    Edit {
        id: String,
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::settings) enum VaultConfirm {
    Reveal {
        id: String,
        name: String,
    },
    /// Copy puts the value on the system clipboard, which other apps can read, so it asks first.
    Copy {
        id: String,
        name: String,
    },
    Delete {
        id: String,
        name: String,
    },
    /// Export reads every value, so it asks first, like Reveal.
    Export,
}

pub(in crate::settings) struct VaultInputs {
    pub(in crate::settings) name: Entity<Input>,
    pub(in crate::settings) origin: Entity<Input>,
    pub(in crate::settings) username: Entity<Input>,
    pub(in crate::settings) value: Entity<Input>,
    pub(in crate::settings) note: Entity<Input>,
    _subscriptions: Vec<Subscription>,
}

pub(in crate::settings) struct VaultState {
    pub(in crate::settings) list: VaultList,
    /// Counts loads so a slow answer to an older one is dropped.
    generation: u64,
    task: Option<Task<()>>,
    pub(in crate::settings) form: Option<VaultForm>,
    pub(in crate::settings) form_error: Option<String>,
    pub(in crate::settings) inputs: Option<VaultInputs>,
    /// The Reveal or Delete waiting for the user's answer in the modal.
    pub(in crate::settings) confirm: Option<VaultConfirm>,
    /// The one value on show, by entry id. Wiped on drop.
    pub(in crate::settings) revealed: Option<(String, Secret)>,
    /// The selectable, wrapping text that shows `revealed`; emptied whenever it is hidden.
    pub(in crate::settings) revealed_view: Option<Entity<Input>>,
    pub(in crate::settings) transfer: TransferState,
    /// Why the last Reveal or Delete failed.
    pub(in crate::settings) error: Option<String>,
    /// Counts leaves of the page: a result from an older epoch shows nothing.
    epoch: u64,
    /// A save, reveal or delete is running; every entry point waits for it.
    pub(in crate::settings) busy: bool,
    action: Option<Task<()>>,
}

impl Default for VaultState {
    fn default() -> Self {
        Self {
            list: VaultList::Idle,
            generation: 0,
            task: None,
            form: None,
            form_error: None,
            inputs: None,
            confirm: None,
            revealed: None,
            revealed_view: None,
            transfer: TransferState::default(),
            error: None,
            epoch: 0,
            busy: false,
            action: None,
        }
    }
}

/// The vault of the store, found under its lock (released before the vault call).
fn vault_of(store: &Database) -> Result<Vault, String> {
    Vault::for_store(&*locked(store)?)
}

/// What a Save does, read from the form on the UI thread.
enum Save {
    Add(NewEntry),
    Edit(String, EntryChange),
}

impl SettingsView {
    fn vault_store(&self) -> Option<Database> {
        self.ctx.store.as_ref().map(|handle| handle.0.clone())
    }

    /// Reads the entries (metadata only) on a worker thread.
    pub(in crate::settings) fn refresh_vault(&mut self, cx: &mut Context<Self>) {
        self.vault.generation += 1;
        let generation = self.vault.generation;
        let Some(store) = self.vault_store() else {
            self.vault.list = VaultList::Idle;
            self.vault.task = None;
            cx.notify();
            return;
        };
        if !matches!(self.vault.list, VaultList::Ready(_)) {
            self.vault.list = VaultList::Loading;
        }
        let work = cx
            .background_executor()
            .spawn(async move { vault_of(&store)?.list() });
        self.vault.task = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.vault.generation != generation {
                    return;
                }
                this.vault.list = match result {
                    Ok(entries) => VaultList::Ready(entries),
                    Err(error) => VaultList::Failed(error),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Shows `value` (or nothing) in full, in selectable wrapping text. Every change of
    /// `vault.revealed` goes through here so the text never outlives the value.
    fn set_revealed(&mut self, value: Option<(String, Secret)>, cx: &mut Context<Self>) {
        let text = value
            .as_ref()
            .map(|(_, value)| value.as_str().to_owned())
            .unwrap_or_default();
        self.vault.revealed = value;
        // A new input each time, so a hidden value is not left in the old one's undo history.
        self.vault.revealed_view = (!text.is_empty()).then(|| {
            cx.new(|cx| {
                let mut input = Input::read_only_text("Value", cx);
                input.set_text(text, cx);
                input
            })
        });
    }

    /// Leaving the page hides a revealed value and drops what was typed and any open dialog.
    pub(in crate::settings) fn leave_vault(&mut self, cx: &mut Context<Self>) {
        self.vault.epoch += 1;
        self.set_revealed(None, cx);
        self.vault.transfer.notice = None;
        self.close_vault_transfer(cx);
        self.vault.confirm = None;
        self.vault.form = None;
        self.vault.form_error = None;
        self.vault.error = None;
        self.clear_vault_inputs(cx);
    }

    /// The form's inputs, made on first use.
    fn vault_inputs(&mut self, cx: &mut Context<Self>) -> [Entity<Input>; 5] {
        if self.vault.inputs.is_none() {
            let field = |label: &str, placeholder: &str, cx: &mut Context<Self>| {
                let (label, placeholder) = (label.to_owned(), placeholder.to_owned());
                cx.new(|cx| {
                    let mut input = Input::field(label, placeholder, content(0.35), cx);
                    input.set_font_size(13.);
                    input
                })
            };
            let name = field("Name", "Shop login", cx);
            let origin = field("Site", "https://shop.example (optional)", cx);
            let username = field("Username", "Optional", cx);
            let value = field("Value", "The password, code or secret", cx);
            value.update(cx, |input, _| input.set_secret(true));
            let note = field("Note", "Optional", cx);
            let subscriptions = [&name, &origin, &username, &value, &note]
                .into_iter()
                .map(|input| {
                    cx.subscribe(input, |this, _, _: &input::Submitted, cx| {
                        this.vault_save(cx)
                    })
                })
                .collect();
            self.vault.inputs = Some(VaultInputs {
                name,
                origin,
                username,
                value,
                note,
                _subscriptions: subscriptions,
            });
        }
        let inputs = self.vault.inputs.as_ref().expect("made above");
        [
            inputs.name.clone(),
            inputs.origin.clone(),
            inputs.username.clone(),
            inputs.value.clone(),
            inputs.note.clone(),
        ]
    }

    fn clear_vault_inputs(&mut self, cx: &mut Context<Self>) {
        if let Some(inputs) = &self.vault.inputs {
            for input in [
                &inputs.name,
                &inputs.origin,
                &inputs.username,
                &inputs.value,
                &inputs.note,
            ] {
                input.update(cx, |input, cx| input.set_text(String::new(), cx));
            }
        }
    }

    /// Opens Add, or Edit of `entry` with its fields filled in (never its value).
    pub(in crate::settings) fn open_vault_form(
        &mut self,
        entry: Option<EntryMeta>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vault.busy {
            return;
        }
        let [name, origin, username, _, note] = self.vault_inputs(cx);
        self.clear_vault_inputs(cx);
        self.vault.form = Some(match &entry {
            Some(entry) => {
                for (input, text) in [
                    (&name, &entry.name),
                    (&origin, &entry.origin),
                    (&username, &entry.username),
                    (&note, &entry.note),
                ] {
                    input.update(cx, |input, cx| input.set_text(text.clone(), cx));
                }
                VaultForm::Edit {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                }
            }
            None => VaultForm::Add,
        });
        window.focus(&name.focus_handle(cx), cx);
        self.vault.form_error = None;
        self.vault.confirm = None;
        cx.notify();
    }

    pub(in crate::settings) fn close_vault_form(&mut self, cx: &mut Context<Self>) {
        if self.vault.busy {
            return;
        }
        self.vault.form = None;
        self.vault.form_error = None;
        self.clear_vault_inputs(cx);
        cx.notify();
    }

    /// Add or Edit: saves on a worker thread, then empties the form.
    pub(in crate::settings) fn vault_save(&mut self, cx: &mut Context<Self>) {
        if self.vault.busy {
            return;
        }
        let Some(form) = self.vault.form.clone() else {
            return;
        };
        let Some(store) = self.vault_store() else {
            self.vault.form_error = Some(NO_STORE.into());
            cx.notify();
            return;
        };
        let Some(inputs) = &self.vault.inputs else {
            return;
        };
        let text = |input: &Entity<Input>| input.read(cx).content.to_string();
        let (name, origin, username, note) = (
            text(&inputs.name),
            text(&inputs.origin),
            text(&inputs.username),
            text(&inputs.note),
        );
        let value = Secret::new(text(&inputs.value));
        let save = match form {
            VaultForm::Add => Save::Add(NewEntry {
                name,
                origin,
                username,
                note,
                value,
            }),
            VaultForm::Edit { id, .. } => Save::Edit(
                id,
                EntryChange {
                    name: Some(name),
                    origin: Some(origin),
                    username: Some(username),
                    note: Some(note),
                    // An empty value keeps the stored one.
                    value: (!value.as_str().is_empty()).then_some(value),
                },
            ),
        };
        self.vault.busy = true;
        self.vault.form_error = None;
        let epoch = self.vault.epoch;
        let work = cx.background_executor().spawn(async move {
            let vault = vault_of(&store)?;
            match save {
                Save::Add(entry) => vault.add(entry),
                Save::Edit(id, change) => vault.update(&id, change),
            }
        });
        self.vault.action = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.vault.busy = false;
                if this.vault.epoch == epoch {
                    match result {
                        Ok(saved) => {
                            this.vault.form = None;
                            this.clear_vault_inputs(cx);
                            // A new value replaces any revealed copy of the old one.
                            if this
                                .vault
                                .revealed
                                .as_ref()
                                .is_some_and(|(id, _)| *id == saved.id)
                            {
                                this.set_revealed(None, cx);
                            }
                        }
                        Err(error) => this.vault.form_error = Some(error),
                    }
                }
                this.refresh_vault(cx);
            });
        }));
        cx.notify();
    }

    /// Reveal and Delete wait for the user's answer in the confirm modal.
    pub(in crate::settings) fn ask_vault(&mut self, confirm: VaultConfirm, cx: &mut Context<Self>) {
        if self.vault.busy {
            return;
        }
        self.vault.error = None;
        self.vault.transfer.notice = None;
        self.vault.confirm = Some(confirm);
        cx.notify();
    }

    fn dismiss_vault_confirm(&mut self, cx: &mut Context<Self>) {
        self.vault.confirm = None;
        cx.notify();
    }

    pub(in crate::settings) fn hide_vault_value(&mut self, cx: &mut Context<Self>) {
        self.set_revealed(None, cx);
        cx.notify();
    }

    /// The user confirmed: reveals or deletes on a worker thread.
    pub(in crate::settings) fn vault_confirmed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vault.busy {
            return;
        }
        let Some(confirm) = self.vault.confirm.take() else {
            return;
        };
        if confirm == VaultConfirm::Export {
            self.open_vault_transfer(TransferKind::Export, window, cx);
            return;
        }
        if let VaultConfirm::Copy { id, .. } = confirm {
            self.vault_copy(id, cx);
            return;
        }
        let Some(store) = self.vault_store() else {
            self.vault.error = Some(NO_STORE.into());
            cx.notify();
            return;
        };
        self.vault.busy = true;
        let epoch = self.vault.epoch;
        match confirm {
            VaultConfirm::Export => unreachable!("handled above"),
            VaultConfirm::Copy { .. } => unreachable!("handled above"),
            VaultConfirm::Reveal { id, .. } => {
                let asked = id.clone();
                let work = cx
                    .background_executor()
                    .spawn(async move { vault_of(&store)?.reveal(&asked).map(|(_, value)| value) });
                self.vault.action = Some(cx.spawn(async move |this, cx| {
                    let result = work.await;
                    let _ = this.update(cx, |this, cx| {
                        this.vault.busy = false;
                        // A value that comes back after the page was left is dropped unseen.
                        if this.vault.epoch == epoch {
                            match result {
                                Ok(value) => this.set_revealed(Some((id, value)), cx),
                                Err(error) => this.vault.error = Some(error),
                            }
                        }
                        cx.notify();
                    });
                }));
            }
            VaultConfirm::Delete { id, .. } => {
                let asked = id.clone();
                let work = cx
                    .background_executor()
                    .spawn(async move { vault_of(&store)?.remove(&asked) });
                self.vault.action = Some(cx.spawn(async move |this, cx| {
                    let result = work.await;
                    let _ = this.update(cx, |this, cx| {
                        this.vault.busy = false;
                        if this
                            .vault
                            .revealed
                            .as_ref()
                            .is_some_and(|(shown, _)| *shown == id)
                        {
                            this.set_revealed(None, cx);
                        }
                        if this.vault.epoch == epoch
                            && let Err(error) = result
                        {
                            this.vault.error = Some(error);
                        }
                        this.refresh_vault(cx);
                    });
                }));
            }
        }
        cx.notify();
    }

    pub(super) fn vault_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let busy = self.vault.busy;
        let can_add = self.vault_store().is_some() && self.vault.form.is_none() && !busy;
        let add = secondary_button("settings-vault-add", "Add entry", false, !can_add)
            .debug_selector(|| "settings-vault-add".into())
            .child("Add entry")
            .when(can_add, |d| {
                d.on_click(
                    cx.listener(|this, _, window, cx| this.open_vault_form(None, window, cx)),
                )
            })
            .into_any_element();
        let has_entries =
            matches!(&self.vault.list, VaultList::Ready(entries) if !entries.is_empty());
        let can_move = self.vault_store().is_some() && !busy;
        let export = secondary_button(
            "settings-vault-export",
            "Export entries…",
            false,
            !can_move || !has_entries,
        )
        .debug_selector(|| "settings-vault-export".into())
        .child("Export entries…")
        .when(can_move && has_entries, |d| {
            d.on_click(cx.listener(|this, _, _, cx| this.ask_vault(VaultConfirm::Export, cx)))
        })
        .into_any_element();
        let import = secondary_button("settings-vault-import", "Import…", false, !can_move)
            .debug_selector(|| "settings-vault-import".into())
            .child("Import…")
            .when(can_move, |d| {
                d.on_click(cx.listener(|this, _, window, cx| {
                    this.open_vault_transfer(TransferKind::Import, window, cx)
                }))
            })
            .into_any_element();
        let add = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap_2()
            .child(add)
            .child(export)
            .child(import)
            .into_any_element();
        let mut rows: Vec<AnyElement> = Vec::new();
        match &self.vault.list {
            VaultList::Idle => rows.push(note(NO_STORE)),
            VaultList::Loading => rows.push(note("Reading the vault...")),
            VaultList::Failed(error) => rows.push(error_line("settings-vault-load-error", error)),
            VaultList::Ready(entries) if entries.is_empty() => rows.push(note(EMPTY)),
            VaultList::Ready(_) => {}
        }
        if let VaultList::Ready(entries) = &self.vault.list {
            let entries = entries.clone();
            for (ix, entry) in entries.into_iter().enumerate() {
                rows.push(self.vault_row(ix, entry, busy, cx));
            }
        }
        if let Some(error) = self.vault.error.clone() {
            rows.push(error_line("settings-vault-error", &error));
        }
        if let Some(message) = self.vault.transfer.notice.clone() {
            rows.push(note(message));
        }
        let mut page = vec![self.group(
            Some("vault-entries"),
            true,
            "Entries",
            Some("Values stay encrypted on this computer and are never shown to a Mono.".into()),
            Some(add),
            rows,
        )];
        if let Some(form) = self.vault_form(cx) {
            page.push(form);
        }
        if let Some(form) = self.vault_transfer_form(cx) {
            page.push(form);
        }
        page
    }

    fn vault_row(
        &mut self,
        ix: usize,
        entry: EntryMeta,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selector = format!("settings-vault-row-{ix}");
        let revealed = self
            .vault
            .revealed
            .as_ref()
            .is_some_and(|(id, _)| *id == entry.id);
        let shown = self.vault.revealed_view.clone().filter(|_| revealed);
        let details = [entry.origin.as_str(), entry.username.as_str()]
            .into_iter()
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let updated = format!(
            "Updated {}",
            super::cloud_docker::expiry_label(Some(entry.updated_at.max(0) as u64))
        );
        let value_selector = format!("settings-vault-value-{ix}");
        let reveal_selector = format!("settings-vault-reveal-{ix}");
        let copy_selector = format!("settings-vault-copy-{ix}");
        let edit_selector = format!("settings-vault-edit-{ix}");
        let delete_selector = format!("settings-vault-delete-{ix}");
        let reveal_label = if revealed { "Hide" } else { "Reveal" };
        let ask = VaultConfirm::Reveal {
            id: entry.id.clone(),
            name: entry.name.clone(),
        };
        let copy_ask = VaultConfirm::Copy {
            id: entry.id.clone(),
            name: entry.name.clone(),
        };
        let delete = VaultConfirm::Delete {
            id: entry.id.clone(),
            name: entry.name.clone(),
        };
        let edit = entry.clone();
        div()
            .id(SharedString::from(selector.clone()))
            .debug_selector(move || selector.clone())
            .role(Role::ListItem)
            .aria_label(entry.name.clone())
            .px_4()
            .py(px(10.))
            .border_t_1()
            .border_color(content(0.05))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(entry.name.clone()),
                    )
                    .when(!details.is_empty(), |d| {
                        d.child(
                            div()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(content(0.55))
                                .child(details),
                        )
                    })
                    .when(!entry.note.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(content(0.45))
                                .child(entry.note.clone()),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(content(0.4))
                            .child(updated),
                    ),
            )
            .when(!revealed, |d| {
                let hidden_selector = value_selector.clone();
                d.child(
                    div()
                        .id(SharedString::from(hidden_selector.clone()))
                        .debug_selector(move || hidden_selector.clone())
                        .w(px(160.))
                        .text_size(px(12.))
                        .text_color(content(0.45))
                        .child(HIDDEN),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        secondary_button(
                            SharedString::from(reveal_selector.clone()),
                            reveal_label,
                            false,
                            busy,
                        )
                        .debug_selector(move || reveal_selector.clone())
                        .child(reveal_label)
                        .when(!busy, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                if revealed {
                                    this.hide_vault_value(cx);
                                } else {
                                    this.ask_vault(ask.clone(), cx);
                                }
                            }))
                        }),
                    )
                    .child(
                        secondary_button(
                            SharedString::from(copy_selector.clone()),
                            "Copy",
                            false,
                            busy,
                        )
                        .debug_selector(move || copy_selector.clone())
                        .child("Copy")
                        .when(!busy, |d| {
                            d.on_click(cx.listener(move |this, _, _, cx| {
                                this.ask_vault(copy_ask.clone(), cx)
                            }))
                        }),
                    )
                    .child(
                        secondary_button(
                            SharedString::from(edit_selector.clone()),
                            "Edit",
                            false,
                            busy,
                        )
                        .debug_selector(move || edit_selector.clone())
                        .child("Edit")
                        .when(!busy, |d| {
                            d.on_click(cx.listener(move |this, _, window, cx| {
                                this.open_vault_form(Some(edit.clone()), window, cx)
                            }))
                        }),
                    )
                    .child(
                        secondary_button(
                            SharedString::from(delete_selector.clone()),
                            "Delete",
                            true,
                            busy,
                        )
                        .debug_selector(move || delete_selector.clone())
                        .child("Delete")
                        .when(!busy, |d| {
                            d.on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.ask_vault(delete.clone(), cx)
                                }),
                            )
                        }),
                    ),
            )
            .children(shown.map(|view| {
                // The whole value, wrapping and selectable, on its own line.
                div()
                    .id(SharedString::from(value_selector.clone()))
                    .debug_selector(move || value_selector.clone())
                    .w_full()
                    .min_w_0()
                    .child(view)
            }))
            .into_any_element()
    }

    fn vault_form(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let form = self.vault.form.clone()?;
        let busy = self.vault.busy;
        let error = self.vault.form_error.clone();
        let [name, origin, username, value, note_input] = self.vault_inputs(cx);
        let (title, value_label) = match &form {
            VaultForm::Add => ("Add entry".to_owned(), "Value"),
            VaultForm::Edit { name, .. } => (
                format!("Edit {name}"),
                "New value (leave empty to keep the current one)",
            ),
        };
        let save_label = if busy { "Saving..." } else { "Save" };
        Some(
            div()
                .id("settings-vault-form")
                .debug_selector(|| "settings-vault-form".into())
                .role(Role::Group)
                .aria_label(title.clone())
                .mt_4()
                .rounded_xl()
                .border_1()
                .border_color(content(0.1))
                .bg(content(0.03))
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(labelled("Name").child(field_box("settings-vault-form-name", &name)))
                .child(
                    labelled("Site (optional)")
                        .child(field_box("settings-vault-form-origin", &origin))
                        .child(form_hint(
                            "Monos type the value only on this site. Without a site, no Mono can type it.",
                        )),
                )
                .child(
                    labelled("Username (optional)")
                        .child(field_box("settings-vault-form-username", &username)),
                )
                .child(labelled(value_label).child(field_box("settings-vault-form-value", &value)))
                .child(
                    labelled("Note (optional)")
                        .child(field_box("settings-vault-form-note", &note_input))
                        .child(form_hint(
                            "Every Mono can read the note: never put a secret or a recovery code in it.",
                        )),
                )
                .children(error.map(|error| error_line("settings-vault-form-error", &error)))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            secondary_button("settings-vault-form-cancel", "Cancel", false, busy)
                                .debug_selector(|| "settings-vault-form-cancel".into())
                                .child("Cancel")
                                .when(!busy, |d| {
                                    d.on_click(
                                        cx.listener(|this, _, _, cx| this.close_vault_form(cx)),
                                    )
                                }),
                        )
                        .child(
                            primary_button("settings-vault-form-save", save_label, busy)
                                .debug_selector(|| "settings-vault-form-save".into())
                                .child(save_label)
                                .when(!busy, |d| {
                                    d.on_click(cx.listener(|this, _, _, cx| this.vault_save(cx)))
                                }),
                        ),
                )
                .into_any_element(),
        )
    }

    /// The Reveal or Delete confirmation, drawn over the window by the shared modal. Cancel (or a
    /// press on the scrim) changes nothing.
    pub(in crate::settings) fn vault_overlay(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.section != crate::settings::Section::Vault {
            return None;
        }
        let confirm = self.vault.confirm.clone()?;
        let (title, body, label, danger) = match &confirm {
            VaultConfirm::Reveal { name, .. } => (
                format!("Reveal {name}?"),
                "The value shows on this screen until you hide it or leave the page. Make sure no one is looking.",
                "Reveal",
                false,
            ),
            VaultConfirm::Copy { name, .. } => (
                format!("Copy {name}?"),
                "The value goes on the clipboard, where other apps can read it, and is cleared after 30 seconds. On Linux the clear waits for a zptah window to have focus. Text you select and copy yourself is not cleared.",
                "Copy",
                false,
            ),
            VaultConfirm::Export => (
                "Export all entries?".to_owned(),
                "Every value is read and written to a file, sealed with a passphrase you choose. Anyone with the file and the passphrase can read your entries.",
                "Continue",
                false,
            ),
            VaultConfirm::Delete { name, .. } => (
                format!("Delete {name}?"),
                "Monos can no longer use this entry. This cannot be undone.",
                "Delete",
                true,
            ),
        };
        let close = {
            let weak = cx.weak_entity();
            move |_: &mut Window, cx: &mut gpui::App| {
                let _ = weak.update(cx, |this, cx| this.dismiss_vault_confirm(cx));
            }
        };
        let on_cancel = close.clone();
        let ok = if danger {
            crate::modal::danger_button("settings-vault-confirm-ok", label)
        } else {
            crate::modal::primary_button("settings-vault-confirm-ok", label)
        };
        let footer = crate::modal::actions()
            .child(
                crate::modal::ghost_button("settings-vault-confirm-cancel", "Cancel")
                    .debug_selector(|| "settings-vault-confirm-cancel".into())
                    .cursor_pointer()
                    .on_click(move |_, window, cx| on_cancel(window, cx)),
            )
            .child(
                ok.debug_selector(|| "settings-vault-confirm-ok".into())
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| this.vault_confirmed(window, cx))),
            );
        let card = crate::modal::card()
            .id("settings-vault-confirm")
            .debug_selector(|| "settings-vault-confirm".into())
            .role(Role::Dialog)
            .aria_label(title.clone())
            .w(px(420.))
            .max_w_full()
            .child(
                crate::modal::card_body()
                    .child(crate::modal::title(title))
                    .child(div().mt(px(8.)).child(crate::modal::body(body)))
                    .child(footer),
            );
        Some(
            crate::modal::window_overlay(
                window,
                crate::modal::overlay("settings-vault-confirm", card, move |window, cx| {
                    close(window, cx)
                }),
            )
            .into_any_element(),
        )
    }
}

fn error_line(id: &'static str, error: &str) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Alert)
        .px_4()
        .py(px(10.))
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(danger_color())
        .child(error.to_owned())
        .into_any_element()
}

/// A short grey line under a form field.
fn form_hint(text: &'static str) -> gpui::Div {
    div()
        .text_size(px(11.))
        .text_color(content(0.5))
        .child(text)
}
