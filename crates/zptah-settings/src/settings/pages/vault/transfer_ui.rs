//! Settings > Vault: Copy (clipboard cleared after 30 s, retried if the system drops it) and Export / Import of entries to a
//! passphrase-encrypted file. Both are owner-only desktop UI: no app action, tool or log can reach
//! them, and no value or passphrase is ever put in a message, a log line or a debug string.
use super::*;
use gpui::{App, ClipboardItem};
use monocode_core::mono::vault::transfer;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How long a copied value stays on the clipboard.
pub(in crate::settings) const CLIPBOARD_CLEAR_AFTER: Duration = Duration::from_secs(30);
/// Counts copies: only the latest copy's timer may clear the clipboard.
static COPIES: AtomicU64 = AtomicU64::new(0);
const EXPORT_FILE: &str = "zptah-vault-export.json";

/// The clipboard is cleared only while it still holds the copied value, so something the user
/// copied since is never wiped.
pub(in crate::settings) fn should_clear(current: Option<&str>, copied: &str) -> bool {
    current == Some(copied)
}

/// How often a clear the system dropped is tried again, and for how long in all.
const RETRY_EVERY: Duration = Duration::from_secs(2);
const RETRY_FOR: Duration = Duration::from_secs(60 * 60);

#[cfg(test)]
thread_local! {
    /// Tests: the system drops clipboard writes, as Wayland does while no window has focus.
    pub(in crate::settings) static DROP_CLEAR_WRITES: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Tries to clear; true once the clipboard no longer holds `value` (cleared, or replaced by the user).
/// The write can be dropped silently (Wayland ignores it while no window has focus), so the
/// clipboard is read back instead of trusting the write.
fn try_clear(value: &str, cx: &mut App) -> bool {
    let holds = |cx: &App| {
        let current = cx.read_from_clipboard().and_then(|item| item.text());
        should_clear(current.as_deref(), value)
    };
    if !holds(cx) {
        return true;
    }
    #[cfg(test)]
    if DROP_CLEAR_WRITES.with(|drop| drop.get()) {
        return false;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
    !holds(cx)
}

/// Puts `value` on the clipboard and clears it after `after` if it still holds that value. A clear
/// the system drops is retried every few seconds (so it lands once a zptah window has focus again)
/// for up to an hour.
pub(in crate::settings) fn copy_with_auto_clear(value: Secret, after: Duration, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(value.as_str().to_owned()));
    let copy = COPIES.fetch_add(1, Ordering::SeqCst) + 1;
    // Held by the app, not by the page: closing Settings must not skip the clear.
    cx.spawn(async move |cx| {
        cx.background_executor().timer(after).await;
        let mut waited = Duration::ZERO;
        loop {
            let done = cx.update(|cx| {
                COPIES.load(Ordering::SeqCst) != copy || try_clear(value.as_str(), cx)
            });
            if done || waited >= RETRY_FOR {
                break;
            }
            cx.background_executor().timer(RETRY_EVERY).await;
            waited += RETRY_EVERY;
        }
    })
    .detach();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::settings) enum TransferKind {
    Export,
    Import,
}

pub(in crate::settings) struct TransferInputs {
    pub(in crate::settings) path: Entity<Input>,
    pub(in crate::settings) passphrase: Entity<Input>,
    pub(in crate::settings) repeat: Entity<Input>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Default)]
pub(in crate::settings) struct TransferState {
    pub(in crate::settings) kind: Option<TransferKind>,
    pub(in crate::settings) inputs: Option<TransferInputs>,
    pub(in crate::settings) error: Option<String>,
    /// What the last Copy, Export or Import did (never a value or a passphrase).
    pub(in crate::settings) notice: Option<String>,
}

/// `~/` expanded; a relative path is refused so a file never lands in the app's own folder.
fn resolve_path(text: &str) -> Result<std::path::PathBuf, String> {
    let text = text.trim();
    let home = || {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(std::path::PathBuf::from)
    };
    let path = match text.strip_prefix("~/") {
        Some(rest) => home().ok_or("Could not find your home folder.")?.join(rest),
        None => std::path::PathBuf::from(text),
    };
    if text.is_empty() || !path.is_absolute() {
        return Err("Give the full path of the file.".into());
    }
    Ok(path)
}

fn write_new(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            "A file with that name already exists. Choose another name.".to_owned()
        } else {
            "Could not write the file.".to_owned()
        }
    })?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| "Could not write the file.".to_owned())
}

impl SettingsView {
    /// Copy: reads the value on a worker thread, then copies it. Never shown on screen. Runs only
    /// after the user confirmed in the shared modal (`VaultConfirm::Copy`), like Reveal.
    pub(in crate::settings) fn vault_copy(&mut self, id: String, cx: &mut Context<Self>) {
        if self.vault.busy {
            return;
        }
        let Some(store) = self.vault_store() else {
            self.vault.error = Some(NO_STORE.into());
            cx.notify();
            return;
        };
        self.vault.busy = true;
        self.vault.error = None;
        self.vault.transfer.notice = None;
        let work = cx
            .background_executor()
            .spawn(async move { vault_of(&store)?.reveal(&id).map(|(_, value)| value) });
        self.vault.action = Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.vault.busy = false;
                match result {
                    Ok(value) => {
                        copy_with_auto_clear(value, CLIPBOARD_CLEAR_AFTER, cx);
                        this.vault.transfer.notice = Some(format!(
                            "Copied. The clipboard is cleared in {} seconds.",
                            CLIPBOARD_CLEAR_AFTER.as_secs()
                        ));
                    }
                    Err(error) => this.vault.error = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn transfer_inputs(&mut self, cx: &mut Context<Self>) -> [Entity<Input>; 3] {
        if self.vault.transfer.inputs.is_none() {
            let field = |label: &str, placeholder: &str, secret: bool, cx: &mut Context<Self>| {
                let (label, placeholder) = (label.to_owned(), placeholder.to_owned());
                let input = cx.new(|cx| {
                    let mut input = Input::field(label, placeholder, content(0.35), cx);
                    input.set_font_size(13.);
                    input
                });
                input.update(cx, |input, _| input.set_secret(secret));
                input
            };
            let path = field(
                "File",
                "/Users/you/Downloads/zptah-vault-export.json",
                false,
                cx,
            );
            let passphrase = field("Passphrase", "At least 8 characters", true, cx);
            let repeat = field("Repeat the passphrase", "", true, cx);
            let subscriptions = [&path, &passphrase, &repeat]
                .into_iter()
                .map(|input| {
                    cx.subscribe(input, |this, _, _: &input::Submitted, cx| {
                        this.vault_transfer_run(cx)
                    })
                })
                .collect();
            self.vault.transfer.inputs = Some(TransferInputs {
                path,
                passphrase,
                repeat,
                _subscriptions: subscriptions,
            });
        }
        let inputs = self.vault.transfer.inputs.as_ref().expect("made above");
        [
            inputs.path.clone(),
            inputs.passphrase.clone(),
            inputs.repeat.clone(),
        ]
    }

    pub(in crate::settings) fn clear_transfer_inputs(&mut self, cx: &mut Context<Self>) {
        if let Some(inputs) = &self.vault.transfer.inputs {
            for input in [&inputs.path, &inputs.passphrase, &inputs.repeat] {
                input.update(cx, |input, cx| input.set_text(String::new(), cx));
            }
        }
    }

    /// Closes the Export / Import form and empties it.
    pub(in crate::settings) fn close_vault_transfer(&mut self, cx: &mut Context<Self>) {
        self.vault.transfer.kind = None;
        self.vault.transfer.error = None;
        self.clear_transfer_inputs(cx);
        cx.notify();
    }

    pub(in crate::settings) fn open_vault_transfer(
        &mut self,
        kind: TransferKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vault.busy {
            return;
        }
        let [path, ..] = self.transfer_inputs(cx);
        self.clear_transfer_inputs(cx);
        if kind == TransferKind::Export {
            let suggested = format!("~/Downloads/{EXPORT_FILE}");
            path.update(cx, |input, cx| input.set_text(suggested, cx));
        }
        self.vault.form = None;
        self.vault.confirm = None;
        self.vault.error = None;
        self.vault.transfer.notice = None;
        self.vault.transfer.error = None;
        self.vault.transfer.kind = Some(kind);
        window.focus(&path.focus_handle(cx), cx);
        cx.notify();
    }

    /// The Export or Import button of the form: runs on a worker thread.
    pub(in crate::settings) fn vault_transfer_run(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.vault.transfer.kind else {
            return;
        };
        if self.vault.busy {
            return;
        }
        let Some(store) = self.vault_store() else {
            self.vault.transfer.error = Some(NO_STORE.into());
            cx.notify();
            return;
        };
        let Some(inputs) = &self.vault.transfer.inputs else {
            return;
        };
        let text = |input: &Entity<Input>| input.read(cx).content.to_string();
        let path = match resolve_path(&text(&inputs.path)) {
            Ok(path) => path,
            Err(error) => {
                self.vault.transfer.error = Some(error);
                cx.notify();
                return;
            }
        };
        let passphrase = Secret::new(text(&inputs.passphrase));
        if kind == TransferKind::Export && passphrase.as_str() != text(&inputs.repeat) {
            self.vault.transfer.error = Some("The two passphrases differ.".into());
            cx.notify();
            return;
        }
        self.vault.busy = true;
        self.vault.transfer.error = None;
        let epoch = self.vault.epoch;
        let work = cx.background_executor().spawn(async move {
            let vault = vault_of(&store)?;
            match kind {
                TransferKind::Export => {
                    let (bytes, count) = transfer::export(&vault, passphrase.as_str())?;
                    write_new(&path, &bytes)?;
                    Ok(format!(
                        "Exported {count} entries. Keep the file and the passphrase safe."
                    ))
                }
                TransferKind::Import => {
                    // The file is small; refuse anything that is not.
                    let meta = std::fs::metadata(&path).map_err(|_| "Could not read the file.")?;
                    if meta.len() > 16 << 20 {
                        return Err("This file is too large to be a vault export.".to_owned());
                    }
                    let bytes = std::fs::read(&path).map_err(|_| "Could not read the file.")?;
                    let done = transfer::import(&vault, &bytes, passphrase.as_str())?;
                    Ok(format!(
                        "Imported {} entries; {} already existed and were left as they are.",
                        done.added, done.skipped
                    ))
                }
            }
        });
        self.vault.action = Some(cx.spawn(async move |this, cx| {
            let result: Result<String, String> = work.await;
            let _ = this.update(cx, |this, cx| {
                this.vault.busy = false;
                if this.vault.epoch == epoch {
                    match result {
                        Ok(message) => {
                            this.vault.transfer.notice = Some(message);
                            this.close_vault_transfer(cx);
                        }
                        Err(error) => this.vault.transfer.error = Some(error),
                    }
                }
                this.refresh_vault(cx);
            });
        }));
        cx.notify();
    }

    pub(super) fn vault_transfer_form(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let kind = self.vault.transfer.kind?;
        let busy = self.vault.busy;
        let error = self.vault.transfer.error.clone();
        let [path, passphrase, repeat] = self.transfer_inputs(cx);
        let (title, hint, label) = match kind {
            TransferKind::Export => (
                "Export entries",
                "Writes every entry, values included, to a new file sealed with your passphrase. Without the passphrase the file cannot be read.",
                "Export",
            ),
            TransferKind::Import => (
                "Import entries",
                "Adds the entries of an export file. An entry whose name already exists is left as it is.",
                "Import",
            ),
        };
        Some(
            div()
                .id("settings-vault-transfer")
                .debug_selector(|| "settings-vault-transfer".into())
                .role(Role::Group)
                .aria_label(title)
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
                .child(form_hint(hint))
                .child(labelled("File").child(field_box("settings-vault-transfer-path", &path)))
                .child(
                    labelled("Passphrase")
                        .child(field_box("settings-vault-transfer-pass", &passphrase)),
                )
                .when(kind == TransferKind::Export, |d| {
                    d.child(
                        labelled("Repeat the passphrase")
                            .child(field_box("settings-vault-transfer-repeat", &repeat)),
                    )
                })
                .children(error.map(|error| error_line("settings-vault-transfer-error", &error)))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            secondary_button(
                                "settings-vault-transfer-cancel",
                                "Cancel",
                                false,
                                busy,
                            )
                            .debug_selector(|| "settings-vault-transfer-cancel".into())
                            .child("Cancel")
                            .when(!busy, |d| {
                                d.on_click(
                                    cx.listener(|this, _, _, cx| this.close_vault_transfer(cx)),
                                )
                            }),
                        )
                        .child(
                            primary_button("settings-vault-transfer-run", label, busy)
                                .debug_selector(|| "settings-vault-transfer-run".into())
                                .child(label)
                                .when(!busy, |d| {
                                    d.on_click(
                                        cx.listener(|this, _, _, cx| this.vault_transfer_run(cx)),
                                    )
                                }),
                        ),
                )
                .into_any_element(),
        )
    }
}
