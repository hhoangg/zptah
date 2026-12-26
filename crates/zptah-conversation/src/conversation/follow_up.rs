//! Composer.tsx / MessageQueue.tsx's durable follow-ups and saved user draft.
use super::*;
use monocode_core::follow_up::{Message, State};
use monocode_core::mobile::queue;

#[derive(Default)]
pub(super) struct FollowUps {
    pub state: State,
    pub motion: super::composer_shelf::Motion,
    pub persisted: u64,
    pub sending: Option<String>,
    pub requested: Option<String>,
    pub continuations: std::collections::VecDeque<String>,
    pub resuming: bool,
    pub ready: bool,
    pub draft_selected: bool,
    pub edit: Option<QueueEdit>,
}
const DELIVERED_KEPT: usize = 64;
pub(super) struct QueueEdit {
    id: String,
    input: Entity<input::Input>,
    _submit: Subscription,
}

impl Conversation {
    /// A queued follow-up that will be sent (the queue is not paused), or one being sent now.
    pub(super) fn follow_up_will_run(&self) -> bool {
        let queue = &self.follow_ups;
        (!queue.state.messages.is_empty() && !queue.state.paused)
            || queue.sending.is_some()
            || queue.requested.is_some()
    }
    pub(super) fn draft_active(&self, cx: &gpui::App) -> bool {
        self.follow_ups.draft_selected
            || monocode_core::composer::consume_command(&self.input.read(cx).content, "draft")
                .is_some()
    }
    pub(super) fn message(
        &mut self,
        text: String,
        mut attachments: Vec<std::path::PathBuf>,
        mode: Option<String>,
        cx: &gpui::App,
    ) -> Message {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let prepared = self.completion.read(cx).prepare_prompt(&text);
        let images = self.completion.read(cx).today_turn_images(
            &text,
            &attachments,
            !self.settings.internal_message,
        );
        attachments.extend(images);
        Message {
            prepared_prompt: (prepared != text).then_some(prepared),
            id: format!(
                "composer-{}-{}-{}",
                self.summary.id,
                monocode_core::time::now_ms(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ),
            text,
            attachments,
            mode,
            attended: self.attended,
            ..Default::default()
        }
    }
    pub(super) fn save_follow_ups(&mut self, cx: &mut Context<Self>) {
        self.follow_ups.state.revision += 1;
        let mut snapshot = self.follow_ups.state.clone();
        // The prompt held for a cloud create belongs to the session being created, never to
        // this local draft: it is shown but not stored, and put back after the save.
        let held = self
            .cloud_draft
            .as_ref()
            .and_then(|draft| draft.queued.clone())
            .and_then(|id| {
                let at = snapshot.messages.iter().position(|m| m.id == id)?;
                Some((at, snapshot.messages.remove(at)))
            });
        let revision = snapshot.revision;
        let store = self.store.clone();
        let id = self.summary.id;
        let work = cx.background_executor().spawn(async move {
            let directory = locked(&store)?.data_dir().map(Path::to_path_buf);
            snapshot.retain_attachments(id, directory.as_deref())?;
            locked(&store)?.save_follow_ups(id, &snapshot)?;
            Ok::<_, String>(snapshot)
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(snapshot) => {
                        if this.follow_ups.state.revision == revision {
                            this.follow_ups.state = snapshot;
                            // Only while the create still holds it: once it finished the prompt
                            // belongs to the new session (or the composer), not this queue.
                            if let Some((at, message)) = held
                                && this
                                    .cloud_draft
                                    .as_ref()
                                    .is_some_and(|d| d.queued.as_deref() == Some(&message.id))
                                && !this
                                    .follow_ups
                                    .state
                                    .messages
                                    .iter()
                                    .any(|m| m.id == message.id)
                            {
                                let at = at.min(this.follow_ups.state.messages.len());
                                this.follow_ups.state.messages.insert(at, message);
                            }
                            let draft = this.follow_ups.state.draft.clone();
                            this.transcript
                                .update(cx, |view, cx| view.set_saved_draft(draft, cx));
                        }
                        this.follow_ups.persisted = this.follow_ups.persisted.max(revision);
                        this.pump_follow_ups(cx);
                    }
                    Err(error) if this.follow_ups.state.revision == revision => {
                        this.follow_ups.state.paused = true;
                        this.status = format!("Could not save messages: {error}");
                        if let Some(head) = this.follow_ups.state.messages.first_mut() {
                            head.error = Some(this.status.clone());
                        }
                    }
                    Err(_) => {}
                }
                cx.emit(SessionChanged);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn enqueue_follow_up(
        &mut self,
        prompt: String,
        mode: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.enqueue_follow_up_inverted(prompt, mode, false, cx);
    }
    /// Whether a plain follow-up sent now steers the turn rather than queuing;
    /// `invert` flips the preference, as Cmd+Enter does.
    pub(super) fn steers_follow_up(&self, invert: bool, cx: &gpui::App) -> bool {
        let prefers_steer = cx
            .try_global::<crate::prefs::Preferences>()
            .is_none_or(|prefs| prefs.follow_up == "steer");
        // Once the agent has answered and only background work is left, which
        // may never end (a dev server), queuing would park the message behind
        // it, so hand it to the agent now.
        (prefers_steer != invert || !self.background.tasks.is_empty())
            && Kind::from_id(&self.summary.provider).can_steer()
    }
    /// `invert` flips the follow-up preference for this message (Cmd+Enter).
    pub(super) fn enqueue_follow_up_inverted(
        &mut self,
        prompt: String,
        mode: Option<String>,
        invert: bool,
        cx: &mut Context<Self>,
    ) {
        let attachments = std::mem::take(&mut self.attachments);
        let mut message = self.message(prompt, attachments, mode, cx);
        // The marks of this send travel with the message (see `launch_message`).
        message.automated = std::mem::take(&mut self.settings.automated);
        message.automatic_resume = std::mem::take(&mut self.settings.automatic_resume);
        message.steer = message.can_steer() && self.steers_follow_up(invert, cx);
        if invert && self.busy && message.steer {
            self.follow_ups.requested = Some(message.id.clone());
        }
        self.follow_ups.motion.insert(
            &message.id,
            self.follow_ups.state.messages.is_empty(),
            !cx.reduce_motion(),
        );
        self.follow_ups.state.messages.push(message);
        self.save_follow_ups(cx);
    }
    pub(super) fn save_message_draft(&mut self, cx: &mut Context<Self>) {
        if self.is_remote() {
            self.remote_save_draft(cx);
            return;
        }
        if self.needs_history_restore() {
            self.defer_history_action(|this, cx| this.save_message_draft(cx), cx);
            return;
        }
        if self.busy
            || self.follow_ups.state.draft.is_some()
            || !self.loaded
            || self.attaching
            || self.input.read(cx).is_composing()
        {
            return;
        }
        let raw = self.input.read(cx).content.to_string();
        let text = monocode_core::composer::consume_command(&raw, "draft")
            .unwrap_or(&raw)
            .to_owned();
        if text.trim().is_empty() && self.attachments.is_empty() {
            return;
        }
        self.input.update(cx, |i, cx| i.set_text(String::new(), cx));
        let attachments = std::mem::take(&mut self.attachments);
        let mut message = self.message(text, attachments, None, cx);
        message.at = self.transcript.read(cx).source_rows().len();
        if self.summary.title.starts_with("New ") {
            self.summary.title = message
                .label()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(42)
                .collect();
            let (store, id, title) = (
                self.store.clone(),
                self.summary.id,
                self.summary.title.clone(),
            );
            cx.background_executor()
                .spawn(async move {
                    let _ = locked(&store).and_then(|s| s.title(id, &title));
                })
                .detach();
        }
        if !self.summary.has_messages {
            self.composer_motion.capture(self.composer_anchor.get());
        }
        self.summary.has_messages = true;
        self.follow_ups.draft_selected = false;
        self.settings.plan = false;
        self.settings.operator = false;
        self.settings.orchestrator = false;
        self.save_settings(cx);
        self.follow_ups.state.draft = Some(message.clone());
        self.transcript
            .update(cx, |view, cx| view.introduce_saved_draft(message, cx));
        self.completion
            .update(cx, |completion, cx| completion.dismiss(cx));
        self.save_follow_ups(cx);
        cx.emit(SessionChanged);
    }
    pub(super) fn draft_action(&mut self, send: bool, cx: &mut Context<Self>) {
        if self.is_remote() {
            self.remote_draft_action(send, cx);
            return;
        }
        if self.needs_history_restore() {
            self.defer_history_action(move |this, cx| this.draft_action(send, cx), cx);
            return;
        }
        if send && (!self.loaded || self.preparing_worktree) {
            return;
        }
        let Some(mut message) = self.follow_ups.state.draft.take() else {
            return;
        };
        if send {
            message.attended = self.attended;
            message.steer = cx
                .try_global::<crate::prefs::Preferences>()
                .is_none_or(|prefs| prefs.follow_up == "steer")
                && Kind::from_id(&self.summary.provider).can_steer();
            if !self.busy {
                self.follow_ups.requested = Some(message.id.clone());
            }
            self.follow_ups.motion.insert(
                &message.id,
                self.follow_ups.state.messages.is_empty(),
                !cx.reduce_motion(),
            );
            self.follow_ups.state.messages.push(message);
        }
        // A session with a provider conversation is not blank even without stored rows: a
        // session created by the removed terminal mode has only that id. A new chat has none.
        self.summary.has_messages = !self.transcript.read(cx).source_rows().is_empty()
            || send
            || self
                .summary
                .provider_id
                .as_deref()
                .is_some_and(|id| !id.trim().is_empty());
        self.transcript
            .update(cx, |view, cx| view.set_saved_draft(None, cx));
        self.save_follow_ups(cx);
        cx.emit(SessionChanged);
    }
    pub(super) fn follow_up_delivered(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.follow_ups.sending.as_deref() == Some(id) {
            self.follow_ups.sending = None;
        }
        if self.follow_ups.requested.as_deref() == Some(id) {
            self.follow_ups.requested = None;
        }
        self.follow_ups
            .continuations
            .retain(|message| message != id);
        if self.follow_ups.requested.is_none() {
            self.follow_ups.requested = self.follow_ups.continuations.front().cloned();
        }
        let before = self.follow_ups.state.messages.len();
        self.follow_ups
            .state
            .messages
            .retain(|message| message.id != id);
        if before != self.follow_ups.state.messages.len() {
            let delivered = &mut self.follow_ups.state.delivered;
            delivered.push(id.to_owned());
            let extra = delivered.len().saturating_sub(DELIVERED_KEPT);
            delivered.drain(..extra);
            self.save_follow_ups(cx);
        }
    }
    pub(super) fn fail_follow_up(&mut self, id: &str, error: String, cx: &mut Context<Self>) {
        if let Some(message) = self
            .follow_ups
            .state
            .messages
            .iter_mut()
            .find(|m| m.id == id)
        {
            message.error = Some(error);
            self.follow_ups.state.paused = true;
            if self
                .follow_ups
                .continuations
                .iter()
                .any(|message| message == id)
            {
                self.follow_ups.continuations.clear();
            }
            if self.follow_ups.sending.as_deref() == Some(id) {
                self.follow_ups.sending = None;
            }
            if self.follow_ups.requested.as_deref() == Some(id) {
                self.follow_ups.requested = None;
            }
            self.save_follow_ups(cx);
        }
    }
    /// A running local Claude turn holds, or may be given while it runs, what was allowed for
    /// the session: a message nobody sent is never steered into it. It waits for a turn of its
    /// own, which asks as usual.
    fn guards_steering(&self) -> bool {
        !self.is_remote() && Kind::from_id(&self.summary.provider) == Kind::Claude
    }
    /// What the queue says about a message that waits only because nobody here sent it.
    pub(super) fn queue_wait_note(&self, message: &Message) -> Option<&'static str> {
        let background = !self.background.tasks.is_empty();
        if !self.busy
            || message.attended
            || !self.guards_steering()
            || !(message.steer || background)
            || !message.can_steer()
        {
            return None;
        }
        Some(if background {
            "Not sent by you here, so it waits for the background task to end. Steer sends it now."
        } else {
            "Not sent by you here, so it waits for this turn to end. Steer sends it now."
        })
    }
    pub(super) fn pump_follow_ups(&mut self, cx: &mut Context<Self>) {
        if self.editing_last_turn.pending() || self.stopping || self.move_locked {
            return;
        }
        if !self.history_ready() {
            // Persistence callbacks can arrive while a hidden history reloads.
            // The load completion pumps the durable queue after restoring rows.
            return;
        }
        if self.settings.usage_limit.is_some()
            || self.settings.worktree_removed
            || self.account_switching
            || self.settings.mono.is_some()
            || !self.loaded
            || self.preparing_worktree
            || (self.follow_ups.state.paused && self.follow_ups.requested.is_none())
            || self.follow_ups.sending.is_some()
            || self.follow_ups.resuming
            || self.follow_ups.persisted < self.follow_ups.state.revision
        {
            return;
        }
        let guarded = self.guards_steering();
        let message = self
            .follow_ups
            .requested
            .as_ref()
            .and_then(|id| self.follow_ups.state.messages.iter().find(|m| &m.id == id))
            .or_else(|| {
                self.busy
                    .then(|| {
                        let mut messages = self.follow_ups.state.messages.iter();
                        messages.find(|m| m.steer && (m.attended || !guarded))
                    })
                    .flatten()
            })
            .or_else(|| self.follow_ups.state.messages.first());
        let Some(message) = message.cloned() else {
            return;
        };
        if self
            .follow_ups
            .edit
            .as_ref()
            .is_some_and(|edit| edit.id == message.id)
        {
            return;
        }
        if self.busy {
            let requested = self.follow_ups.requested.as_deref() == Some(message.id.as_str());
            if self.settings.pending_provider_switch.is_some() {
                if requested {
                    self.stop(cx);
                    self.follow_ups.requested = Some(message.id.clone());
                    self.follow_ups.continuations.push_back(message.id);
                }
                return;
            }
            if !message.steer
                || !Kind::from_id(&self.summary.provider).can_steer()
                || !message.can_steer()
                || !self.follow_ups.ready
                || (!requested
                    && self
                        .questions
                        .iter()
                        .any(|(card, _)| card.read(cx).blocks_steering()))
            {
                return;
            }
            if !message.attended && guarded {
                return;
            }
            if let Some(controls) = &self.controls {
                if controls
                    .send(Control {
                        id: message.id.clone(),
                        decision: Decision::Steer(message.clone()),
                    })
                    .is_ok()
                {
                    self.follow_ups.sending = Some(message.id);
                } else {
                    self.fail_follow_up(
                        &message.id,
                        "The provider disconnected before accepting this message".into(),
                        cx,
                    );
                }
            }
        } else {
            // A message a remote device queued without consent to wake runs without waking.
            // The id stays until the run launches (`launch_prompt`), so a send that returns early
            // or is deferred keeps the flag.
            let carried = self.mobile_no_wake_ids.contains(&message.id);
            let outer = std::mem::replace(&mut self.mobile_no_wake, carried);
            if self.is_remote() {
                self.drain_remote_follow_up(message, cx);
                self.mobile_no_wake = outer;
                return;
            }
            if self.settings.new_worktree && self.settings.worktree_cwd.is_none() {
                self.mobile_no_wake = outer;
                self.prepare_worktree(cx);
                return;
            }
            self.follow_ups.sending = Some(message.id.clone());
            let message_id = message.id.clone();
            self.settings.mono_message_id = Some(message.id.clone());
            self.launch_message(message, cx);
            self.mobile_no_wake = outer;
            self.settings.mono_message_id = None;
            if !self.busy {
                self.fail_follow_up(&message_id, self.status.clone(), cx);
            }
        }
        cx.notify();
    }
    /// Starts `message` with its own one-shot mode, attachments and prompt.
    /// The user's next composer selection must not change a message already
    /// queued, and the message must not take the composer's.
    pub(super) fn launch_message(&mut self, message: Message, cx: &mut Context<Self>) {
        let previous = (
            self.settings.plan,
            self.settings.operator,
            self.settings.orchestrator,
        );
        self.settings.plan = message.mode.as_deref() == Some("plan");
        self.settings.operator = message.mode.as_deref() == Some("operator");
        self.settings.orchestrator = message.mode.as_deref() == Some("orchestrator");
        self.planning_orchestration = self.settings.orchestrator;
        self.orchestration_plan = None;
        self.orchestration_error = None;
        let composer_attachments = std::mem::take(&mut self.attachments);
        self.settings.attachments = message.attachments;
        let previous_prepared = self.settings.prepared_prompt.take();
        self.settings.prepared_prompt = message.prepared_prompt;
        (self.settings.automated, self.settings.automatic_resume) =
            (message.automated, message.automatic_resume);
        self.attending(message.attended, cx, |this, cx| {
            this.launch_prompt(message.text, cx)
        });
        self.settings.prepared_prompt = previous_prepared;
        self.attachments = composer_attachments;
        self.settings.attachments.clear();
        (
            self.settings.plan,
            self.settings.operator,
            self.settings.orchestrator,
        ) = previous;
    }
    pub(super) fn resume_queue(&mut self, cx: &mut Context<Self>) {
        if self.stopping {
            self.defer_history_action(|this, cx| this.resume_queue(cx), cx);
            return;
        }
        if self.busy || !self.follow_ups.state.paused || self.follow_ups.state.messages.is_empty() {
            return;
        }
        if self.is_remote() {
            // The cloud agent keeps its own history: a synthetic "continue" prompt would be
            // sent to it as a real message. Retry just releases the queue.
            self.follow_ups.state.paused = false;
            for message in &mut self.follow_ups.state.messages {
                message.error = None;
            }
            self.save_follow_ups(cx);
            self.pump_follow_ups(cx);
            cx.notify();
            return;
        }
        // Resume the interrupted provider turn before releasing its outbox,
        // matching App.tsx's queueStatus = "resuming" continuation.
        self.follow_ups.resuming = true;
        self.attending(true, cx, |this, cx| {
            this.launch_prompt("Continue from where you left off.".into(), cx)
        });
        if !self.busy {
            self.follow_ups.resuming = false;
        }
        cx.notify();
    }
    fn edit_queued(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.follow_ups.sending.as_ref() == Some(&id) {
            return;
        }
        let Some(message) = self
            .follow_ups
            .state
            .messages
            .iter()
            .find(|message| message.id == id)
        else {
            return;
        };
        let text = message.text.clone();
        let input = cx.new(|cx| {
            let mut input = input::Input::queued_message(cx);
            input.set_text(text, cx);
            input
        });
        let submit = cx.subscribe_in(
            &input,
            window,
            |this, _, _: &input::Submitted, window, cx| this.finish_queue_edit(true, window, cx),
        );
        window.focus(&input.focus_handle(cx), cx);
        self.follow_ups.edit = Some(QueueEdit {
            id,
            input,
            _submit: submit,
        });
        cx.notify();
    }
    fn finish_queue_edit(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.follow_ups.edit else {
            return;
        };
        if edit.input.read(cx).is_composing() {
            return;
        }
        if save {
            let (id, text) = (edit.id.clone(), edit.input.read(cx).content.to_string());
            if !self.rewrite_queued(&id, text, cx) {
                return;
            }
        }
        self.follow_ups.edit = None;
        window.focus(&self.input.focus_handle(cx), cx);
        if save {
            self.save_follow_ups(cx);
        } else {
            self.pump_follow_ups(cx);
        }
        cx.notify();
    }
    /// Gives the queued message `id` new words. False when that would leave it empty.
    fn rewrite_queued(&mut self, id: &str, text: String, cx: &mut Context<Self>) -> bool {
        let prepared = self.completion.read(cx).prepare_prompt(&text);
        let Some(message) = self
            .follow_ups
            .state
            .messages
            .iter_mut()
            .find(|m| m.id == id)
        else {
            return true;
        };
        if text.trim().is_empty() && message.attachments.is_empty() {
            return false;
        }
        // Images of the notes of an `@today/<key>` mention follow the text:
        // those of the old text go (matched by their unique stored file
        // name, as the queue keeps renamed copies), those of the new come.
        let completion = self.completion.read(cx);
        let gone: Vec<_> = completion
            .today_turn_images(&message.text, &[], true)
            .iter()
            .filter_map(|path| path.file_name().map(ToOwned::to_owned))
            .collect();
        message.attachments.retain(|path| {
            path.file_name()
                .is_none_or(|name| !gone.contains(&name.to_owned()))
        });
        let added = completion.today_turn_images(&text, &message.attachments, true);
        message.attachments.extend(added);
        message.replace_text(text, prepared);
        message.error = None;
        true
    }
    /// Takes the message `id` out of the queue, unless the provider is taking it right now.
    /// True when it was removed.
    pub(super) fn remove_queued(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if self.follow_ups.sending.as_deref() == Some(id) {
            return false;
        }
        let before = self.follow_ups.state.messages.len();
        self.follow_ups.state.messages.retain(|m| m.id != id);
        self.follow_ups.continuations.retain(|queued| queued != id);
        if self.follow_ups.requested.as_deref() == Some(id) {
            self.follow_ups.requested = self.follow_ups.continuations.front().cloned();
        }
        if self.follow_ups.edit.as_ref().is_some_and(|e| e.id == id) {
            self.follow_ups.edit = None;
        }
        let removed = self.follow_ups.state.messages.len() != before;
        if removed {
            self.save_follow_ups(cx);
        }
        removed
    }
    /// Whether the queue offers Steer, which sends a message now.
    fn queue_steers(&self) -> bool {
        Kind::from_id(&self.summary.provider).can_steer() && !self.is_remote()
    }
    /// The Steer button: the person sends the message `id` now.
    fn steer_queued(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.follow_ups.sending.as_deref() == Some(id) {
            return;
        }
        let busy = self.busy;
        if let Some(message) = self
            .follow_ups
            .state
            .messages
            .iter_mut()
            .find(|m| m.id == id)
        {
            if !message.can_steer() && busy {
                return;
            }
            message.steer = true;
            // The click is the person sending it.
            message.attended = true;
            message.error = None;
            self.follow_ups.requested = Some(id.to_owned());
            self.save_follow_ups(cx);
        }
    }
    /// Whether the saved queue is in memory, so a paired device may change it.
    pub fn mobile_queue_ready(&self) -> bool {
        self.loaded && !self.loading
    }
    /// Loads the conversation so its queue can be shown. A remote session is left alone:
    /// loading it would connect to its Host.
    pub fn mobile_load_queue(&mut self, cx: &mut Context<Self>) {
        if !self.is_remote() {
            self.load(cx);
        }
    }
    /// The queue as a paired device sees it, with what [`Self::message_queue`] would let a
    /// click do to each message.
    pub fn mobile_queue(&self) -> queue::Queue {
        let items = self
            .follow_ups
            .state
            .messages
            .iter()
            .map(|message| {
                let id = Some(message.id.as_str());
                let sending = self.follow_ups.sending.as_deref() == id;
                // Open in the desktop's own editor: its Save would undo a change from here.
                let editing = self.follow_ups.edit.as_ref().map(|e| e.id.as_str()) == id;
                queue::Item {
                    id: message.id.clone(),
                    version: queue::version(
                        &message.text,
                        &message.attachments,
                        message.mode.as_deref(),
                    ),
                    text: message.text.clone(),
                    attachments: message.attachments.iter().map(queue::attachment).collect(),
                    mode: message.mode.clone(),
                    internal: false,
                    failed: message.error.is_some(),
                    sending,
                    can_edit: !sending && !editing,
                    can_remove: !sending,
                    can_send: !sending
                        && !editing
                        && self.queue_steers()
                        && (message.can_steer() || !self.busy),
                }
            })
            .collect();
        queue::Queue {
            paused: self.follow_ups.state.paused && !self.follow_ups.resuming,
            items,
        }
    }
    /// A paired device's change to the queued message `id`, which it saw as `version`.
    /// The queue must be loaded.
    pub fn mobile_queue_action(
        &mut self,
        id: &str,
        version: &str,
        action: queue::Action,
        cx: &mut Context<Self>,
    ) -> queue::Outcome {
        if self.follow_ups.state.delivered.iter().any(|d| d == id) {
            return queue::Outcome::AlreadySent;
        }
        let items = self.mobile_queue().items;
        let outcome = queue::judge(items.iter().find(|i| i.id == id), version, &action);
        if outcome == queue::Outcome::Done {
            match action {
                queue::Action::Edit(text) => {
                    if !self.rewrite_queued(id, text, cx) {
                        return queue::Outcome::Unavailable;
                    }
                    self.save_follow_ups(cx);
                }
                queue::Action::Remove => {
                    self.remove_queued(id, cx);
                }
                queue::Action::Send => self.steer_queued(id, cx),
            }
            cx.emit(SessionChanged);
            cx.notify();
        }
        outcome
    }
    pub(super) fn message_queue(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let width = self.composer_anchor.get().map(|bounds| bounds.size.width);
        self.follow_ups.motion.retain(
            self.follow_ups
                .state
                .messages
                .iter()
                .map(|message| message.id.as_str()),
            !cx.reduce_motion() && width.is_some(),
        );
        if self.follow_ups.state.messages.is_empty() {
            return div().into_any_element();
        }
        let card_width = (width.unwrap_or_default() - px(16.)).max(px(0.));
        let row_width = (card_width - px(22.)).max(px(0.));
        let failed = self
            .follow_ups
            .state
            .messages
            .iter()
            .any(|m| m.error.is_some());
        let card = composer_shelf::card("message-queue-card", self.classic_layout)
            .debug_selector(|| "message-queue-card".into())
            .when(self.follow_ups.state.paused && !self.follow_ups.resuming, |d| d.child(
                div().h(px(28.)).flex().items_center().gap_2().border_b_1().border_color(content(0.1))
                    .child(icon("queue-pause", 14.))
                    .child(div().flex_1().min_w_0().truncate().child(if failed { "A message couldn't be sent" } else { "Queue paused because you interrupted" }))
                    .child(queue_button("queue-resume", if failed { "Retry queue" } else { "Resume queue" }, "queue-play").w_auto().px(px(6.)).gap(px(6.)).child(if failed { "Retry" } else { "Resume" }).on_click(cx.listener(|this, _, _, cx| this.resume_queue(cx))))
            ))
            .children(self.follow_ups.state.messages.iter().enumerate().map(|(index, message)| {
                let id = message.id.clone();
                let editing = self.follow_ups.edit.as_ref().filter(|edit| edit.id == id);
                let sending = self.follow_ups.sending.as_ref() == Some(&id);
                div().id(SharedString::from(format!("queued-{id}"))).role(Role::Group).aria_label(format!("Queued message: {}", message.label())).min_h(px(32.)).flex().items_center().gap(px(10.)).when(index > 0, |d| d.border_t_1().border_color(content(0.05)))
                    .child(icon("queue-list", 14.).text_color(content(0.35)))
                    .map(|row| if let Some(edit) = editing {
                        row.child(div().flex_1().min_w_0().px(px(6.)).py(px(2.)).rounded_md().border_1().border_color(content(0.3)).bg(content(0.05)).on_action(cx.listener(|this, _: &crate::chrome::DismissMenu, window, cx| { this.finish_queue_edit(false, window, cx); cx.stop_propagation(); })).child(edit.input.clone()))
                            .child(queue_button("queue-save", "Save queued message", "check").on_click(cx.listener(|this, _, window, cx| this.finish_queue_edit(true, window, cx))))
                            .child(queue_button("queue-cancel", "Cancel queued message edit", "close").on_click(cx.listener(|this, _, window, cx| this.finish_queue_edit(false, window, cx))))
                    } else {
                        let (steer, edit, remove) = (id.clone(), id.clone(), id);
                        row.child(div().flex_1().min_w_0().py_1().child(div().id("queued-message-text").role(Role::Label).aria_label(message.label()).truncate().text_color(content(0.75)).child(message.label())).when_some(self.queue_wait_note(message), |d, note| d.child(div().id("queue-wait").role(Role::Label).aria_label(note).text_color(content(0.45)).child(note))).when_some(message.error.clone(), |d, error| d.child(div().id("queue-error").role(Role::Alert).text_color(gpui::rgb(0xf87171)).child(error))))
                            .when(self.queue_steers(), |d| d.child(queue_button("queue-steer", "Steer queued message", "queue-steer").w_auto().px_2().gap(px(6.)).opacity(if sending { 0.4 } else { 1. }).child("Steer").on_click(cx.listener(move |this, _, _, cx| this.steer_queued(&steer, cx)))))
                            .child(queue_button("queue-edit", "Edit queued message", "pencil-edit").opacity(if sending { 0.4 } else { 1. }).on_click(cx.listener(move |this, _, window, cx| { if !sending { this.edit_queued(edit.clone(), window, cx); } })))
                            .child(queue_button("queue-remove", "Remove queued message", "trash").opacity(if sending { 0.4 } else { 1. }).on_click(cx.listener(move |this, _, _, cx| { this.remove_queued(&remove, cx); })))
                    })
                    .map(|row| self.follow_ups.motion.row(&message.id, row, row_width, window))
            }));
        composer_shelf::shelf("message-queue")
            .child(self.follow_ups.motion.card(card, card_width, window))
            .into_any_element()
    }
}

fn queue_button(
    id: &'static str,
    label: &'static str,
    glyph: &'static str,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .size(px(24.))
        .flex_shrink_0()
        .rounded_md()
        .flex()
        .items_center()
        .justify_center()
        .text_color(content(0.5))
        .hover(|s| s.bg(content(0.08)).text_color(content(0.9)))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(icon(glyph, 14.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, WindowHandle};
    use monocode_core::store::Store;
    use std::sync::Mutex;

    fn conversation(cx: &mut TestAppContext) -> WindowHandle<Conversation> {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let summary = store.create("codex", "/tmp").unwrap();
        cx.update(|cx| {
            input::bind(cx);
            cx.set_global(crate::prefs::Preferences {
                follow_up: "queue".into(),
                ..Default::default()
            });
            cx.open_window(Default::default(), |_, cx| {
                cx.new(|cx| {
                    let mut view = Conversation::new(summary, Arc::new(Mutex::new(store)), cx);
                    view.loaded = true;
                    view
                })
            })
            .unwrap()
        })
    }

    #[gpui::test]
    fn a_message_nobody_sent_is_not_steered_into_a_claude_turn(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.update_global::<crate::prefs::Preferences, _>(|prefs, _| {
                prefs.follow_up = "steer".into()
            })
        });
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.summary.provider = "claude".into();
                view.busy = true;
                view.follow_ups.ready = true;
                view.controls = Some(controls);
                view.install_transfer(view.settings.clone(), Some("from slack".into()), cx);
                assert!(!view.follow_ups.state.messages[0].attended);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| view.pump_follow_ups(cx))
            .unwrap();
        assert!(received.try_recv().is_err(), "it waits for its own turn");
        // What the person types is not held up behind it.
        window
            .update(cx, |view, _, cx| {
                view.input
                    .update(cx, |i, cx| i.set_text("typed".into(), cx));
                view.attending(true, cx, |view, cx| view.send(cx));
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| view.pump_follow_ups(cx))
            .unwrap();
        let Decision::Steer(steered) = received.try_recv().unwrap().decision else {
            panic!("expected the typed message to steer")
        };
        assert_eq!(steered.text, "typed");
    }

    /// A Chief command the owner just confirmed may join a turn that only waits for a
    /// background task. The same words from anywhere else wait, and the queue says why.
    #[gpui::test]
    fn only_a_confirmed_command_passes_a_background_task(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.summary.provider = "claude".into();
                view.busy = true;
                view.follow_ups.ready = true;
                view.controls = Some(controls);
                view.set_background(
                    vec![monocode_core::provider::BackgroundTask {
                        id: "dev".into(),
                        description: "Server".into(),
                        agent: false,
                        command: Some("npm run dev".into()),
                        started_at: 0,
                    }],
                    cx,
                );
                // Text that only says it is a confirmed command.
                view.chief_queue(
                    "[Chief command]\nThe owner confirmed this text:\nrun it".into(),
                    cx,
                )
                .unwrap();
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                view.pump_follow_ups(cx);
                let waiting = view.follow_ups.state.messages[0].clone();
                assert!(!waiting.attended && waiting.steer);
                assert!(
                    view.queue_wait_note(&waiting)
                        .is_some_and(|note| note.contains("background task"))
                );
            })
            .unwrap();
        assert!(received.try_recv().is_err());
        window
            .update(cx, |view, _, cx| {
                view.as_person(cx, |view, cx| view.chief_queue("confirmed".into(), cx))
                    .unwrap();
                let confirmed = view.follow_ups.state.messages[1].clone();
                assert!(confirmed.attended);
                assert_eq!(view.queue_wait_note(&confirmed), None);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| view.pump_follow_ups(cx))
            .unwrap();
        let Decision::Steer(steered) = received.try_recv().unwrap().decision else {
            panic!("expected the confirmed command to steer")
        };
        assert_eq!(steered.text, "confirmed");
    }

    #[gpui::test]
    fn queue_entrances_slide_above_a_stationary_composer_for_the_first_and_later_messages(
        cx: &mut TestAppContext,
    ) {
        use std::time::Duration;
        let window = conversation(cx);
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                view.summary.has_messages = true;
                view.busy = true;
                view.follow_ups.state.paused = true;
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        let bounds = |window: WindowHandle<Conversation>, cx: &mut TestAppContext| {
            window
                .update(cx, |view, window, _| {
                    let composer = window
                        .painted_quads()
                        .into_iter()
                        .find(|quad| {
                            (quad.corner_radii.top_left.0 / window.scale_factor() - 12.).abs() < 0.1
                                && quad.bounds.size.width.0 / window.scale_factor() > 300.
                        })
                        .expect("the composer surface must be painted");
                    (
                        f32::from(view.composer_anchor.get().unwrap().top()),
                        composer.bounds.top().0 / window.scale_factor(),
                    )
                })
                .unwrap()
        };
        let (mut queue_top, input_top) = bounds(window, cx);
        for (index, text) in ["First queued message", "A second queued message"]
            .into_iter()
            .enumerate()
        {
            window
                .update(cx, |view, _, cx| {
                    view.enqueue_follow_up(text.into(), None, cx);
                    view.follow_ups.motion.elapsed(Duration::ZERO);
                    cx.notify();
                })
                .unwrap();
            cx.refresh().unwrap();
            let (starting, composer) = bounds(window, cx);
            assert!(
                (composer - input_top).abs() < 1.,
                "the input must stay still"
            );
            assert!(
                (starting - queue_top).abs() < 8.,
                "the entrance starts behind the input"
            );

            window
                .update(cx, |view, _, cx| {
                    view.follow_ups.motion.elapsed(Duration::from_millis(40));
                    cx.notify();
                })
                .unwrap();
            cx.refresh().unwrap();
            let (middle, composer) = bounds(window, cx);
            assert!((composer - input_top).abs() < 1.);
            assert!(middle < starting - 5., "the queue must slide upward");

            window
                .update(cx, |view, _, cx| {
                    view.follow_ups.motion.elapsed(Duration::from_secs(1));
                    cx.notify();
                })
                .unwrap();
            cx.refresh().unwrap();
            let (settled, composer) = bounds(window, cx);
            assert!((composer - input_top).abs() < 1.);
            assert!(
                settled < middle - 5.,
                "the spring must settle into the full row height"
            );
            assert!(queue_top - settled >= if index == 0 { 60. } else { 30. });
            queue_top = settled;
        }
        cx.update(|cx| cx.set_reduce_motion(true));
        window
            .update(cx, |view, _, cx| {
                view.enqueue_follow_up("Reduced motion".into(), None, cx);
                cx.notify();
            })
            .unwrap();
        cx.refresh().unwrap();
        let (settled, composer) = bounds(window, cx);
        assert!((composer - input_top).abs() < 1.);
        assert!(
            queue_top - settled >= 30.,
            "Reduce Motion must reveal the full row immediately"
        );
    }

    #[gpui::test]
    fn submitted_modes_clear_after_queueing_and_do_not_leak_into_the_next_message(
        cx: &mut TestAppContext,
    ) {
        for mode in ["operator", "orchestrator", "plan"] {
            let window = conversation(cx);
            cx.run_until_parked();
            window
                .update(cx, |view, _, cx| {
                    view.busy = true;
                    view.follow_ups.state.paused = true;
                    view.toggle_mode(mode, cx);
                    let selected = view.input.read(cx).content.clone();
                    view.send(cx);
                    assert_eq!(
                        view.input.read(cx).content,
                        selected,
                        "an empty submission keeps its mode"
                    );
                    view.input
                        .update(cx, |i, cx| i.set_text(format!("/{mode} first message"), cx));
                    view.send(cx);
                    assert!(view.input.read(cx).content.is_empty());
                    assert!(
                        !view.settings.plan
                            && !view.settings.operator
                            && !view.settings.orchestrator
                    );
                    view.input
                        .update(cx, |i, cx| i.set_text("ordinary follow-up".into(), cx));
                    view.send(cx);
                    let messages = &view.follow_ups.state.messages;
                    assert_eq!(messages[0].mode.as_deref(), Some(mode));
                    assert_eq!(messages[0].text, "first message");
                    assert_eq!(messages[1].mode, None);
                    assert_eq!(messages[1].text, "ordinary follow-up");
                })
                .unwrap();
            cx.run_until_parked();
            window
                .update(cx, |view, _, _| {
                    let store = locked(&view.store).unwrap();
                    let saved = store.agent_settings(view.summary.id).unwrap().unwrap();
                    assert!(!saved.plan && !saved.operator && !saved.orchestrator);
                    let queue = store.follow_ups(view.summary.id).unwrap();
                    assert_eq!(queue.messages[0].mode.as_deref(), Some(mode));
                    assert_eq!(queue.messages[1].mode, None);
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn busy_sends_keep_their_order_attachments_and_edits_until_accepted(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.input
                    .update(cx, |i, cx| i.set_text("first".into(), cx));
                view.attachments.push("/tmp/image.png".into());
                view.send(cx);
                view.input
                    .update(cx, |i, cx| i.set_text("second".into(), cx));
                view.send(cx);
                assert!(view.input.read(cx).content.is_empty());
                assert_eq!(
                    view.follow_ups
                        .state
                        .messages
                        .iter()
                        .map(|m| m.text.as_str())
                        .collect::<Vec<_>>(),
                    ["first", "second"]
                );
            })
            .unwrap();
        cx.run_until_parked();
        assert!(received.try_recv().is_err());
        window
            .update(cx, |view, w, cx| {
                let id = view.follow_ups.state.messages[0].id.clone();
                view.edit_queued(id, w, cx);
                view.follow_ups
                    .edit
                    .as_ref()
                    .unwrap()
                    .input
                    .update(cx, |i, cx| i.set_text("edited 🙂\nwith detail".into(), cx));
                view.follow_ups.ready = true;
                view.follow_ups.state.messages[0].steer = true;
                view.pump_follow_ups(cx);
                assert!(
                    received.try_recv().is_err(),
                    "editing the head must block delivery"
                );
                view.finish_queue_edit(true, w, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let control = received.try_recv().unwrap();
        let Decision::Steer(message) = control.decision else {
            panic!("expected steering");
        };
        assert_eq!(message.text, "edited 🙂\nwith detail");
        assert_eq!(
            message.attachments,
            [std::path::PathBuf::from("/tmp/image.png")]
        );
        window
            .update(cx, |view, _, cx| {
                assert_eq!(
                    view.follow_ups.state.messages.len(),
                    2,
                    "a write to the control channel is not an acceptance"
                );
                view.follow_up_delivered(&message.id, cx);
                assert_eq!(view.follow_ups.state.messages[0].text, "second");
                assert!(view.follow_ups.sending.is_none());
            })
            .unwrap();
    }

    #[gpui::test]
    fn stop_pauses_the_queue_and_retires_its_controls(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.input
                    .update(cx, |input, cx| input.set_text("keep this".into(), cx));
                view.send(cx);
                view.stop(cx);
                assert!(view.stopping);
                assert!(view.follow_ups.state.paused);
                assert!(!view.follow_ups.ready);
                assert!(view.controls.is_none());
                assert_eq!(view.follow_ups.state.messages[0].text, "keep this");
            })
            .unwrap();
        cx.run_until_parked();
        assert!(matches!(
            received.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
    }

    #[gpui::test]
    fn a_devices_send_now_steers_once_and_waits_for_the_desktops_editor(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.follow_ups.ready = true;
                view.controls = Some(controls);
                view.enqueue_follow_up("later".into(), None, cx);
                view.enqueue_follow_up("plan it".into(), Some("plan".into()), cx);
            })
            .unwrap();
        cx.run_until_parked();
        let item = window
            .update(cx, |view, _, _| view.mobile_queue().items)
            .unwrap();
        assert!(item[0].can_send);
        assert!(!item[1].can_send, "a mode cannot steer a running turn");
        assert_eq!(item[1].mode.as_deref(), Some("plan"));
        let (id, version) = (item[0].id.clone(), item[0].version.clone());
        window
            .update(cx, |view, window, cx| {
                view.edit_queued(id.clone(), window, cx);
                let refused = view.mobile_queue_action(&id, &version, queue::Action::Send, cx);
                assert_eq!(refused, queue::Outcome::Unavailable);
                view.finish_queue_edit(false, window, cx);
                let sent = view.mobile_queue_action(&id, &version, queue::Action::Send, cx);
                assert_eq!(sent, queue::Outcome::Done);
                // A second tap before the save lands asks for the same message again.
                view.mobile_queue_action(&id, &version, queue::Action::Send, cx);
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                view.pump_follow_ups(cx);
                let again = view.mobile_queue_action(&id, &version, queue::Action::Send, cx);
                assert_eq!(again, queue::Outcome::AlreadySent);
            })
            .unwrap();
        cx.run_until_parked();
        let Decision::Steer(steered) = received.try_recv().unwrap().decision else {
            panic!("expected the message to steer")
        };
        assert_eq!(steered.text, "later");
        assert!(received.try_recv().is_err(), "it is sent once");
    }

    #[gpui::test]
    fn a_rejected_steer_keeps_its_text_for_retry(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.update_global::<crate::prefs::Preferences, _>(|prefs, _| {
                prefs.follow_up = "steer".into()
            });
        });
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.follow_ups.ready = true;
                view.input
                    .update(cx, |input, cx| input.set_text("keep this".into(), cx));
                view.send(cx);
            })
            .unwrap();
        cx.run_until_parked();
        let id = received.try_recv().unwrap().id;
        window
            .update(cx, |view, _, cx| {
                view.fail_follow_up(&id, "Rejected by provider".into(), cx);
                assert!(view.follow_ups.state.paused);
                assert_eq!(view.follow_ups.state.messages[0].text, "keep this");
                assert_eq!(
                    view.follow_ups.state.messages[0].error.as_deref(),
                    Some("Rejected by provider")
                );
            })
            .unwrap();
    }

    fn alternate_send(cx: &mut TestAppContext, follow_up: &str, text: &str) -> bool {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.update_global::<crate::prefs::Preferences, _>(|prefs, _| {
                prefs.follow_up = follow_up.into()
            })
        });
        window
            .update(cx, |view, window, cx| {
                view.busy = true;
                view.input
                    .update(cx, |input, cx| input.set_text(text.into(), cx));
                window.focus(&view.input.focus_handle(cx), cx);
            })
            .unwrap();
        cx.run_until_parked();
        let modifier = if cfg!(target_os = "macos") {
            "cmd"
        } else {
            "ctrl"
        };
        cx.simulate_keystrokes(window.into(), &format!("{modifier}-enter"));
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                assert!(view.input.read(cx).content.is_empty());
                let messages = &view.follow_ups.state.messages;
                assert_eq!(messages.len(), 1);
                assert!(text.ends_with(messages[0].text.as_str()));
                messages[0].steer
            })
            .unwrap()
    }

    #[gpui::test]
    fn the_submit_icon_shows_whether_enter_steers_or_queues(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let action = |cx: &mut TestAppContext, follow_up: &str, alternate: bool| {
            cx.update(|cx| {
                cx.update_global::<crate::prefs::Preferences, _>(|prefs, _| {
                    prefs.follow_up = follow_up.into()
                })
            });
            window
                .update(cx, |view, _, cx| view.follow_up_action(alternate, cx))
                .unwrap()
                .map(|(label, _)| label)
        };
        assert_eq!(action(cx, "steer", false), None, "idle sends start a turn");
        window.update(cx, |view, _, _| view.busy = true).unwrap();
        assert_eq!(action(cx, "steer", false), Some("Steer"));
        assert_eq!(action(cx, "steer", true), Some("Queue"));
        assert_eq!(action(cx, "queue", false), Some("Queue"));
        assert_eq!(action(cx, "queue", true), Some("Steer"));
        window
            .update(cx, |view, _, _| view.settings.plan = true)
            .unwrap();
        assert_eq!(
            action(cx, "queue", true),
            Some("Queue"),
            "modes always queue"
        );
    }

    #[gpui::test]
    fn alternate_steer_delivers_past_queued_message(cx: &mut TestAppContext) {
        let window = conversation(cx);
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.follow_ups.ready = true;
                view.input
                    .update(cx, |input, cx| input.set_text("queued".into(), cx));
                view.send(cx);
                view.input
                    .update(cx, |input, cx| input.set_text("steering".into(), cx));
                view.send_follow_up(true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let control = received
            .try_recv()
            .expect("steering message must be delivered");
        let Decision::Steer(message) = control.decision else {
            panic!("expected steering")
        };
        assert_eq!(message.text, "steering");
        window
            .update(cx, |view, _, cx| {
                view.follow_up_delivered(&message.id, cx);
                assert_eq!(view.follow_ups.state.messages[0].text, "queued");
            })
            .unwrap();
    }

    #[gpui::test]
    fn plain_steer_delivers_past_queued_message(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.update_global::<crate::prefs::Preferences, _>(|prefs, _| {
                prefs.follow_up = "steer".into()
            })
        });
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.busy = true;
                view.controls = Some(controls);
                view.follow_ups.ready = true;
                view.input
                    .update(cx, |input, cx| input.set_text("queued".into(), cx));
                view.send_follow_up(true, cx);
                view.input
                    .update(cx, |input, cx| input.set_text("steering".into(), cx));
                view.send(cx);
            })
            .unwrap();
        cx.run_until_parked();
        let control = received
            .try_recv()
            .expect("steering message must be delivered");
        let Decision::Steer(message) = control.decision else {
            panic!("expected steering")
        };
        assert_eq!(message.text, "steering");
        window
            .update(cx, |view, _, cx| {
                view.follow_up_delivered(&message.id, cx);
                assert_eq!(view.follow_ups.state.messages[0].text, "queued");
            })
            .unwrap();
    }

    #[gpui::test]
    fn modifier_click_inverts_both_follow_up_preferences(cx: &mut TestAppContext) {
        for (preference, expected) in [("steer", false), ("queue", true)] {
            let window = conversation(cx);
            cx.update(|cx| {
                cx.update_global::<crate::prefs::Preferences, _>(|prefs, _| {
                    prefs.follow_up = preference.into()
                })
            });
            window
                .update(cx, |view, _, cx| {
                    view.summary.has_messages = true;
                    view.busy = true;
                    view.input
                        .update(cx, |input, cx| input.set_text("message".into(), cx));
                    cx.notify();
                })
                .unwrap();
            let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
            visual.refresh().unwrap();
            let bounds = visual.debug_bounds("send-or-stop").unwrap();
            let modifiers = gpui::Modifiers {
                platform: cfg!(target_os = "macos"),
                control: !cfg!(target_os = "macos"),
                ..Default::default()
            };
            visual.simulate_click(bounds.center(), modifiers);
            visual.run_until_parked();
            window
                .update(visual, |view, _, _| {
                    assert_eq!(view.follow_ups.state.messages[0].steer, expected)
                })
                .unwrap();
        }
    }

    #[gpui::test]
    fn cmd_enter_queues_when_follow_ups_steer(cx: &mut TestAppContext) {
        assert!(!alternate_send(cx, "steer", "after this turn"));
    }

    #[gpui::test]
    fn cmd_enter_steers_when_follow_ups_queue(cx: &mut TestAppContext) {
        assert!(alternate_send(cx, "queue", "change course"));
    }

    #[gpui::test]
    fn cmd_enter_cannot_steer_a_mode_turn(cx: &mut TestAppContext) {
        assert!(!alternate_send(cx, "queue", "/plan sketch it first"));
    }

    #[gpui::test]
    fn draft_commands_save_without_starting_an_agent_and_remove_restores_a_blank(
        cx: &mut TestAppContext,
    ) {
        let window = conversation(cx);
        window
            .update(cx, |view, _, cx| {
                view.input.update(cx, |i, cx| {
                    i.set_text(" /DRAFT Explore this later".into(), cx)
                });
                view.attachments.push("/tmp/note.txt".into());
                view.send(cx);
                assert!(!view.busy);
                assert!(view.summary.has_messages);
                assert!(
                    view.transcript.read(cx).source_rows().is_empty(),
                    "saved drafts must never enter provider history"
                );
                assert_eq!(
                    view.follow_ups.state.draft.as_ref().unwrap().text,
                    "Explore this later"
                );
                assert!(view.input.read(cx).content.is_empty());
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, cx| {
                let saved = locked(&view.store)
                    .unwrap()
                    .follow_ups(view.summary.id)
                    .unwrap();
                assert_eq!(
                    saved.draft.unwrap().attachments,
                    [std::path::PathBuf::from("/tmp/note.txt")]
                );
                view.input
                    .update(cx, |i, cx| i.set_text("my next message".into(), cx));
                view.draft_action(false, cx);
                assert!(!view.summary.has_messages);
                assert_eq!(view.input.read(cx).content, "my next message");
            })
            .unwrap();
        cx.run_until_parked();
        window
            .update(cx, |view, _, _| {
                assert!(!locked(&view.store).unwrap().sessions().unwrap()[0].has_messages);
            })
            .unwrap();
    }

    #[gpui::test]
    fn sending_a_saved_draft_preserves_the_new_composer(cx: &mut TestAppContext) {
        let window = conversation(cx);
        cx.update(|cx| {
            cx.update_global::<crate::prefs::Preferences, _>(|prefs, _| {
                prefs.follow_up = "steer".into()
            })
        });
        let (controls, received) = std::sync::mpsc::channel();
        window
            .update(cx, |view, _, cx| {
                view.input
                    .update(cx, |i, cx| i.set_text("/draft send later".into(), cx));
                view.send(cx);
                view.busy = true;
                view.follow_ups.ready = true;
                view.controls = Some(controls);
                view.input
                    .update(cx, |i, cx| i.set_text("keep typing".into(), cx));
                view.attachments.push("/tmp/new-file.txt".into());
                view.draft_action(true, cx);
            })
            .unwrap();
        cx.run_until_parked();
        let control = received.try_recv().unwrap();
        let Decision::Steer(message) = control.decision else {
            panic!("expected saved draft");
        };
        assert_eq!(message.text, "send later");
        assert!(message.attachments.is_empty());
        window
            .update(cx, |view, _, cx| {
                assert_eq!(view.input.read(cx).content, "keep typing");
                assert_eq!(
                    view.attachments,
                    [std::path::PathBuf::from("/tmp/new-file.txt")]
                );
                assert!(view.follow_ups.state.draft.is_none());
            })
            .unwrap();
    }
}
