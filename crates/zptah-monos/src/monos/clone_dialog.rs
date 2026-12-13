//! Clone Mono (spec 11.2): the dialog, the copy off the main thread, and opening the clone.
use super::*;
use gpui::FontWeight;
use monocode_core::mono::{ChatDefaults, clone as mono_clone};

/// The longest Mono name (`Mono::normalize`).
pub const NAME_MAX: usize = 40;
pub const COPIED: &str = "Copied: soul and memory, habits, heartbeat setting, browser setup, projects, model and account, appearance and other settings.";
pub const NOT_COPIED: &str = "Not copied: conversation and threads, sub-sessions, documents, hotkey, browser secrets, grants and audit.";
pub const NOTE: &str =
    "Habits and the heartbeat start paused, so the two Monos do not run the same work twice.";
/// The chat type line: the clone takes the "Chat type for new Monos" setting (spec 10.8).
pub fn chat_type_line(chat_type: ChatType) -> &'static str {
    match chat_type {
        ChatType::Single => "Chat type: Single",
        ChatType::Threads => "Chat type: Threads",
    }
}

pub fn title(name: &str) -> String {
    format!("Clone {name}")
}
/// "<name> (copy)", cut to the name limit.
pub fn default_name(name: &str) -> String {
    format!("{name} (copy)").chars().take(NAME_MAX).collect()
}
pub fn failure(name: &str, error: &str) -> String {
    format!("Could not clone {name}: {error}")
}

pub struct CloneDialog {
    pub mono: String,
    name: String,
    pub input: Entity<Input>,
    pub busy: bool,
    pub error: Option<String>,
    _events: Vec<Subscription>,
}

impl CloneDialog {
    /// The name in the field, trimmed.
    pub fn typed(&self, cx: &App) -> String {
        self.input.read(cx).content.trim().to_string()
    }
}

impl Monos {
    /// Opens the dialog for a Mono. The Chief is not in the roster and cannot be cloned.
    pub fn request_clone(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.clone_dialog.is_some() {
            return;
        }
        let Some(mono) = self.roster.get(id) else {
            return;
        };
        let name = mono.label();
        let start = default_name(&name);
        let input = cx.new(|cx| {
            let mut field = Input::field("Clone name", "Name", content(0.45), cx);
            field.set_text(start, cx);
            field
        });
        let events = vec![
            cx.subscribe(&input, |this, _, _: &input::Changed, cx| {
                if let Some(d) = &mut this.clone_dialog {
                    d.error = None;
                }
                cx.notify();
            }),
            cx.subscribe_in(&input, window, |this, _, _: &input::Submitted, w, cx| {
                this.confirm_clone(w, cx)
            }),
        ];
        let focus = input.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.clone_dialog = Some(CloneDialog {
            mono: id.to_string(),
            name,
            input,
            busy: false,
            error: None,
            _events: events,
        });
        cx.notify();
    }

    /// Dismisses the dialog; nothing is abandoned while the copy runs.
    pub(super) fn close_clone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clone_dialog.as_ref().is_some_and(|d| d.busy) {
            return;
        }
        if self.clone_dialog.take().is_some() {
            self.focus_active(window, cx);
            cx.notify();
        }
    }

    /// The source's chat settings as they are now, for the clone's `chat_defaults`.
    fn live_chat_defaults(&self, id: &str, cx: &App) -> Option<ChatDefaults> {
        // A Threads source keeps its chat settings on the Mono itself.
        if self.is_threads(id) {
            return self.roster.get(id)?.chat_defaults.clone();
        }
        let chat = self.single_chat(id)?.read(cx);
        let account = chat.settings.account.id.clone();
        Some(ChatDefaults {
            harness: Some(chat.summary.provider.clone()),
            model: chat.settings.model.clone(),
            effort: chat.settings.effort.clone(),
            account: (account != monocode_core::accounts::DEFAULT).then_some(account),
            access: None,
        })
    }

    /// Clones: builds the Mono here, copies the files on a worker (the update queue blocks),
    /// and adds it at the end of the roster when the copy worked.
    pub fn confirm_clone(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.clone_dialog.as_ref() else {
            return;
        };
        let typed = dialog.typed(cx);
        if dialog.busy || typed.is_empty() {
            return;
        }
        let (source, name) = (dialog.mono.clone(), dialog.name.clone());
        let defaults = self.live_chat_defaults(&source, cx);
        let defaults_missing = defaults.is_none();
        let prepared = mono_clone::prepare(
            &self.roster,
            &source,
            &typed,
            defaults,
            self.prefs.mono_new_chat_type,
        );
        let clone = match prepared {
            Ok(clone) => clone,
            Err(error) => {
                if let Some(d) = &mut self.clone_dialog {
                    d.error = Some(failure(&name, &error));
                }
                cx.notify();
                return;
            }
        };
        let root = self.root.clone();
        let browser = match self.browser_store() {
            Ok(browser) => browser,
            Err(error) => return self.clone_failed(&name, &error, cx),
        };
        // Queued here, on the main thread, so the copy is ordered after the writes queued so far.
        let read = match mono_clone::start_read(&root, &source) {
            Ok(read) => read,
            Err(error) => return self.clone_failed(&name, &error, cx),
        };
        if let Some(d) = &mut self.clone_dialog {
            d.busy = true;
            d.error = None;
        }
        // A source whose chat is not loaded: its settings are read from the saved session.
        let stored_session = defaults_missing
            .then(|| self.roster.get(&source).and_then(|m| m.session_id))
            .flatten();
        let store = self.store.clone();
        let (copy_root, copy_browser, copy_source) =
            (root.clone(), browser.clone(), source.clone());
        let work = cx.background_executor().spawn(async move {
            let mut copy = clone;
            if let Some(session) = stored_session
                && let Ok(db) = locked(&store)
                && let Some(found) = mono_clone::stored_defaults(&db, session)
            {
                copy.chat_defaults = Some(found);
            }
            mono_clone::finish_copy(&copy_root, Some(&copy_browser), &copy_source, &copy, read)
                .map(|()| copy)
        });
        // The result is parked here, so a view that is gone by now still finds it to clean up.
        let parked = std::sync::Arc::new(std::sync::Mutex::new(None));
        let slot = parked.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            let updated = this.update_in(cx, |this, window, cx| {
                let result = parked.lock().unwrap_or_else(|e| e.into_inner()).take();
                match result {
                    Some(Ok(clone)) => {
                        // The dialog may be gone already: the copy is done, so the clone is kept.
                        let id = clone.id.clone();
                        this.roster.add_clone(clone);
                        this.clone_dialog = None;
                        this.show_new(&id, window, cx);
                    }
                    Some(Err(error)) => this.clone_failed(&name, &error, cx),
                    None => {}
                }
            });
            if updated.is_err()
                && let Some(Ok(clone)) = parked.lock().unwrap_or_else(|e| e.into_inner()).take()
            {
                mono_clone::discard(&root, Some(&browser), &clone.id);
            }
        })
        .detach();
    }

    /// Shows why the clone failed and lets the user try again.
    fn clone_failed(&mut self, name: &str, error: &str, cx: &mut Context<Self>) {
        if let Some(d) = &mut self.clone_dialog {
            d.busy = false;
            d.error = Some(failure(name, error));
        }
        cx.notify();
    }

    /// `window` is None where the sidebar paints it (no window at hand): no scrim then, as for the
    /// background dialog; the dialog still dismisses on an outside click.
    pub(super) fn clone_modal(
        &self,
        window: Option<&Window>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.clone_dialog.as_ref()?;
        let size = window.map(|w| w.viewport_size());
        let width = 420f32.min(size.map_or(420., |s| s.width.as_f32() - 24.));
        let weak = cx.weak_entity();
        let busy = dialog.busy;
        let empty = dialog.typed(cx).is_empty();
        let line = |id: &'static str, text: &'static str, alpha: f32| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .text_size(px(12.))
                .line_height(px(17.))
                .text_color(content(alpha))
                .child(text)
        };
        Some(
            div()
                .absolute()
                .size_full()
                .children(size.map(|size| {
                    gpui::deferred(
                        gpui::anchored()
                            .position(gpui::point(px(0.), px(0.)))
                            .child(
                                div()
                                    .w(size.width)
                                    .h(size.height)
                                    .bg(crate::modal::scrim_color())
                                    .occlude(),
                            ),
                    )
                    .with_priority(109)
                }))
                .child(
                    popover("mono-clone-modal", Anchor::Center)
                        .modal_surface(true)
                        .width(width)
                        .gap(0.)
                        .priority(110)
                        .on_dismiss(move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.close_clone(window, cx));
                        })
                        .child(
                            div()
                                .id("mono-clone-dialog")
                                .debug_selector(|| "mono-clone-dialog".into())
                                .role(Role::Dialog)
                                .aria_label(title(&dialog.name))
                                .key_context("MonoClone")
                                .p_4()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(content(1.))
                                        .child(title(&dialog.name)),
                                )
                                .child(
                                    div()
                                        .debug_selector(|| "mono-clone-name".into())
                                        .px_2p5()
                                        .py_1p5()
                                        .rounded_lg()
                                        .border_1()
                                        .border_color(content(0.1))
                                        .bg(content(0.05))
                                        .text_size(px(13.))
                                        .child(dialog.input.clone()),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_wrap()
                                        .gap_x_1()
                                        .child(line(
                                            "mono-clone-chat-type",
                                            chat_type_line(self.prefs.mono_new_chat_type),
                                            0.7,
                                        ))
                                        .child(
                                            div()
                                                .id("mono-clone-chat-type-link")
                                                .debug_selector(|| {
                                                    "mono-clone-chat-type-link".into()
                                                })
                                                .cursor_pointer()
                                                .text_size(px(12.))
                                                .line_height(px(17.))
                                                .text_color(accent_color())
                                                .child("Change in Settings > Monos")
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.close_clone(window, cx);
                                                    cx.emit(ShowMonosSettings);
                                                })),
                                        ),
                                )
                                .child(line("mono-clone-copied", COPIED, 0.55))
                                .child(line("mono-clone-not-copied", NOT_COPIED, 0.55))
                                .child(line("mono-clone-note", NOTE, 0.7))
                                .children(dialog.error.clone().map(|error| {
                                    div()
                                        .id("mono-clone-error")
                                        .debug_selector(|| "mono-clone-error".into())
                                        .role(Role::Alert)
                                        .text_size(px(12.))
                                        .line_height(px(19.))
                                        .text_color(rgb(0xff6467))
                                        .child(error)
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_end()
                                        .gap_2()
                                        .child(
                                            crate::modal::disabled(
                                                crate::modal::ghost_button(
                                                    "mono-clone-cancel",
                                                    "Cancel",
                                                )
                                                .debug_selector(|| "mono-clone-cancel".into()),
                                                busy,
                                            )
                                            .when(
                                                !busy,
                                                |d| {
                                                    d.on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.close_clone(window, cx)
                                                        },
                                                    ))
                                                },
                                            ),
                                        )
                                        .child(
                                            crate::modal::disabled(
                                                crate::modal::primary_button(
                                                    "mono-clone-confirm",
                                                    if busy { "Cloning…" } else { "Clone" },
                                                )
                                                .debug_selector(|| "mono-clone-confirm".into()),
                                                busy || empty,
                                            )
                                            .when(
                                                !busy && !empty,
                                                |d| {
                                                    d.on_click(cx.listener(
                                                        |this, _, window, cx| {
                                                            this.confirm_clone(window, cx)
                                                        },
                                                    ))
                                                },
                                            ),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
