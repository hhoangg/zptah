use super::*;
use monocode_core::mono::files;

impl Monos {
    pub fn reset_defaults(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Result<(), String>> {
        let root = self.root.clone();
        let id = id.to_owned();
        let target = id.clone();
        let work = cx.background_executor().spawn(async move {
            let current = files::load(&root, &target, None)?;
            files::save(
                &root,
                &target,
                None,
                "SOUL.md",
                mono::DEFAULT_SOUL,
                Some(&current.soul_hash),
            )?;
            files::load(&root, &target, None)
        });
        cx.spawn(async move |this, cx| {
            let files = work.await?;
            this.update(cx, |this, cx| {
                let mono = this.roster.get_mut(&id).ok_or("Mono no longer exists")?;
                mono.name.clear();
                let key = format!("{id}:SOUL.md");
                this.fields.remove(&format!("file:{key}"));
                this.file_versions.remove(&key);
                if this.active.as_deref() == Some(&id) {
                    this.files = Some(files);
                }
                this.configure_chat(&id, cx);
                this.save(cx);
                Ok(())
            })
            .map_err(|e| e.to_string())?
        })
    }
    pub(super) fn file_editor(
        &mut self,
        path: &str,
        text: String,
        hash: String,
        cx: &mut Context<Self>,
    ) -> Entity<Input> {
        let key = format!("{}:{path}", self.active.as_deref().unwrap_or_default());
        let field_key = format!("file:{key}");
        if let Some((old, old_hash)) = self.file_versions.get(&key)
            && old_hash != &hash
            && !self.saving_files.contains(&key)
            && let Some(field) = self
                .fields
                .get(&field_key)
                .filter(|f| f.read(cx).content.as_str() == old)
        {
            field.update(cx, |f, cx| f.set_text(text.clone(), cx));
            self.file_versions
                .insert(key.clone(), (text.clone(), hash.clone()));
        }
        self.file_versions
            .entry(key)
            .or_insert((text.clone(), hash));
        self.field(&field_key, "Markdown", text, true, cx)
    }
    pub fn soul_page(&mut self, mono: &Mono, cx: &mut Context<Self>) -> AnyElement {
        let body = if let Some(files) = self.files.clone() {
            let editor = self.file_editor(
                "SOUL.md",
                files.soul.unwrap_or_default(),
                files.soul_hash,
                cx,
            );
            editor.update(cx, |v, cx| {
                v.set_placeholder("Who it is, and what it should always keep in mind", cx)
            });
            let focus = editor.focus_handle(cx);
            div()
                .id("mono-soul-editor")
                .debug_selector(|| "mono-soul-editor".into())
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px_3()
                .py_3()
                .font_family(crate::fonts::mono())
                .text_size(px(13.))
                .line_height(px(20.))
                .text_color(content(0.85))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&focus, cx))
                .child(editor)
                .into_any_element()
        } else {
            div()
                .flex_1()
                .p_6()
                .text_center()
                .text_size(px(12.))
                .text_color(content(0.45))
                .child("Loading…")
                .into_any_element()
        };
        let _ = mono;
        div()
            .id("mono-soul-page")
            .debug_selector(|| "mono-soul-page".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(Self::settings_page_header("Soul"))
            .child(body)
            .into_any_element()
    }
    pub(super) fn settings_page_header(title: &'static str) -> gpui::Div {
        Self::settings_page_header_with(title, false)
    }
    /// The page header of a page whose feature is Beta: the title with the shared badge.
    pub(super) fn settings_page_header_beta(title: &'static str) -> gpui::Div {
        Self::settings_page_header_with(title, true)
    }
    fn settings_page_header_with(title: &'static str, beta: bool) -> gpui::Div {
        div()
            .h(px(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .pl_4()
            .pr(px(44.))
            .border_b_1()
            .border_color(content(0.04))
            .text_size(px(13.))
            .font_weight(gpui::FontWeight::MEDIUM)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(title)
                    .when(beta, |d| {
                        d.child(crate::beta_badge::beta_badge("page-title"))
                    }),
            )
    }
    pub(super) fn bind_settings_blurs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let fields = self
            .fields
            .iter()
            .filter(|(key, _)| key.starts_with("file:"))
            .map(|(_, field)| field.clone())
            .collect::<Vec<_>>();
        for field in fields {
            if self.field_blurs.insert(field.entity_id()) {
                self.observations.push(cx.on_blur(
                    &field.focus_handle(cx),
                    window,
                    |this, _, cx| this.save_open_file(cx),
                ));
            }
        }
    }
    pub fn save_open_file(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active.clone() else {
            return;
        };
        let prefix = format!("{id}:");
        for (key, (old, hash)) in self.file_versions.clone() {
            let Some(path) = key.strip_prefix(&prefix).map(str::to_owned) else {
                continue;
            };
            let Some(field) = self.fields.get(&format!("file:{key}")) else {
                continue;
            };
            let text = field.read(cx).content.to_string();
            if text == old || hash.is_empty() || !self.saving_files.insert(key.clone()) {
                continue;
            }
            let root = self.root.clone();
            let id = id.clone();
            let target = id.clone();
            let content = text.clone();
            let work = cx.background_executor().spawn(async move {
                files::save(&root, &target, None, &path, &content, Some(&hash))
            });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.saving_files.remove(&key);
                    match result {
                        Ok(hash) => {
                            this.file_versions.insert(key, (text, hash));
                            this.reload_files(&id, cx);
                        }
                        Err(e) => {
                            this.error = Some(format!(
                                "Could not save: {e}. Your edits are still in the editor."
                            ))
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(super) fn file_work(
        &mut self,
        id: String,
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.file_work_inner(id, work, false, cx);
    }
    /// Like `file_work`, and reloads the Today habit cache once the write landed, so a
    /// finished run stops reading as busy.
    pub(super) fn habit_file_work(
        &mut self,
        id: String,
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.file_work_inner(id, work, true, cx);
    }
    fn file_work_inner(
        &mut self,
        id: String,
        work: impl FnOnce() -> Result<(), String> + Send + 'static,
        reload_habits: bool,
        cx: &mut Context<Self>,
    ) {
        let work = cx.background_executor().spawn(async move { work() });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.reload_files(&id, cx);
                        if reload_habits {
                            this.reload_today_habits(cx);
                        }
                    }
                    Err(e) => this.error = Some(e),
                }
                this.changed(cx);
            });
        })
        .detach();
    }
    pub(super) fn delete_mono(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = window.prompt(
            gpui::PromptLevel::Warning,
            "Delete mono?",
            Some("Its scheduled habits stop. Sessions and notes it created stay saved."),
            &["Cancel", "Delete"],
            cx,
        );
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            if prompt.await.ok() != Some(1) {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                // A reset in flight would recreate this Mono's chat after the
                // delete; the user can delete once it has finished.
                if this.resetting(&id) {
                    this.error = Some("This Mono is being reset. Try again in a moment.".into());
                    this.changed(cx);
                    return;
                }
                this.remove_mono(&id, cx)
            });
        })
        .detach();
    }
    /// Takes the Mono off the roster, once confirmed here or on the phone.
    pub fn remove_mono(&mut self, id: &str, cx: &mut Context<Self>) {
        // Every thread of the Mono (both chat types): stop its view and end its browser
        // conversation. A Threads Mono's rows and sessions are deleted in the ordered writer
        // (5.4, 9.3). A Single Mono's chat session stays saved, hidden through
        // `hidden_sessions`, exactly as before; only its row goes.
        let single = self
            .roster
            .get(id)
            .is_some_and(|m| m.chat_type == ChatType::Single);
        let mut sessions: Vec<i64> = self
            .roster
            .get(id)
            .and_then(|m| m.session_id)
            .into_iter()
            .collect();
        for (session, view) in self.views_of(id) {
            view.update(cx, |v, cx| v.mono_stop(cx));
            sessions.push(session);
            self.drop_thread_view(session);
            self.forget_thread_meta(id, session);
        }
        sessions.sort_unstable();
        sessions.dedup();
        // The sessions known now (every loaded thread, and a Single Mono's one conversation) end
        // their browser conversation at once, before the Mono's browser state goes. The rest of
        // a Threads Mono's sessions stop once the writer has read the rows (the database is not
        // opened on this thread).
        self.stop_deleted_sessions(id, &sessions);
        self.forget_threads(id);
        self.forget_thread_ui(id);
        self.push_thread_op(threads::ThreadOp::DeleteMono {
            mono: id.to_owned(),
            sessions: if single { Vec::new() } else { sessions },
            delete_sessions: !single,
        });
        for run in self.running.values().filter(|r| r.mono == id) {
            run.view.update(cx, |v, cx| v.mono_stop(cx));
        }
        // A reset dialog for it would be asking about a Mono that is gone.
        if self.reset.as_ref().is_some_and(|d| d.mono == id && !d.busy) {
            self.reset = None;
        }
        self.chief_mono_lost(id, false, "The Mono was deleted", cx);
        self.roster.monos.retain(|m| m.id != id);
        self.browser_forget(id);
        // Its audit rows can hold prompt and terminal text: they go with it.
        let (store, gone) = (self.store.clone(), id.to_owned());
        cx.background_executor()
            .spawn(async move {
                let _ = locked(&store).and_then(|s| s.mono_actions_forget(&gone));
            })
            .detach();
        if self.active.as_deref() == Some(id) {
            self.active = None;
        }
        self.save(cx);
    }

    /// Ends the browser conversations of sessions that belonged to a deleted Mono.
    pub(super) fn stop_deleted_sessions(&self, mono: &str, sessions: &[i64]) {
        for &session in sessions {
            self.browser_ui.ops.stop_browser(mono, session);
            monocode_core::mono::browser::gate::end_conversation_everywhere(session);
            let _ = self
                .browser_store()
                .and_then(|b| b.revoke_conversation_grants(session));
        }
    }
}
