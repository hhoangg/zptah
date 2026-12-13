use super::accounts::ACCOUNT_UNAVAILABLE;
use super::*;
use gpui::{App, EntityInputHandler};
use monocode_core::mono::{Message, Mono};
use std::path::PathBuf;
/// The stop flag of a running Compact summary: set when the thread's view goes away (the thread is
/// closed or its Mono is deleted), so the provider call does not outlive it.
#[derive(Default)]
pub(super) struct CompactCancel(pub(super) Arc<AtomicBool>);
impl Drop for CompactCancel {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
#[derive(Default)]
pub(super) struct ChatState {
    pub(super) pending: Vec<Message>,
    pub(super) delivered: std::collections::HashSet<String>,
    pub(super) sending: Option<String>,
    pub(super) failed: Vec<(String, String)>,
    pub(super) external: Option<(String, bool)>,
    /// ModelPicker with `hideSettings`: the model list opens on its own.
    pub(super) models: Option<(Entity<ModelList>, Vec<Subscription>)>,
    /// The setting pills' anchors, by `ComposerMenu::Setting` index.
    pub(super) setting_anchors: Vec<AnchorSlot>,
    /// Drawn as the body of a thread page (spec 10.3): the first user row is the root post the
    /// page draws itself, there is no greeting, and the composer is the page's own widget.
    pub(super) thread_page: bool,
    /// The hidden draft session behind a composer that has no thread (the channel's or a
    /// report's reply box): nothing is ever sent to it, so a slash command is refused.
    pub(super) draft: bool,
    /// The model picker offers this conversation's account first (a Threads Mono's thread and
    /// channel composers), and a failed message with an account error offers Switch account.
    pub(super) account_row: bool,
    /// Opens the account list when the transcript's Switch account is clicked.
    pub(super) switch_account_sub: Option<Subscription>,
    /// Re-reads whether there is another account to switch to when the accounts change.
    pub(super) accounts_sub: Option<Subscription>,
    /// Compact thread (6.1): the summary is being made.
    pub(super) compacting: bool,
    pub(super) compact_cancel: CompactCancel,
    /// Why the last Compact did nothing, shown in the thread until the next one starts.
    pub(super) compact_notice: Option<String>,
    /// Tests make the summary themselves instead of calling a provider.
    #[cfg(any(test, feature = "test-support"))]
    pub(super) summarizer: Option<super::compact::Summarizer>,
}
/// The Permissions menu of a Mono's chat for `provider`, with `current` checked. `busy` adds the
/// note that a change applies to the next turn. A Threads Mono's settings page draws it without
/// a conversation.
pub fn mono_access_menu(
    provider: Kind,
    current: monocode_core::agent::AccessMode,
    busy: bool,
) -> Vec<MenuItem> {
    let mut items = vec![
        MenuAction::new("access:read-only", "Read-only")
            .icon("square-lock")
            .description("Inspect without changing files.")
            .checked(current == AccessMode::ReadOnly)
            .into(),
    ];
    items.extend(ACCESS_MODES.iter().map(|(id, label, hint, glyph)| {
                let hint = match (provider,*id) {
                    (Kind::Cursor,"supervised") => "Confirm commands using Cursor's permission policy; Cursor may accept edits automatically.",
                    (Kind::Pi | Kind::Omp,_) => "Tool confirmations follow this provider's configured extensions.",
                    _ => *hint,
                };
                let action = MenuAction::new(format!("access:{id}"), *label)
                    .icon(glyph)
                    .description(hint)
                    .checked(current.id() == *id);
                MenuItem::from(if *id == "full-access" {
                    action.icon_color(tint(AMBER_400, 0.9))
                } else {
                    action
                })
            }));
    if busy {
        items.push(MenuItem::Note("Changes apply to the next turn.".into()));
    }
    items
}
/// The emoji the Add menu offers where the system has no character palette to open.
const QUICK_EMOJI: [&str; 8] = ["👍", "❤️", "🙂", "🎉", "👀", "✨", "🙏", "🚀"];
/// The Mono's greeting before its first message: its avatar, name and a line about its projects.
/// Shared by the Mono chat and an empty channel.
pub fn mono_greeting(mono: &Mono, status: &str) -> AnyElement {
    let name = mono.label();
    div().flex().flex_col().items_center().justify_center().px_6().py_12()
                .child(crate::avatar::avatar(&mono.mascot, mono.color, status, 56., false))
                .child(div().mt(px(-8.)).h(px(32.)).px(px(14.)).flex().items_center().rounded_full().border_1().border_color(content(0.14)).bg(content(0.06)).text_size(px(13.)).font_weight(gpui::FontWeight::SEMIBOLD).child(name))
                .child(div().mt_3().max_w(px(384.)).text_center().text_size(px(13.)).line_height(px(21.)).text_color(content(0.5)).child(if mono.projects.is_empty(){"Add the projects I should work on in my settings, or just ask me something.".into()}else{format!("I can see every session, note and folder in {}. Ask what’s going on, or hand me work.",mono.projects.iter().map(|p|std::path::Path::new(p).file_name().unwrap_or_default().to_string_lossy()).collect::<Vec<_>>().join(", "))}))
        .into_any_element()
}
pub struct Submitted {
    pub text: String,
    pub attachments: Vec<PathBuf>,
}
pub struct QueueChanged {
    pub id: String,
    pub remove: bool,
}
/// How a turn a workflow run waits for ended.
pub enum TurnEnd {
    Completed,
    /// Stopped by the user or the run.
    Cancelled,
    /// The turn ended in an error; the text is the conversation's status.
    Failed(String),
}
pub struct WorkflowTurn {
    pub end: TurnEnd,
    /// The final assistant message of the turn.
    pub reply: String,
}
impl EventEmitter<QueueChanged> for Conversation {}
impl EventEmitter<Submitted> for Conversation {}
impl Conversation {
    /// App launches are saved before installing a view. Reuse the normal durable
    /// draft/queue path instead of submitting an unrecorded seed prompt.
    pub fn install_app_launch(&mut self, settings: Settings, send: bool, cx: &mut Context<Self>) {
        if !self.history_ready() || self.cloud_start_blocks() {
            self.defer_history_action(
                move |this, cx| this.install_app_launch(settings, send, cx),
                cx,
            );
            // A stopped codespace never loads in the background: wake it, as a send would.
            if send && !self.cloud_start_blocks() {
                self.reconnect_cloud(cx);
            }
            return;
        }
        self.install_transfer(settings, None, cx);
        if self.is_remote() {
            if send {
                self.send_remote_app_prompt(cx);
            } else {
                self.show_remote_app_draft(cx);
            }
        } else if send {
            self.draft_action(true, cx);
        }
        cx.emit(SessionChanged);
    }
    pub fn save_app_draft(&mut self, prompt: String, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_text(prompt, cx));
        self.save_message_draft(cx);
    }
    pub fn stop_app_session(&mut self, cx: &mut Context<Self>) {
        if self.needs_history_restore() {
            self.stop_if_busy(cx);
            self.defer_history_action(|this, cx| this.stop_app_session(cx), cx);
            return;
        }
        self.stop_if_busy(cx);
        self.follow_ups.state.paused = true;
        self.follow_ups.ready = false;
        self.follow_ups.requested = None;
        self.save_follow_ups(cx);
    }
    pub fn mono_quote(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            return;
        }
        self.input.update(cx, |i, cx| {
            i.set_text(
                monocode_core::composer::append_selection_quote(&i.content, text),
                cx,
            );
        });
        window.focus(&self.input.focus_handle(cx), cx);
    }
    pub fn mono_external_pending(&self) -> bool {
        self.mono_ui.external.is_some()
    }
    pub fn mono_external_send(
        &mut self,
        prompt: String,
        draft: bool,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if self.cloud_locked {
            return Err(crate::chrome::CLOUD_ARCHIVING.into());
        }
        if self.auto_stopping {
            return Err(super::auto_stop::AUTO_STOPPING.into());
        }
        if self.move_locked {
            return Err(MOVE_PAUSED.into());
        }
        if self.busy
            || self.stopping
            || self.mono_ui.external.is_some()
            || self.has_saved_draft()
            || !self.input.read(cx).content.trim().is_empty()
        {
            return Err("Session is busy or has an unsent draft".into());
        }
        self.mono_ui.external = Some((prompt, draft));
        if self.history_ready() {
            self.mono_flush_external(cx);
        } else {
            self.load(cx);
        }
        cx.emit(SessionChanged);
        Ok(())
    }
    /// Puts back what the owner submitted to the Chief when it could not be sent, in front of
    /// anything typed since.
    pub fn chief_restore_composer(
        &mut self,
        text: String,
        attachments: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let typed = self.input.read(cx).content.to_string();
        let restored = if typed.trim().is_empty() {
            text
        } else {
            format!("{text}\n{typed}")
        };
        self.input
            .update(cx, |input, cx| input.set_text(restored, cx));
        self.attachments.splice(0..0, attachments);
        cx.notify();
    }
    /// Where a queued follow-up message stands, for the Chief's commands.
    pub fn follow_up_status(&self, id: &str) -> FollowUpStatus {
        if self.follow_ups.state.messages.iter().any(|m| m.id == id)
            || self
                .follow_ups
                .state
                .draft
                .as_ref()
                .is_some_and(|m| m.id == id)
        {
            FollowUpStatus::Queued
        } else if !self.loaded || self.loading {
            // The queue of a session still loading is not known yet.
            FollowUpStatus::Queued
        } else if self.follow_ups.state.delivered.iter().any(|d| d == id) {
            FollowUpStatus::Delivered
        } else {
            FollowUpStatus::Gone
        }
    }
    /// Withdraws a queued command (a revoke of the desktop that sent it): it leaves the queue
    /// unless the provider is taking it right now. True when it was removed.
    pub fn chief_dequeue(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        if self.follow_ups.sending.as_deref() == Some(id) {
            return false;
        }
        let before = self.follow_ups.state.messages.len();
        self.follow_ups.state.messages.retain(|m| m.id != id);
        self.follow_ups.continuations.retain(|queued| queued != id);
        if self.follow_ups.requested.as_deref() == Some(id) {
            self.follow_ups.requested = self.follow_ups.continuations.front().cloned();
        }
        let removed = self.follow_ups.state.messages.len() != before;
        if removed {
            self.save_follow_ups(cx);
            cx.notify();
        }
        removed
    }
    /// What the agent said last this turn, for the Chief to keep on a command it relayed.
    pub fn chief_final_reply(&self, cx: &gpui::App) -> String {
        monocode_core::response::final_reply(self.transcript.read(cx).source_rows())
    }
    /// The prompts launched so far, with no provider started from now on.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_hold_launches(&mut self) {
        self.hold_launches = true;
    }
    /// `test_hold_launches`, and a recorded send leaves the chat busy like a real turn.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_hold_launches_running(&mut self) {
        self.hold_launches = true;
        self.hold_running = true;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_launched(&self) -> Vec<String> {
        self.launched.clone()
    }
    /// The files waiting in the composer.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_attachments(&self) -> Vec<PathBuf> {
        self.attachments.clone()
    }
    /// Pauses the follow-up queue, as interrupting a turn does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_pause_queue(&mut self) {
        self.follow_ups.state.paused = true;
    }
    /// The ids waiting in the follow-up queue.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_queued_follow_ups(&self) -> Vec<String> {
        self.follow_ups
            .state
            .messages
            .iter()
            .map(|m| m.id.clone())
            .collect()
    }
    /// Marks a queued message as the one the provider is taking right now.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_mark_sending(&mut self, id: &str) {
        self.follow_ups.sending = Some(id.to_owned());
    }
    /// The provider accepted a queued message.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_follow_up_delivered(&mut self, id: &str, cx: &mut Context<Self>) {
        self.follow_up_delivered(id, cx);
    }
    /// The owner removed a queued message.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_remove_follow_up(&mut self, id: &str) {
        self.follow_ups.state.messages.retain(|m| m.id != id);
    }
    /// A cloud session whose workspace is not connected: a send to it needs a wake.
    pub fn chief_cloud_asleep(&self) -> bool {
        self.is_cloud_session() && !self.remote_state.online
    }
    /// The session's follow-up queue is paused (the owner interrupted a turn), so a queued
    /// command waits until the owner resumes it.
    pub fn chief_queue_paused(&self) -> bool {
        self.follow_ups.state.paused
    }
    /// The model list of the Chief's chat: Claude's only, whatever harness the chat is on at
    /// this moment (a failed correction must not leave the picker on the wrong one).
    pub(super) fn chief_model_list(&self, cx: &mut Context<ModelList>) -> ModelList {
        let on_claude = self.summary.provider == Kind::Claude.id();
        ModelList::new_only(
            Kind::Claude,
            self.model.clone().filter(|_| on_claude),
            &self.summary.cwd,
            if on_claude {
                self.settings.account.clone()
            } else {
                Default::default()
            },
            cx,
        )
    }
    /// Whether this is the Chief's own chat.
    pub fn is_chief_chat(&self) -> bool {
        self.settings.mono.as_ref().is_some_and(|m| m.is_chief())
    }
    /// Whether the chat still has anything of another harness: it is not on Claude, or a
    /// switch or handoff from another harness is pending.
    pub fn chief_needs_correction(&self) -> bool {
        let claude = Kind::Claude.id();
        self.summary.provider != claude
            || self
                .settings
                .pending_provider_switch
                .as_ref()
                .is_some_and(|pending| pending.from != claude)
            || self
                .settings
                .handoff
                .as_ref()
                .is_some_and(|handoff| handoff.from != claude)
    }
    /// Moves a chat saved on another harness back to Claude Code, the only harness the Chief
    /// can run on: provider (and the store row), the Chief's model or the app's Claude default
    /// (a model of another harness is never carried over), and no pending switch or handoff.
    /// The account is not set here: a switch back restores the old Claude thread with its
    /// account, and the owner of the Chief moves it later through `switch_account`, which
    /// carries the thread (`Monos::chief_reconcile_account`). Does nothing to a chat that is fine. Returns false when it
    /// could not be applied now (a handoff is being prepared); the caller retries later.
    pub fn chief_correct(
        &mut self,
        chief: &monocode_core::mono::chief::Chief,
        default_model: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.chief_needs_correction() {
            return true;
        }
        if self.summary.provider != Kind::Claude.id() {
            let model = chief.model.clone().or(default_model);
            if self
                .mono_config(Kind::Claude, model, std::collections::HashMap::new(), cx)
                .is_err()
            {
                return false;
            }
        }
        self.settings.pending_provider_switch = None;
        self.settings.handoff = None;
        self.save_settings(cx);
        cx.notify();
        true
    }
    /// Applies the Chief's model and effort to its open chat, as a Mono's settings do: the next
    /// turn reads them and a reply still going is untouched. A chat on another harness is
    /// corrected first ([`Conversation::chief_correct`]). `default_model` is the app's choice
    /// for Claude, used while the Chief names no model.
    pub fn chief_apply_settings(
        &mut self,
        chief: &monocode_core::mono::chief::Chief,
        default_model: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let corrected = self.chief_correct(chief, default_model.clone(), cx);
        let model = chief.model.clone().or(default_model);
        if corrected && self.model != model {
            let _ = self.mono_config(Kind::Claude, model, std::collections::HashMap::new(), cx);
        }
        // A chat that answers at once: low effort unless the owner chose otherwise.
        let effort = chief.effort.clone().unwrap_or_else(|| "low".into());
        if self.settings.effort.as_deref() != Some(effort.as_str()) {
            self.settings
                .model_settings
                .retain(|key, _| !is_effort_key(key));
            self.settings.effort = Some(effort);
            self.save_settings(cx);
            cx.notify();
        }
        corrected
    }
    /// A command the app puts into the session on the owner's behalf (a Chief command): the
    /// message is queued behind what the session is doing, and the owner's composer text,
    /// attachments and saved draft stay as they are. Returns the queued message's id.
    pub fn chief_queue(
        &mut self,
        prompt: String,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        if self.cloud_locked {
            return Err(crate::chrome::CLOUD_ARCHIVING.into());
        }
        if self.auto_stopping {
            return Err(super::auto_stop::AUTO_STOPPING.into());
        }
        if self.move_locked {
            return Err(MOVE_PAUSED.into());
        }
        if !self.history_ready() {
            self.load(cx);
        }
        let composer = std::mem::take(&mut self.attachments);
        self.enqueue_follow_up(prompt, None, cx);
        self.attachments = composer;
        let id = self
            .follow_ups
            .state
            .messages
            .last()
            .map(|m| m.id.clone())
            .ok_or("The message could not be queued")?;
        if !self.busy {
            self.pump_follow_ups(cx);
        }
        cx.emit(SessionChanged);
        cx.notify();
        Ok(id)
    }
    /// The owner's confirmed Chief command for an unowned session, put in as a web send is:
    /// sent now when the session is idle, else queued. `Some(id)` is the queued message.
    /// A cloud workspace that is not connected holds the message in the queue; the caller wakes
    /// it ([`Conversation::chief_cloud_asleep`]), as any send does.
    pub fn chief_direct(
        &mut self,
        prompt: String,
        cx: &mut Context<Self>,
    ) -> Result<Option<String>, String> {
        if self.chief_must_queue(cx) || !self.history_ready() || self.chief_cloud_asleep() {
            return self.chief_queue(prompt, cx).map(Some);
        }
        if self.cloud_locked {
            return Err(crate::chrome::CLOUD_ARCHIVING.into());
        }
        if self.auto_stopping {
            return Err(super::auto_stop::AUTO_STOPPING.into());
        }
        if self.move_locked {
            return Err(MOVE_PAUSED.into());
        }
        self.mobile_no_wake = true;
        self.submit_from_remote_now(prompt, Vec::new(), cx);
        self.mobile_no_wake = false;
        Ok(None)
    }
    /// Whether a send that must not disturb the owner has to wait: the session works, or the
    /// owner has an unsent message or draft here.
    pub fn chief_must_queue(&self, cx: &gpui::App) -> bool {
        self.busy
            || self.stopping
            || self.preparing_worktree
            || self.attaching
            || self.mono_ui.external.is_some()
            || self.has_saved_draft()
            || !self.input.read(cx).content.trim().is_empty()
            || !self.attachments.is_empty()
            || self.editing_last_turn.pending()
            || self.settings.pending_provider_switch.is_some()
            || !self.follow_ups.state.messages.is_empty()
    }
    pub(super) fn mono_flush_external(&mut self, cx: &mut Context<Self>) {
        if !self.history_ready() || self.stopping {
            return;
        }
        if let Some((prompt, draft)) = self.mono_ui.external.take() {
            if draft {
                self.input.update(cx, |i, cx| i.set_text(prompt, cx));
            } else {
                self.install_transfer(self.settings.clone(), Some(prompt), cx);
            }
        }
    }
    /// A tool asking to run, as a provider update would add it; `announce`
    /// also tells the shell, as a real update does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_ask_approval(&mut self, id: &str, announce: bool, cx: &mut Context<Self>) {
        self.approvals.push_back(Approval {
            id: id.into(),
            title: "Run a command?".into(),
            detail: "git status --short".into(),
            can_remember: true,
            can_allow_once: true,
        });
        if announce {
            cx.emit(SessionChanged);
            cx.notify();
        }
    }
    pub fn mono_attention(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .child(self.approval_shelf(window, cx))
            .when_some(self.questions.front(), |d, (card, _)| {
                d.child(div().mb_2().child(card.clone()))
            })
            .into_any_element()
    }
    pub fn configure_mono(
        &mut self,
        mono: Mono,
        root: PathBuf,
        environment: std::collections::HashMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        self.input
            .update(cx, |input, cx| input.mono_composer(&mono.label(), cx));
        let name = mono.label();
        self.transcript
            .update(cx, |t, _| t.mono_mode(&mono.mascot, mono.color, &name));
        self.settings.environment = environment;
        self.mono_ui.pending = mono.outbox.clone();
        self.mono_ui
            .delivered
            .retain(|id| mono.outbox.iter().any(|m| &m.id == id));
        self.sync_mono_pending(cx);
        // Only a Mono's composer knows `@workflow/`; no other conversation ever gets this.
        let workflows = crate::runtime::locked(&self.store)
            .ok()
            .map(|store| monocode_core::mono::workflows::global::WorkflowsDir::for_store(&store));
        let mono_id = mono.id.clone();
        self.completion.update(cx, |completion, cx| {
            if let Some(workflows) = workflows {
                completion.set_mono(workflows, mono_id, cx)
            }
        });
        let browser_database = crate::runtime::locked(&self.store).ok().and_then(|store| {
            monocode_core::mono::browser::MonoBrowserStore::for_store(&store)
                .ok()
                .map(|secrets| secrets.database().to_path_buf())
        });
        self.settings.mono = Some(monocode_core::agent::MonoContext {
            mono,
            root,
            executable: std::env::current_exe().unwrap_or_default(),
            browser_database,
            role: monocode_core::agent::Role::Mono,
        });
        self.sync_tool_paths(cx);
        cx.notify();
    }
    /// Makes this conversation the Chief's chat: the Mono chat machinery with the Chief's rules,
    /// its own soul and memory under `root` (see `mono::chief_root`), and no browser or emoji.
    /// The proposals stay in the roster; the context carries only the settings.
    pub fn configure_chief(
        &mut self,
        chief: &monocode_core::mono::chief::Chief,
        root: PathBuf,
        environment: std::collections::HashMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        let name = chief.label();
        self.input
            .update(cx, |input, cx| input.mono_composer(&name, cx));
        self.transcript
            .update(cx, |t, _| t.mono_mode(&chief.mascot, chief.color, &name));
        self.settings.environment = environment;
        self.mono_ui.pending.clear();
        self.sync_mono_pending(cx);
        let context = monocode_core::mono::chief::Chief {
            proposals: Vec::new(),
            ..chief.clone()
        };
        // Any tool but the allowlisted app tool waits for the owner's approval in this chat.
        self.settings.access = AccessMode::Supervised;
        self.settings.mono = Some(monocode_core::agent::MonoContext {
            mono: monocode_core::mono::chief::stand_in(chief),
            root,
            executable: std::env::current_exe().unwrap_or_default(),
            browser_database: None,
            role: monocode_core::agent::Role::Chief(Box::new(context)),
        });
        self.sync_tool_paths(cx);
        cx.notify();
    }
    /// Give a Mono chat its emoji library, or take it away with `None`. The transcript draws
    /// each `:emo[<emotion>]` token of the Mono's replies as a picture of that emotion.
    /// `emoji.session` is overwritten with this conversation's session id, so the same
    /// reply shows the same pictures after a re-render, a history page or a restart.
    pub fn set_mono_emoji(
        &mut self,
        emoji: Option<crate::transcript::emoji::MonoEmoji>,
        cx: &mut Context<Self>,
    ) {
        let session = self.summary.id.to_string();
        let emoji = emoji.map(|mut emoji| {
            emoji.session = session;
            emoji
        });
        self.transcript.update(cx, |t, cx| t.set_emoji(emoji, cx));
    }
    /// A reply read from outside the chat carries no emoji tokens when it came from a Mono.
    fn outward_reply(&self, reply: String) -> String {
        if self.settings.mono.is_some() {
            monocode_core::mono::emoji::token::strip(&reply)
        } else {
            reply
        }
    }
    /// The user's queued messages show in the transcript as bubbles; the one
    /// just delivered is already a transcript row.
    pub(super) fn sync_mono_pending(&mut self, cx: &mut Context<Self>) {
        let pending = self
            .mono_ui
            .pending
            .iter()
            .filter(|m| !m.internal && !self.mono_ui.delivered.contains(&m.id))
            .map(|m| crate::transcript::PendingMessage {
                id: m.id.clone(),
                text: m.text.clone().into(),
                error: m.error.clone(),
                sent_at: m.sent_at,
                attachments: m.attachments.iter().map(PathBuf::from).collect(),
            })
            .collect();
        // Switch account needs another account to switch to (the picker row's rule).
        let switch = self.mono_ui.account_row && self.mono_account_rows(cx).len() >= 2;
        self.transcript.update(cx, |t, cx| {
            t.set_switch_account(switch, cx);
            t.set_pending(pending, cx)
        });
    }
    pub fn mono_dispatch(&mut self, message: &Message, cx: &mut Context<Self>) -> bool {
        if self.mono_ui.delivered.contains(&message.id) || (self.busy && message.internal) {
            return false;
        }
        // Its own turn is already running and hasn't reported it delivered.
        // Taken for a new send, it would steer into itself, or after a
        // provider switch, which stays armed until the turn takes it up, stop
        // the turn it just started before the new provider says a word.
        if self.busy && self.settings.mono_message_id.as_deref() == Some(message.id.as_str()) {
            return false;
        }
        if !self.history_ready() {
            self.load(cx);
            return false;
        }
        if self.settings.pending_provider_switch.is_some() && self.busy {
            self.stop(cx);
        }
        if self.stopping
            || !self.loaded
            || self.settings.usage_limit.is_some()
            || self.account_switching
        {
            return false;
        }
        if self.busy {
            if self.mono_ui.sending.is_some()
                || !self.follow_ups.ready
                || !Kind::from_id(&self.summary.provider).can_steer()
                || self
                    .questions
                    .iter()
                    .any(|(card, _)| card.read(cx).blocks_steering())
            {
                return false;
            }
            let prepared = self
                .completion
                .read(cx)
                .prepare_prompt_for(&message.text, !message.internal);
            let steer = monocode_core::follow_up::Message {
                id: message.id.clone(),
                text: message.text.clone(),
                sent_at: message.sent_at,
                prepared_prompt: (prepared != message.text).then_some(prepared),
                attachments: message.attachments.iter().map(PathBuf::from).collect(),
                steer: true,
                ..Default::default()
            };
            if self.controls.as_ref().is_some_and(|controls| {
                controls
                    .send(Control {
                        id: message.id.clone(),
                        decision: Decision::Steer(steer),
                    })
                    .is_ok()
            }) {
                self.mono_ui.sending = Some(message.id.clone());
                return true;
            }
            return false;
        }
        // Launching would only report the missing account and return, yet
        // report success; the chat observer would then dispatch again forever.
        // Say it once, keep the message queued, and let a later account
        // change (which notifies the chat) dispatch it.
        if self.account_missing(cx) {
            if !self.status.starts_with(ACCOUNT_UNAVAILABLE) {
                self.account_unavailable(cx);
            }
            return false;
        }
        self.mono_ui.sending = None;
        self.settings.mono_message_id = Some(message.id.clone());
        self.settings.mono_sent_at = message.sent_at;
        self.settings.internal_message = message.internal;
        self.settings.attachments = message.attachments.iter().map(PathBuf::from).collect();
        self.launch_prompt(message.text.clone(), cx);
        true
    }
    pub fn mono_rows<'a>(&self, cx: &'a App) -> &'a [monocode_core::transcript::Row] {
        self.transcript.read(cx).source_rows()
    }
    pub fn mono_patch_card(
        &mut self,
        index: usize,
        id: &str,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.history_ready() || self.stopping {
            self.load(cx);
            return Err("Conversation history is loading; retry the update when ready".into());
        }
        let current = self
            .transcript
            .read(cx)
            .source_rows()
            .get(index)
            .filter(|r| r.role == "mono-card")
            .and_then(|r| serde_json::from_str::<serde_json::Value>(&r.text).ok());
        if current.as_ref().and_then(|v| v["id"].as_str()) != Some(id) {
            return Ok(());
        }
        let row = monocode_core::transcript::Row {
            role: "mono-card".into(),
            text: value.to_string(),
            first: true,
            sent_at: self.transcript.read(cx).source_rows()[index].sent_at,
        };
        locked(&self.store)?.write_rows(self.summary.id, index, std::slice::from_ref(&row))?;
        self.transcript
            .update(cx, |t, cx| t.patch(index, vec![row], cx));
        cx.notify();
        Ok(())
    }
    /// The usage limit alone, which `mono_status` merges with "needs-you".
    pub fn mono_usage_limited(&self) -> bool {
        self.settings.usage_limit.is_some()
    }
    /// How many turns have finished here, for the Agent Dock's failed signal (6.2.1 rule a).
    pub fn dock_turns_done(&self) -> u32 {
        u32::try_from(self.turns_done).unwrap_or(u32::MAX)
    }
    /// How the last finished turn ended; `None` before any turn finished.
    pub fn dock_last_turn(&self) -> Option<crate::conversation::status::LastTurn> {
        self.last_turn.clone()
    }
    pub fn mono_status(&self) -> &str {
        if self.needs_approval() || self.settings.usage_limit.is_some() {
            "needs-you"
        } else if self.responding() {
            "working"
        } else {
            "idle"
        }
    }
    pub fn mono_model(&self) -> Option<String> {
        self.model.clone()
    }
    /// The model the composer shows: the one set, else the one it resolves to.
    pub fn mono_shown_model(&self) -> Option<String> {
        self.model
            .clone()
            .or_else(|| self.model_info().map(|m| m.id.clone()))
    }
    /// Test support: the models the composer offers (the catalog is not read in tests).
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_catalog_for_test(&mut self, models: Vec<monocode_core::catalog::Model>) {
        self.catalog = models;
    }
    pub fn branch_name(&self) -> Option<&str> {
        self.branch.as_deref()
    }
    pub fn mono_model_label(&self) -> SharedString {
        self.model_label()
    }
    pub fn mono_stop(&mut self, cx: &mut Context<Self>) {
        self.stop_if_busy(cx);
    }
    /// Stops the running turn; unlike `mono_stop` it never stops at cancelling a pending edit.
    pub fn mono_stop_turn(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            self.stop(cx);
        }
    }
    /// No turn is running, and none that was stopped is still finishing its writes.
    pub fn mono_settled(&self) -> bool {
        !self.busy && !self.stopping
    }
    /// Sets the effort of this conversation for its next turn. Unlike the composer's pick it
    /// leaves the app's remembered effort alone.
    pub fn mono_apply_effort(&mut self, effort: &str, cx: &mut Context<Self>) {
        self.settings
            .model_settings
            .retain(|key, _| !is_effort_key(key));
        self.settings.effort = (!effort.is_empty()).then(|| effort.to_owned());
        self.save_settings(cx);
        cx.notify();
    }
    /// Sets the access of this conversation for its next turn. Unlike the composer's pick it
    /// leaves the app's remembered access alone.
    pub fn mono_apply_access(
        &mut self,
        mode: monocode_core::agent::AccessMode,
        cx: &mut Context<Self>,
    ) {
        self.settings.access = mode;
        self.save_settings(cx);
        cx.emit(ChoiceChanged(Choice::Access));
        cx.notify();
    }
    /// An account switch is still moving the conversation to its new account.
    pub fn mono_account_switching(&self) -> bool {
        self.account_switching
    }
    /// Gives the conversation a Codex model whose reasoning efforts its settings can pick.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_mono_model_for_test(&mut self, id: &str, efforts: &[&str]) {
        self.summary.provider = "codex".into();
        self.model = Some(id.into());
        self.settings.effort = efforts.first().map(|e| e.to_string());
        self.catalog = vec![monocode_core::catalog::Model {
            id: id.into(),
            name: id.into(),
            alias_target: None,
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
            default_effort: efforts.first().map(|e| e.to_string()),
            fast: false,
            thinking: false,
            default: true,
            tiers: Vec::new(),
            controls: Vec::new(),
        }];
    }
    /// Makes the conversation look like it is preparing a provider handoff.
    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_handoff_for_test(&mut self) {
        self.status = "Preparing handoff…".into();
    }
    /// Whether a turn is going, a message sent from outside is waiting to start one, or a
    /// follow-up the user queued will start the next: a workflow step ends with the last queued
    /// turn, not with the first.
    pub fn workflow_working(&self) -> bool {
        self.external_submission_pending() || self.stopping || self.follow_up_will_run()
    }
    /// How the last turn ended, or `None` while one is going. A workflow run asks this after it
    /// sent a prompt, so it must not be asked before the prompt was taken.
    pub fn workflow_turn(&self, cx: &App) -> Option<WorkflowTurn> {
        if self.workflow_working() {
            return None;
        }
        let reply = self.outward_reply(monocode_core::response::final_reply(
            self.transcript.read(cx).source_rows(),
        ));
        let end = if self.notification_was_cancelled() {
            TurnEnd::Cancelled
        } else if self.status == "Ready" {
            TurnEnd::Completed
        } else {
            TurnEnd::Failed(self.status.clone())
        };
        Some(WorkflowTurn { end, reply })
    }
    /// How many turns have finished here.
    /// A remote or cloud conversation is told by its snapshots, not counted here.
    pub fn workflow_turns_done(&self) -> Option<u64> {
        (!self.is_remote() && !self.is_cloud_session()).then_some(self.turns_done)
    }
    /// The last message of the conversation's final turn, for a run reading a reply.
    pub fn workflow_reply(&self, cx: &App) -> String {
        self.outward_reply(monocode_core::response::final_reply(
            self.transcript.read(cx).source_rows(),
        ))
    }
    pub fn mono_post(
        &mut self,
        role: &str,
        text: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.history_ready() {
            self.load(cx);
            return Err("Conversation history is loading; retry the report when ready".into());
        }
        if self.busy || self.stopping {
            return Err("Wait for the current turn before posting a report".into());
        }
        let mut posted = monocode_core::transcript::Transcript::default();
        if role == "assistant" {
            // A posted report is its own completed run. Its boundary keeps a
            // later report from hiding the previous notification's final reply.
            posted.begin("mono-system");
            posted.append("[Scheduled Mono report]");
        }
        posted.begin(role);
        if role == "mono-card" {
            // Card JSON is one metadata row, including large summaries.
            posted.rows[0].text = text;
        } else {
            // Match the store's row boundaries so the next post starts after
            // the complete report, even when it spans multiple display rows.
            posted.append(&text);
        }
        let at = self.transcript.read(cx).source_rows().len();
        locked(&self.store)?.write_rows(self.summary.id, at, &posted.rows)?;
        self.transcript
            .update(cx, |t, cx| t.patch(at, posted.rows, cx));
        self.summary.has_messages = true;
        cx.emit(SessionChanged);
        cx.notify();
        Ok(())
    }
    pub fn mono_access_options(&self) -> Vec<MenuItem> {
        mono_access_menu(
            Kind::from_id(&self.summary.provider),
            self.settings.access,
            self.busy,
        )
    }
    pub fn mono_access(&mut self, mode: monocode_core::agent::AccessMode, cx: &mut Context<Self>) {
        self.settings.access = mode;
        super::remember_access(mode, cx);
        self.save_settings(cx);
        cx.emit(ChoiceChanged(Choice::Access));
        cx.notify();
    }
    /// Turns on the account row of the model picker and the Switch account action of a failed
    /// message: for the thread and channel composers of a Threads Mono.
    pub fn set_account_row(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.mono_ui.account_row != on {
            self.mono_ui.account_row = on;
            if on && self.mono_ui.accounts_sub.is_none() {
                self.mono_ui.accounts_sub = crate::accounts::get(cx)
                    .map(|center| cx.observe(&center, |this, _, cx| this.sync_mono_pending(cx)));
            }
            self.sync_mono_pending(cx);
            cx.notify();
        }
    }
    /// The first row of the model picker: the account this conversation runs on, with the
    /// accounts of its provider to pick from. Empty unless `set_account_row` is on and the
    /// provider has accounts to choose from.
    pub(super) fn account_row_items(&self, cx: &App) -> Vec<MenuItem> {
        let rows = self.mono_account_rows(cx);
        if !self.mono_ui.account_row || rows.len() < 2 {
            return Vec::new();
        }
        let label = self.mono_account_label(cx).unwrap_or_default();
        let ready = self.mono_account_ready();
        vec![
            MenuAction::new("thread-account", "Account")
                .value(label)
                .disabled(!ready)
                .submenu(
                    rows.into_iter()
                        .map(|(id, label, current)| {
                            MenuAction::new(format!("thread-account:{id}"), label).checked(current)
                        })
                        .collect(),
                )
                .into(),
        ]
    }
    /// Opens the account list over the model pill, as Switch account of a failed message does.
    pub(super) fn open_thread_accounts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mono_ui.account_row
            && self
                .menu
                .as_ref()
                .is_none_or(|m| m.kind != ComposerMenu::ThreadAccount)
        {
            self.toggle_menu(ComposerMenu::ThreadAccount, window, cx);
        }
    }
    /// Test support: the account row and its submenu rows of the model picker.
    #[cfg(any(test, feature = "test-support"))]
    pub fn account_row_for_test(&self, cx: &App) -> Vec<String> {
        self.account_row_items(cx)
            .into_iter()
            .filter_map(|item| match item {
                MenuItem::Action(a) => Some(
                    std::iter::once(format!("{}={}", a.id, a.value.clone().unwrap_or_default()))
                        .chain(a.submenu.iter().map(|s| s.id.to_string()))
                        .collect::<Vec<_>>(),
                ),
                _ => None,
            })
            .flatten()
            .collect()
    }
    /// Test support: picks `id` in the composer menu as a click on its row would.
    #[cfg(any(test, feature = "test-support"))]
    pub fn choose_menu_for_test(&mut self, id: &str, cx: &mut Context<Self>) {
        self.menu_choice(id, cx);
    }
    /// Test support: whether the thread's account list is open.
    #[cfg(any(test, feature = "test-support"))]
    pub fn thread_accounts_open(&self) -> bool {
        self.menu_is(ComposerMenu::ThreadAccount)
    }
    pub fn mono_delivered(&self) -> &std::collections::HashSet<String> {
        &self.mono_ui.delivered
    }
    /// Marks a queued message as taken by this conversation, as a delivery does.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_mono_delivered(&mut self, id: &str) {
        self.mono_ui.delivered.insert(id.to_string());
    }
    pub(super) fn mono_message_delivered(&mut self, id: String, cx: &mut Context<Self>) {
        if self.mono_ui.sending.as_ref() == Some(&id) {
            self.mono_ui.sending = None;
        }
        self.mono_ui.delivered.insert(id);
        self.sync_mono_pending(cx);
    }
    pub fn mono_message_failed(&mut self, id: String, error: String) {
        if self.mono_ui.sending.as_ref() == Some(&id) {
            self.mono_ui.sending = None;
        }
        self.mono_ui.failed.push((id, error));
    }
    /// The provider, model and account the next turn runs on. `None` until the chat has loaded:
    /// its saved model and account are applied by the load, so what is in memory before it is
    /// not yet the route.
    pub fn mono_route(&self) -> Option<MonoRoute> {
        self.loaded.then(|| MonoRoute {
            provider: self.summary.provider.clone(),
            model: self.model.clone(),
            account: self.settings.account.id.clone(),
        })
    }
    pub fn mono_take_failures(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.mono_ui.failed)
    }
    pub fn mono_model_options(&self) -> Vec<MenuItem> {
        let mut items: Vec<MenuAction> = Vec::new();
        if self.model_info().is_some_and(|m| !m.efforts.is_empty()) {
            items.push(
                MenuAction::new("reasoning", self.effort_setting_label())
                    .value(self.effort_label())
                    .submenu(self.effort_items()),
            );
        }
        if self.model_info().is_some_and(|m| m.fast) {
            items.push(MenuAction::new("fast", "Fast").toggle(self.settings.fast));
        }
        if let Some(model) = self.model_info().filter(|m| !m.tiers.is_empty()) {
            let mut tiers =
                vec![MenuAction::new("tier:", "Standard").checked(self.selected_tier().is_none())];
            tiers.extend(model.tiers.iter().map(|(id, name)| {
                MenuAction::new(format!("tier:{id}"), name.clone())
                    .checked(self.selected_tier() == Some(id.as_str()))
            }));
            items.push(
                MenuAction::new("service-tier", "Service Tier")
                    .value(
                        self.selected_tier()
                            .and_then(|id| model.tiers.iter().find(|(key, _)| key == id))
                            .map(|(_, label)| label.as_str())
                            .unwrap_or_else(|| self.selected_tier().unwrap_or("Standard"))
                            .to_owned(),
                    )
                    .submenu(tiers),
            );
        }
        if self.model_info().is_some_and(|m| m.thinking) {
            items.push(
                MenuAction::new("thinking", "Thinking")
                    .toggle(self.settings.thinking.unwrap_or(false)),
            );
        }
        if let Some(model) = self.model_info() {
            for control in &model.controls {
                if Kind::from_id(&self.summary.provider) == Kind::OpenCode && control.id == "agent"
                {
                    continue;
                }
                let selected = self
                    .settings
                    .model_settings
                    .get(&control.id)
                    .unwrap_or(&control.current);
                let label = match control.id.as_str() {
                    "effort" | "reasoning" => "Effort",
                    _ => &control.name,
                };
                if model_control_toggle(control) {
                    items.push(
                        MenuAction::new(format!("model-toggle:{}", control.id), label.to_owned())
                            .toggle(selected == "true"),
                    );
                    continue;
                }
                let choices = control
                    .choices
                    .iter()
                    .map(|(value, name)| {
                        let key =
                            serde_json::to_string(&(control.id.clone(), value.clone())).unwrap();
                        MenuAction::new(format!("model-setting:{key}"), name.clone())
                            .checked(selected == value)
                    })
                    .collect();
                items.push(
                    MenuAction::new(format!("model-control:{}", control.id), label.to_owned())
                        .value(
                            control
                                .choices
                                .iter()
                                .find(|(value, _)| value == selected)
                                .map(|(_, name)| name)
                                .unwrap_or(selected)
                                .clone(),
                        )
                        .submenu(choices),
                );
            }
        }
        items.sort_by_key(|action| {
            let key = action
                .id
                .strip_prefix("model-control:")
                .or_else(|| action.id.strip_prefix("model-toggle:"))
                .unwrap_or(&action.id);
            match key {
                "fast" => 0,
                "lead" => 1,
                "effort" => 2,
                "sidekick" => 3,
                "reasoning" if Kind::from_id(&self.summary.provider) == Kind::Codex => 5,
                "reasoning" => 4,
                "reasoningEffort" | "reasoning_effort" => 5,
                "service-tier" | "serviceTier" => 6,
                "thinking" => 7,
                "variant" => 8,
                "agent" => 9,
                "context" => 10,
                _ => 99,
            }
        });
        items.into_iter().map(MenuItem::from).collect()
    }
    /// Applies a setting of the current model (effort, fast mode, tier, ...). A reply that is
    /// still going keeps the settings it started with: the next turn reads the new ones, as in
    /// the composer's menus.
    pub fn mono_pick_model_option(&mut self, id: &str, cx: &mut Context<Self>) {
        self.menu_choice(id, cx);
        cx.emit(SessionChanged);
    }
    /// Switches the Mono's provider and model through the same path as its composer's picker. A
    /// reply that is still going is not touched: the new model starts with the next turn, and
    /// another provider takes over with a handoff when that turn is sent.
    pub fn mono_config(
        &mut self,
        provider: Kind,
        model: Option<String>,
        values: std::collections::HashMap<String, String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.apply_model_pick(&ModelPicked(provider, model), cx) {
            return Err("Wait for the model switch to finish before changing models".into());
        }
        if !values.is_empty() {
            self.settings.model_settings = values;
            self.save_settings(cx);
        }
        cx.notify();
        Ok(())
    }
    /// Draws this conversation as the body of a thread page (spec 10.3) or as a plain Mono chat.
    pub fn set_thread_page(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.mono_ui.thread_page == on {
            return;
        }
        self.mono_ui.thread_page = on;
        self.transcript
            .update(cx, |t, cx| t.set_hide_first_prompt(on, cx));
        cx.notify();
    }
    /// Scrolls the transcript to transcript row `row` (a search hit). False until it is loaded.
    pub fn mono_scroll_to_row(&mut self, row: usize, cx: &mut Context<Self>) -> bool {
        self.transcript
            .update(cx, |t, cx| t.scroll_to_source_row(row, cx))
    }
    /// Whether this conversation is drawn as a thread page body.
    pub fn is_thread_page(&self) -> bool {
        self.mono_ui.thread_page
    }
    pub(super) fn render_mono(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Switch account of a failed message opens the account list over the model pill.
        if self.mono_ui.switch_account_sub.is_none() {
            self.mono_ui.switch_account_sub = Some(cx.subscribe_in(
                &self.transcript,
                window,
                |this, _, event: &crate::transcript::MonoResponseAction, window, cx| {
                    if matches!(event, crate::transcript::MonoResponseAction::SwitchAccount) {
                        this.open_thread_accounts(window, cx);
                    }
                },
            ));
        }
        let mono = self.settings.mono.as_ref().unwrap().mono.clone();
        let status = self.mono_status();
        let thread_page = self.mono_ui.thread_page;
        // MonoHeader's greeting: it shows only before the first message.
        let body = if !self.summary.has_messages && !thread_page {
            let greeting = mono_greeting(&mono, status);
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .child(greeting)
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    self.transcript
                        .clone()
                        .cached(StyleRefinement::default().size_full()),
                )
                .into_any_element()
        };
        self.attachment_drop_target("mono-chat", cx)
            .capture_action(cx.listener(|this, _: &input::Paste, _, cx| {
                if this.paste_attachments(cx) {
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .children(self.mono_popovers(cx))
            .child(body)
            .child(
                div()
                    .w_full()
                    .max_w(px(COMPOSER_COLUMN))
                    .mx_auto()
                    .px(px(10.))
                    .pb_1p5()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("mono-queue-scroll")
                            .max_h(px(180.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .flex_shrink_0()
                            .children(
                                self.mono_ui
                                    .pending
                                    .iter()
                                    .filter(|m| m.internal && m.error.is_some())
                                    .map(|message| {
                                        let retry = message.id.clone();
                                        let remove = retry.clone();
                                        div()
                                            .id(SharedString::from(format!(
                                                "mono-queued-{}",
                                                message.id
                                            )))
                                            .debug_selector(|| "mono-internal-queue".into())
                                            .mb_1()
                                            .flex()
                                            .justify_end()
                                            .child(
                                                div()
                                                    .max_w(px(440.))
                                                    .px_3()
                                                    .py_2()
                                                    .rounded_xl()
                                                    .border_1()
                                                    .border_color(content(0.15))
                                                    .bg(content(0.04))
                                                    .text_size(px(13.))
                                                    .text_color(content(0.6))
                                                    .child(if message.internal {
                                                        "Completion update".into()
                                                    } else {
                                                        message.text.clone()
                                                    })
                                                    .child(
                                                        div()
                                                            .text_size(px(11.))
                                                            .text_color(content(0.4))
                                                            .line_clamp(2)
                                                            .text_ellipsis()
                                                            .child(
                                                                message
                                                                    .error
                                                                    .as_deref()
                                                                    .and_then(|e| {
                                                                        e.lines()
                                                                            .map(str::trim)
                                                                            .find(|l| !l.is_empty())
                                                                    })
                                                                    .unwrap_or("Pending")
                                                                    .to_string(),
                                                            ),
                                                    )
                                                    .when(message.error.is_some(), |d| {
                                                        d.child(
                                                            div()
                                                                .flex()
                                                                .gap_2()
                                                                .child(
                                                                    icon_button(
                                                                        "mono-queue-retry",
                                                                        "Retry queued message",
                                                                        "refresh-cw",
                                                                    )
                                                                    .on_click(cx.listener(
                                                                        move |_, _, _, cx| {
                                                                            cx.emit(QueueChanged {
                                                                                id: retry.clone(),
                                                                                remove: false,
                                                                            })
                                                                        },
                                                                    ))
                                                                    .debug_selector(|| {
                                                                        "mono-queue-retry-bounds"
                                                                            .into()
                                                                    }),
                                                                )
                                                                .child(
                                                                    icon_button(
                                                                        "mono-queue-discard",
                                                                        "Discard queued message",
                                                                        "close",
                                                                    )
                                                                    .on_click(cx.listener(
                                                                        move |_, _, _, cx| {
                                                                            cx.emit(QueueChanged {
                                                                                id: remove.clone(),
                                                                                remove: true,
                                                                            })
                                                                        },
                                                                    )),
                                                                ),
                                                        )
                                                    }),
                                            )
                                    }),
                            ),
                    )
                    .children(self.usage_notice(true, cx))
                    .children(self.auth_notice(cx))
                    .children(self.compact_notice_row())
                    // The Mono's browser cards (and its "Working in Ardia" rows) sit above the
                    // composer, as in a plain chat: a Mono chat does not use `composer()`.
                    .child(self.browser_shelf(cx))
                    .child(self.approval_shelf(window, cx))
                    .when(!thread_page, |d| {
                        d.child(self.mono_composer_wrap(window, cx))
                    }),
            )
            .into_any_element()
    }

    /// Whether the model list and a composer menu are open.
    #[cfg(any(test, feature = "test-support"))]
    pub fn mono_menus_open(&self) -> (bool, bool) {
        (self.mono_ui.models.is_some(), self.menu.is_some())
    }
    /// The rows of the open composer menu: each action's id and whether it is checked.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_menu_rows(&self, cx: &App) -> Vec<(String, bool)> {
        self.menu
            .as_ref()
            .map(|open| open.menu.read(cx).rows_for_test())
            .unwrap_or_default()
    }
    /// The ids of the submenu rows of the action `id` in the open composer menu.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_menu_submenu(&self, id: &str, cx: &App) -> Vec<String> {
        self.menu
            .as_ref()
            .map(|open| open.menu.read(cx).submenu_ids_for_test(id))
            .unwrap_or_default()
    }
    /// Picks `id` in the open composer menu as a click on its row would.
    #[cfg(all(any(test, feature = "test-support"), not(target_os = "macos")))]
    pub fn pick_open_menu(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(open) = &self.menu {
            let id = SharedString::from(id.to_owned());
            open.menu.update(cx, |_, cx| {
                cx.emit(crate::popover::MenuEvent::Picked(id, None))
            });
        }
    }
    /// `ModelPicker` with `hideSettings`: its trigger opens the model list.
    pub(super) fn toggle_mono_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mono_ui.models.is_some() {
            self.close_mono_models(window, cx);
            return;
        }
        self.menu = None;
        self.completion
            .update(cx, |completion, cx| completion.dismiss(cx));
        self.git_picker = None;
        self.git_events = None;
        let provider = Kind::from_id(&self.summary.provider);
        let list = cx.new(|cx| {
            let hidden = cx
                .try_global::<crate::prefs::Preferences>()
                .map(|p| p.hidden_for(&self.summary.cwd))
                .unwrap_or_default();
            if self.is_chief_chat() {
                return self.chief_model_list(cx);
            }
            ModelList::new_for(
                provider,
                self.model.clone(),
                &self.summary.cwd,
                self.settings.account.clone(),
                cx,
            )
            .hide_providers(hidden)
            .allow_provider_switch(true)
        });
        let events = vec![cx.subscribe_in(
            &list,
            window,
            |this, _, picked: &ModelPicked, window, cx| {
                if this.apply_model_pick(picked, cx) {
                    this.close_mono_models(window, cx);
                }
            },
        )];
        window.focus(&list.read(cx).search_focus(cx), cx);
        self.mono_ui.models = Some((list, events));
        cx.notify();
    }
    /// The open composer menu and the model list, as popovers over their pills. A Mono chat
    /// draws them itself; a `MonoComposer` over a session that is not drawn as a chat (a draft)
    /// must draw them too, or the pills open nothing.
    pub(super) fn mono_popovers(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let menu = self.menu.as_ref().map(|menu| {
            menu_popover(&menu.menu, Anchor::Slot(self.anchor(menu.kind).clone()), cx)
                .side(Side::Top)
                .when(
                    matches!(
                        menu.kind,
                        ComposerMenu::Account | ComposerMenu::ThreadAccount
                    ),
                    |p| p.width(250.).max_height(260.),
                )
                .into_any_element()
        });
        menu.into_iter()
            .chain(self.model_list_popover(cx))
            .collect()
    }
    pub(super) fn model_list_popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (list, _) = self.mono_ui.models.as_ref()?;
        let this = cx.entity().downgrade();
        Some(
            popover("composer-models", Anchor::Slot(self.model_anchor.clone()))
                .side(Side::Top)
                .align(Align::End)
                .width(310.)
                .height(442.)
                .on_dismiss(move |window, cx| {
                    let _ = this.update(cx, |this, cx| this.close_mono_models(window, cx));
                })
                .child(list.clone())
                .into_any_element(),
        )
    }
    fn close_mono_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mono_ui.models = None;
        window.focus(&self.input.focus_handle(cx), cx);
        cx.notify();
    }
    /// ModelControlPills' select menus: effort (with fast and service tier
    /// grouped under it), then each provider control.
    pub(super) fn mono_setting_menu(
        &self,
        ix: usize,
    ) -> (&'static str, Vec<MenuItem>, f32, MenuStyle) {
        let Some(model) = self.model_info() else {
            return ("Model setting", Vec::new(), 210., MenuStyle::Explorer);
        };
        let mut items = Vec::new();
        if ix == 0 {
            let group = |items: &mut Vec<MenuItem>, label: &str, rows: Vec<MenuAction>| {
                if !items.is_empty() {
                    items.push(MenuItem::Separator);
                }
                items.push(MenuItem::Header(label.to_owned().into()));
                items.extend(rows.into_iter().map(MenuItem::from));
            };
            if !model.efforts.is_empty() {
                group(&mut items, self.effort_setting_label(), self.effort_items());
            }
            if model.fast {
                group(
                    &mut items,
                    "Fast",
                    vec![
                        MenuAction::new("fast:on", "On").checked(self.settings.fast),
                        MenuAction::new("fast:off", "Off").checked(!self.settings.fast),
                    ],
                );
            }
            if !model.tiers.is_empty() {
                let mut tiers = vec![
                    MenuAction::new("tier:", "Standard").checked(self.selected_tier().is_none()),
                ];
                tiers.extend(model.tiers.iter().map(|(id, name)| {
                    MenuAction::new(format!("tier:{id}"), name.clone())
                        .checked(self.selected_tier() == Some(id.as_str()))
                }));
                group(&mut items, "Service Tier", tiers);
            }
            if items
                .iter()
                .filter(|i| matches!(i, MenuItem::Header(_)))
                .count()
                == 1
            {
                items.retain(|i| !matches!(i, MenuItem::Header(_)));
            }
            return ("Effort", items, 210., MenuStyle::Explorer);
        }
        if let Some(control) = model.controls.get(ix - 1) {
            let selected = self
                .settings
                .model_settings
                .get(&control.id)
                .unwrap_or(&control.current);
            items.extend(control.choices.iter().map(|(value, name)| {
                let key = serde_json::to_string(&(control.id.clone(), value.clone())).unwrap();
                MenuItem::from(
                    MenuAction::new(format!("model-setting:{key}"), name.clone())
                        .checked(selected == value),
                )
            }));
        }
        ("Model setting", items, 210., MenuStyle::Explorer)
    }
    /// The composer box wrapped with the question overlay, as the Mono chat and every
    /// `MonoComposer` embed it.
    pub(super) fn mono_composer_wrap(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let composer = div()
            .debug_selector(|| "mono-composer-wrap".into())
            .child(self.mono_composer_box(window, cx))
            .into_any_element();
        let focus = self.input.focus_handle(cx);
        let card = self.questions.front().map(|(card, _)| card);
        self.question_overlay
            .wrap(composer, card, &focus, window, cx)
    }
    /// The session composer's box: the field, then a toolbar with the model
    /// picker, its settings, access and send.
    pub(super) fn mono_composer_box(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let radius = COMPOSER_RADIUS;
        let has_value = self.input.read(cx).has_message_text() || !self.attachments.is_empty();
        // As the session composer: setting pills only with controls beside
        // the model, otherwise the effort rides inside the model pill.
        let beside = cx
            .try_global::<crate::prefs::Preferences>()
            .is_some_and(|p| p.model_controls == "beside");
        let trigger_effort = (!beside).then(|| self.trigger_effort_label()).flatten();
        let trigger_fast = self.trigger_fast(beside);
        let controls = if beside {
            self.model_controls(cx)
        } else {
            Vec::new()
        };
        let models_open = self.menu_is(ComposerMenu::Model)
            || self.menu_is(ComposerMenu::Recent)
            || self.mono_ui.models.is_some();
        let kind = Kind::from_id(&self.summary.provider);
        let meter = self.mono_context_meter(cx);
        div()
            .id("mono-composer")
            .debug_selector(|| "mono-composer".into())
            .relative()
            .rounded(px(radius))
            .border_1()
            .border_color(composer_border(
                self.input.focus_handle(cx).is_focused(window),
            ))
            .shadow(composer_shadow())
            .when(self.file_drag, |d| {
                d.border_color(accent_color().opacity(0.6))
            })
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                // Keep a focus-tracking ancestor from taking focus back.
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.input.focus_handle(cx), cx);
                    window.prevent_default();
                }),
            )
            .child(self.composer_anchor.probe())
            .child(self.completion.read(cx).composer_probe())
            .child(composer_surface(radius))
            .children(self.attachment_chips(cx))
            .child(
                div()
                    .px_3()
                    .pt(px(10.))
                    .pb(px(14.))
                    .child(self.completion.clone()),
            )
            .child(self.composer_toolbar(
                "mono-composer-toolbar",
                {
                    let mut middle: Vec<AnyElement> = vec![
                        tool_pill("mono-model", "Model")
                            .debug_selector(|| "mono-model".into())
                            .min_w_0()
                            .max_w(px(220.))
                            .flex_shrink(1.)
                            .aria_label(format!(
                                "{}, {}{}",
                                kind.label(),
                                self.model_label(),
                                trigger_effort
                                    .as_ref()
                                    .map(|effort| format!(", effort {effort}"))
                                    .unwrap_or_default()
                            ))
                            .aria_expanded(models_open)
                            .child(self.model_anchor.probe())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.mono_ui.models = None;
                                this.toggle_menu(ComposerMenu::Model, window, cx)
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_recent_models(window, cx)
                                }),
                            )
                            .child(provider_icon(&self.summary.provider, 16.))
                            .child(pill_label(self.model_label()))
                            .when_some(trigger_effort, |d, effort| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.))
                                        .text_color(content(0.5))
                                        .child(effort),
                                )
                            })
                            .when(trigger_fast, |d| d.child(fast_bolt()))
                            .child(icon("chevron-down", 12.))
                            .into_any_element(),
                    ];
                    middle.extend(controls);
                    middle.push(
                        tool_pill("mono-access", "Access")
                            .aria_label(format!("Access, {}", self.settings.access.label()))
                            .aria_expanded(self.menu_is(ComposerMenu::Access))
                            .child(self.access_anchor.probe())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_menu(ComposerMenu::Access, window, cx)
                            }))
                            .child(
                                icon(
                                    match self.settings.access {
                                        AccessMode::FullAccess => "shield-alert",
                                        AccessMode::AutoAcceptEdits => "pencil-edit",
                                        AccessMode::Auto => "sparkles",
                                        _ => "square-lock",
                                    },
                                    14.,
                                )
                                .text_color(
                                    if self.settings.access == AccessMode::FullAccess {
                                        tint(AMBER_400, 0.9)
                                    } else {
                                        content(1.)
                                    },
                                ),
                            )
                            .child(pill_label(self.settings.access.label()))
                            .child(icon("chevron-down", 12.))
                            .into_any_element(),
                    );
                    middle
                },
                vec![
                    meter,
                    div()
                        .debug_selector(|| "mono-send".into())
                        .flex_shrink_0()
                        .child(self.action(has_value, window, cx))
                        .into_any_element(),
                ],
                cx,
            ))
            .children(self.attachment_drop_overlay(12.))
            .into_any_element()
    }
    pub(super) fn model_controls(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let text_control = |id: SharedString, open: bool| {
            div()
                .id(id)
                .role(Role::Button)
                .flex_shrink_0()
                .h(px(26.))
                .min_w_0()
                .px(px(10.))
                .gap_1p5()
                .rounded_full()
                .flex()
                .items_center()
                .text_size(px(12.))
                .text_color(content(if open { 1. } else { 0.55 }))
                .when(open, |d| d.bg(content(0.08)))
                .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        };
        let model = self.model_info().cloned();
        let mut pills: Vec<AnyElement> = Vec::new();
        if let Some(model) = &model {
            let anchors = 1 + model.controls.len();
            if self.mono_ui.setting_anchors.len() < anchors {
                self.mono_ui
                    .setting_anchors
                    .resize_with(anchors, AnchorSlot::default);
            }
            let grouped = !model.efforts.is_empty() || !model.tiers.is_empty();
            if grouped {
                let open = self.menu_is(ComposerMenu::Setting(0));
                let (glyph, label, value) = if model.efforts.is_empty() {
                    (
                        "zap",
                        "Service Tier",
                        self.selected_tier()
                            .and_then(|id| model.tiers.iter().find(|(t, _)| t == id))
                            .map_or("Standard".into(), |(_, name)| name.clone()),
                    )
                } else {
                    (
                        "gauge",
                        self.effort_setting_label(),
                        self.effort_label().to_string(),
                    )
                };
                pills.push(
                    text_control("mono-effort".into(), open)
                        .max_w(px(112.))
                        .aria_label(format!("{label}: {value}"))
                        .aria_expanded(open)
                        .child(self.mono_ui.setting_anchors[0].probe())
                        .child(icon(glyph, 14.).text_color(content(if open { 1. } else { 0.55 })))
                        .child(div().min_w_0().truncate().child(value))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_menu(ComposerMenu::Setting(0), window, cx)
                        }))
                        .into_any_element(),
                );
            }
            if model.fast && !grouped {
                let on = self.settings.fast;
                pills.push(
                    text_control("mono-fast".into(), false)
                        .aria_label(format!("Fast mode: {}", if on { "On" } else { "Off" }))
                        .child(div().when(!on, |d| d.opacity(0.5)).child("Fast"))
                        .on_click(cx.listener(|this, _, _, cx| this.menu_choice("fast", cx)))
                        .into_any_element(),
                );
            }
            if model.thinking {
                let on = self.settings.thinking.unwrap_or(false);
                pills.push(
                    text_control("mono-thinking".into(), false)
                        .aria_label(format!("Thinking: {}", if on { "On" } else { "Off" }))
                        .child(div().when(!on, |d| d.opacity(0.5)).child("Thinking"))
                        .on_click(cx.listener(|this, _, _, cx| this.menu_choice("thinking", cx)))
                        .into_any_element(),
                );
            }
            for (ix, control) in model.controls.iter().enumerate() {
                if Kind::from_id(&self.summary.provider) == Kind::OpenCode && control.id == "agent"
                {
                    continue;
                }
                let kind = ComposerMenu::Setting(ix + 1);
                let toggle = model_control_toggle(control);
                let open = !toggle && self.menu_is(kind);
                let selected = self
                    .settings
                    .model_settings
                    .get(&control.id)
                    .unwrap_or(&control.current);
                let value = control
                    .choices
                    .iter()
                    .find(|(value, _)| value == selected)
                    .map_or(selected.clone(), |(_, name)| name.clone());
                let toggle_id = format!("model-toggle:{}", control.id);
                let on = selected == "true";
                let title = if toggle {
                    format!("{}: {}", control.name, if on { "On" } else { "Off" })
                } else {
                    format!("{}: {value}", control.name)
                };
                pills.push(
                    text_control(format!("mono-control-{ix}").into(), open)
                        .max_w(px(112.))
                        .aria_label(title)
                        .when(!toggle, |d| {
                            d.aria_expanded(open)
                                .child(self.mono_ui.setting_anchors[ix + 1].probe())
                        })
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .when(toggle && !on, |d| d.opacity(0.5))
                                .child(if toggle { control.name.clone() } else { value }),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if toggle {
                                this.menu_choice(&toggle_id, cx);
                            } else {
                                this.toggle_menu(kind, window, cx);
                            }
                        }))
                        .into_any_element(),
                );
            }
        }
        pills
    }
    /// The "Emoji" row of the Add menu. macOS opens the system character palette; elsewhere a
    /// submenu lists a few common emoji to insert into the message.
    pub(super) fn emoji_menu_action(&self) -> MenuAction {
        let action = MenuAction::new("emoji", "Emoji")
            .icon("smile")
            .description("Insert an emoji into the message");
        if cfg!(target_os = "macos") {
            action
        } else {
            action.submenu(
                QUICK_EMOJI
                    .into_iter()
                    .map(|emoji| MenuAction::new(format!("emoji:{emoji}"), emoji))
                    .collect(),
            )
        }
    }
    /// Handle a pick of the Add menu's emoji row. Returns whether `id` was one.
    pub(super) fn emoji_menu_pick(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if id == "emoji" {
            window.focus(&self.input.focus_handle(cx), cx);
            window.show_character_palette();
            return true;
        }
        let Some(emoji) = id.strip_prefix("emoji:") else {
            return false;
        };
        window.focus(&self.input.focus_handle(cx), cx);
        self.input.update(cx, |input, cx| {
            input.replace_text_in_range(None, emoji, window, cx)
        });
        true
    }
    /// How full the current thread of this Mono is, as a ring in the composer toolbar. A Mono is
    /// one long conversation; it rotates threads itself.
    fn mono_context_meter(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ratio = self.context.and_then(|usage| usage.ratio());
        let headline = ratio
            .map(|r| format!("{:.0}% context used", r * 100.))
            .unwrap_or_else(|| "No context used yet".into());
        let detail = self.context.map(|usage| {
            format!(
                "{} / {} tokens",
                monocode_core::context::format_tokens(usage.used),
                monocode_core::context::format_tokens(usage.window.unwrap_or(0))
            )
        });
        div()
            .id("mono-context-meter")
            .debug_selector(|| "mono-context-meter".into())
            .role(Role::Image)
            .aria_label(format!(
                "{headline}{}",
                detail
                    .as_ref()
                    .map(|s| format!(", {s}"))
                    .unwrap_or_default()
            ))
            .flex_shrink_0()
            .size(px(26.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .hover(|s| s.bg(content(0.08)))
            .child(self.context_anchor.probe())
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.context_hovered = *hovered;
                cx.notify();
            }))
            .child(crate::context_meter::ring(ratio.unwrap_or(0.)))
            .when(self.context_hovered, |d| {
                d.child(
                    popover(
                        "mono-context-tooltip",
                        Anchor::Slot(self.context_anchor.clone()),
                    )
                    .side(Side::Top)
                    .align(Align::End)
                    .max_width(240.)
                    .padding(10.)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .text_color(content(1.))
                            .child(headline)
                            .when_some(detail, |d, detail| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(content(0.5))
                                        .child(detail),
                                )
                            }),
                    ),
                )
            })
            .into_any_element()
    }
}

/// Where a Mono chat's turns run: see `Conversation::mono_route`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonoRoute {
    pub provider: String,
    pub model: Option<String>,
    pub account: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use monocode_core::{store::Store, transcript::Transcript};
    use serde_json::json;
    use std::sync::Mutex;

    #[gpui::test]
    fn long_reports_preserve_card_and_follow_up_positions(cx: &mut TestAppContext) {
        for report in [
            "x".repeat(monocode_core::transcript::ROW_BYTES + 1),
            "A finding\n".repeat(26),
            "**Habit report**\n\n🙂 café 漢字\n\n".repeat(100),
        ] {
            let mut store = Store::open_monocode(Path::new(":memory:")).unwrap();
            let session = store.create("codex", "/project").unwrap();
            let mut history = Transcript::default();
            history.begin("user");
            history.append("Earlier question");
            history.begin("assistant");
            history.append("Earlier reply");
            store.write_rows(session.id, 0, &history.rows).unwrap();
            let chat = cx.new(|cx| Conversation::new(session, Arc::new(Mutex::new(store)), cx));
            chat.update(cx, |chat, cx| {
                chat.loaded = true;
                chat.transcript
                    .update(cx, |view, cx| view.patch(0, history.rows.clone(), cx));
                chat.mono_post("assistant", report.clone(), cx).unwrap();
                let card_index = chat.mono_rows(cx).len();
                let mut card = json!({
                    "id":"report-card", "type":"document", "documentId":"report-document",
                    "title":"Bug triage", "summary":"Detailed findings 🙂. ".repeat(200),
                });
                chat.mono_post("mono-card", card.to_string(), cx).unwrap();
                card["title"] = json!("Updated bug triage");
                chat.mono_patch_card(card_index, "report-card", card.clone(), cx)
                    .unwrap();
                chat.mono_post("assistant", "Another report".into(), cx)
                    .unwrap();

                let rows = chat.mono_rows(cx);
                assert_eq!(&rows[..history.rows.len()], history.rows);
                assert_eq!(rows[history.rows.len()].role, "mono-system");
                assert_eq!(
                    rows[history.rows.len()..card_index]
                        .iter()
                        .filter(|row| row.role == "assistant")
                        .map(|row| row.text.as_str())
                        .collect::<String>(),
                    report,
                );
                assert!(
                    rows.iter()
                        .filter(|row| row.role == "assistant")
                        .all(|row| {
                            row.text.len() <= monocode_core::transcript::ROW_BYTES
                                && row.text.matches('\n').count() <= 12
                        })
                );
                assert_eq!(rows.iter().filter(|row| row.role == "mono-card").count(), 1);
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&rows[card_index].text).unwrap(),
                    card,
                );
                assert_eq!(rows.last().unwrap().text, "Another report");
                let mut reloaded = locked(&chat.store)
                    .unwrap()
                    .load(chat.summary.id)
                    .unwrap()
                    .rows;
                assert_eq!(
                    serde_json::from_str::<serde_json::Value>(&reloaded[card_index].text).unwrap(),
                    card,
                );
                // Restoring the card id can change JSON object field order.
                reloaded[card_index].text = rows[card_index].text.clone();
                assert_eq!(
                    reloaded, rows,
                    "reloading keeps the displayed rows and their message boundaries",
                );
            });
        }
    }
}

/// Where a queued follow-up message stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowUpStatus {
    /// Still in the queue (or the saved draft).
    Queued,
    /// The provider accepted it.
    Delivered,
    /// Neither: the owner removed it, or the app restarted since it was delivered.
    Gone,
}
