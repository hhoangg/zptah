//! A Mono's CHECKPOINT.md around compaction: the hidden turn that asks the Mono to write it
//! (near the threshold and before Compact now), and the checkpoint the app writes itself from its
//! own data when the chat was compacted and the Mono had not written one.
use super::*;
use monocode_core::mono::checkpoint::{self, AutoData, AutoSession};
use monocode_core::time::now_ms;

/// How long Compact now waits for the Mono to write its checkpoint.
const WAIT: Duration = Duration::from_secs(60);
/// The most items of today read for the fallback, before the open ones are picked.
const TODAY_LIMIT: u64 = 30;

/// Where Compact now is for a Mono's chat. The chat and the paired devices show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactPhase {
    /// The Mono is asked to update CHECKPOINT.md (at most [`WAIT`]).
    Checkpoint,
    /// `/compact` runs.
    Compacting,
}
impl CompactPhase {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Checkpoint => "Saving checkpoint…",
            Self::Compacting => "Compacting…",
        }
    }
    /// The word a paired device gets (`compactPhase` of a Mono's card).
    pub const fn wire(self) -> &'static str {
        match self {
            Self::Checkpoint => "checkpoint",
            Self::Compacting => "compacting",
        }
    }
}

const REQUEST: &str = "[Checkpoint]";

impl Monos {
    /// The session of a Single Mono's permanent thread (`None` for a Threads Mono).
    pub(super) fn single_session(&self, id: &str) -> Option<i64> {
        let mono = self.roster.get(id)?;
        (mono.chat_type == ChatType::Single)
            .then_some(mono.session_id)
            .flatten()
    }
    /// The conversation that carries a Mono's CHECKPOINT.md: a Single Mono's chat, or the main
    /// session of a Threads Mono while it is loaded.
    fn checkpoint_chat(&self, id: &str) -> Option<&Entity<Conversation>> {
        self.single_chat(id).or_else(|| {
            let session = self.main_session(id)?;
            self.chats.get(&session)
        })
    }
    /// Queues one hidden turn asking the Mono to rewrite its CHECKPOINT.md when its chat first
    /// reaches about 90% of the size where it is compacted (`checkpoint::Trigger`). Like any
    /// internal message it waits in the outbox until the chat is idle. When the chat is later
    /// compacted and the Mono never wrote the checkpoint, the app writes one from its own data.
    pub(super) fn ask_for_checkpoint(&mut self, id: &str, cx: &mut Context<Self>) {
        // The Chief and plain sessions have no checkpoint. A Single Mono carries it in its one
        // chat; a Threads Mono carries it in its main session, the one long-lived conversation
        // (its threads are compacted on their own and never write it).
        if self.roster.get(id).is_none() {
            return;
        }
        let Some(view) = self.checkpoint_chat(id) else {
            return;
        };
        let view = view.read(cx);
        let meter = view.mono_compact_meter(self.prefs.compact_window);
        let compactions = checkpoint::compactions(view.mono_rows(cx));
        let step = self
            .checkpoint_triggers
            .entry(id.to_owned())
            .or_default()
            .step(meter);
        let before = self.compactions_seen.insert(id.to_owned(), compactions);
        // The first look at a chat is a baseline: the file as it is now is what a later
        // compaction is measured against.
        if before.is_none() {
            self.note_checkpoint_seen(id);
        }
        match step {
            checkpoint::Step::Ask => self.queue_checkpoint_request(id, cx),
            checkpoint::Step::Fell => {
                self.checkpoint_after_compaction(id, cx);
                // One compaction, one fallback: the count must not fire it again.
                self.compactions_seen.insert(id.to_owned(), compactions);
            }
            checkpoint::Step::Idle if before.is_some_and(|n| compactions > n) => {
                self.checkpoint_after_compaction(id, cx)
            }
            checkpoint::Step::Idle => {}
        }
    }
    /// Remembers the file's hash as the one a later compaction is compared with.
    fn note_checkpoint_seen(&mut self, id: &str) {
        if let Ok(file) = checkpoint::read(&self.root, id) {
            self.checkpoint_seen.insert(id.to_owned(), file.hash);
        }
    }
    /// Queues the checkpoint request unless one waits already, and remembers the file's hash.
    pub(super) fn queue_checkpoint_request(&mut self, id: &str, cx: &mut Context<Self>) {
        let queued = self
            .roster
            .get(id)
            .is_some_and(|m| m.outbox.iter().any(|m| m.text.starts_with(REQUEST)));
        if let Ok(file) = checkpoint::read(&self.root, id) {
            self.checkpoint_asks.insert(id.to_owned(), file.hash);
        }
        if !queued {
            // A Threads Mono's request goes to its main session, like no thread's.
            match self.main_thread_id(id).map(str::to_owned) {
                Some(main) if self.is_threads(id) => {
                    self.enqueue_in(
                        id,
                        Some(main),
                        mono::new_id(),
                        checkpoint::request(),
                        Vec::new(),
                        true,
                        cx,
                    );
                }
                _ => {
                    self.enqueue(id, checkpoint::request(), Vec::new(), true, cx);
                }
            }
        }
    }
    /// The chat was compacted. If the Mono did not write the checkpoint since it was asked (or
    /// since the last look, when nobody asked), or there is none, the app writes its own.
    fn checkpoint_after_compaction(&mut self, id: &str, cx: &mut Context<Self>) {
        self.save_checkpoint_fallback(id, |_, _| {}, cx);
    }
    /// Writes the app's own checkpoint when the file needs one (`checkpoint::needs_fallback`),
    /// then calls `done`, on every path.
    fn save_checkpoint_fallback(
        &mut self,
        id: &str,
        done: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let asked = self
            .checkpoint_asks
            .remove(id)
            .or_else(|| self.checkpoint_seen.get(id).cloned());
        let (Some(mono), Ok(file)) = (
            self.roster.get(id).cloned(),
            checkpoint::read(&self.root, id),
        ) else {
            return done(self, cx);
        };
        if !checkpoint::needs_fallback(&file, asked.as_deref()) {
            // The Mono wrote it: it is the baseline for the next compaction.
            self.checkpoint_seen.insert(id.to_owned(), file.hash);
            return done(self, cx);
        }
        let mut data = self.auto_data(&mono, cx);
        let (store, root, id) = (self.store.clone(), self.root.clone(), id.to_owned());
        let caller = monocode_core::today::MonoCaller {
            id: mono.id.clone(),
            projects: mono.projects.clone(),
            habit: None,
            in_run: false,
        };
        let task = cx.background_executor().spawn(async move {
            data.today = open_today(&store, &caller);
            let brief = checkpoint::auto_brief(&data);
            let text = checkpoint::with_fallback(&file.text.unwrap_or_default(), &brief)?;
            checkpoint::write(&root, &id, &text).ok()?;
            Some(id)
        });
        cx.spawn(async move |this, cx| {
            let written = task.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(id) = written {
                    this.note_checkpoint_seen(&id);
                    this.reload_files(&id, cx);
                }
                done(this, cx);
            });
        })
        .detach();
    }
    /// What the app knows about the sessions this Mono started, without the model. Today's
    /// items are added off the main thread.
    fn auto_data(&self, mono: &Mono, cx: &App) -> AutoData {
        let views = self.owner.mono_session_views(cx).unwrap_or_default();
        let ids: Vec<i64> = mono.launches.iter().map(|l| l.session_id).collect();
        let mut goals = self.live_goals(&ids, cx);
        let waiting = self.waiting_input_values(cx);
        let mut sessions = Vec::new();
        let mut asks = Vec::new();
        for launch in &mono.launches {
            let view = views.iter().find(|v| v.id == launch.session_id);
            let title = view.map_or(launch.title.as_str(), |v| v.title.as_str());
            let pending = waiting.get(&launch.session_id);
            let status = match view {
                _ if pending.is_some() => "waiting for input",
                Some(v) if v.archived => "archived",
                Some(v) if v.busy => "working",
                Some(_) => "idle",
                None => "not open",
            };
            let goal = goals
                .remove(&launch.session_id)
                .flatten()
                .map(|goal| goal_line(&goal));
            if let Some(pending) = pending {
                let kind = pending["kind"].as_str().unwrap_or("input");
                let summary = pending["summary"].as_str().unwrap_or_default();
                asks.push(format!("#{} {title}: {kind} {summary}", launch.session_id));
            }
            sessions.push((
                view.is_some_and(|v| v.busy),
                view.map_or(0, |v| v.updated_at),
                AutoSession {
                    id: launch.session_id,
                    title: title.to_owned(),
                    status: status.into(),
                    goal,
                },
            ));
        }
        // Running ones first, then the most recently active.
        sessions.sort_by_key(|(busy, at, _)| (std::cmp::Reverse(*busy), std::cmp::Reverse(*at)));
        AutoData {
            sessions: sessions.into_iter().map(|(_, _, s)| s).collect(),
            waiting: asks,
            today: Vec::new(),
        }
    }

    /// The user pressed Compact now (in the chat, or on a paired device): ask the Mono for a
    /// checkpoint, then compact once that turn ends or [`WAIT`] has passed. If the turn failed or
    /// the Mono did not write the file, the app writes its own first. Errors say why it cannot
    /// run.
    pub fn request_compact(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
        if self
            .roster
            .get(id)
            .is_some_and(|m| m.chat_type == ChatType::Threads)
        {
            return Err("Compact a thread of this Mono from its thread page".into());
        }
        // A paired device may ask for a chat that is not open here yet.
        let Some(view) = self.pane_chat(id, cx) else {
            return Err("This Mono's chat is not open on the desktop".into());
        };
        if self.roster.get(id).is_none() {
            view.update(cx, |view, cx| view.compact_now(cx));
            return Ok(());
        }
        if self.compacts.contains_key(id) {
            return Err("Compact now is already running".into());
        }
        self.set_compact_phase(id, Some(CompactPhase::Checkpoint), cx);
        self.checkpoint_triggers
            .entry(id.to_owned())
            .or_default()
            .mark_asked();
        self.queue_checkpoint_request(id, cx);
        // The timer belongs to this run: a later Compact now has its own token, so the timer of
        // an earlier, finished run cannot force it.
        self.compact_run_seq += 1;
        let token = self.compact_run_seq;
        self.compact_runs.insert(id.to_owned(), token);
        let id = id.to_owned();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(WAIT).await;
            let _ = this.update(cx, |this, cx| this.compact_wait_over(&id, token, cx));
        })
        .detach();
        Ok(())
    }
    fn set_compact_phase(&mut self, id: &str, phase: Option<CompactPhase>, cx: &mut Context<Self>) {
        match phase {
            Some(phase) => {
                self.compacts.insert(id.to_owned(), phase);
            }
            None => {
                self.compacts.remove(id);
                self.compact_runs.remove(id);
                self.compact_deferred.remove(id);
            }
        }
        if let Some(view) = self.single_chat(id) {
            view.update(cx, |view, cx| {
                view.set_compact_phase(phase.map(CompactPhase::label), cx)
            });
        }
        self.changed(cx);
    }
    /// The step Compact now is at, for the card a paired device draws.
    pub fn compact_phase(&self, id: &str) -> Option<&'static str> {
        self.compacts.get(id).map(|phase| phase.wire())
    }
    /// Compact now is past its wait but a turn still runs in the chat, so the compaction starts
    /// when that turn ends.
    pub fn compact_waits_for_turn(&self, id: &str) -> bool {
        self.compact_deferred.contains(id)
    }
    /// The wait of the run `token` is over. A run that ended already, or was replaced by a later
    /// one, ignores the timer.
    pub fn compact_wait_over(&mut self, id: &str, token: u64, cx: &mut Context<Self>) {
        if self.compact_runs.get(id) == Some(&token) {
            self.run_pending_compact(id, true, cx);
        }
    }
    /// Compacts the chat of a Mono whose Compact now waits, once the checkpoint request left
    /// the outbox and the turn it started ended or failed (`force`: the wait is over).
    pub fn run_pending_compact(&mut self, id: &str, force: bool, cx: &mut Context<Self>) {
        if self.compacts.get(id) != Some(&CompactPhase::Checkpoint) {
            return;
        }
        let Some(view) = self.single_chat(id).cloned() else {
            self.set_compact_phase(id, None, cx);
            return;
        };
        let (waiting, failed) = self.roster.get(id).map_or((false, false), |m| {
            let mut asks = m.outbox.iter().filter(|m| m.text.starts_with(REQUEST));
            let failed = asks.clone().any(|m| m.error.is_some());
            (asks.any(|m| m.error.is_none()), failed)
        });
        if !force && !failed && (waiting || view.read(cx).busy) {
            return;
        }
        // Whatever is left of the request must not run after the compaction.
        if let Some(mono) = self.roster.get_mut(id) {
            mono.outbox.retain(|m| !m.text.starts_with(REQUEST));
        }
        // Out of `Checkpoint` now, so a second event cannot start it again while the fallback
        // is written.
        self.set_compact_phase(id, Some(CompactPhase::Compacting), cx);
        let chat = id.to_owned();
        self.save_checkpoint_fallback(id, move |this, cx| this.start_compaction(&chat, cx), cx);
    }
    /// Runs `/compact` on the chat, or, when a turn is still running (the checkpoint turn, or a
    /// user turn queued ahead of it), keeps the step at `Compacting…` and does it as soon as the
    /// chat is idle (`compact_finished`): the chat refuses to compact while it is busy.
    fn start_compaction(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(view) = self.single_chat(id).cloned() else {
            return self.set_compact_phase(id, None, cx);
        };
        if view.read(cx).busy {
            self.compact_deferred.insert(id.to_owned());
            return;
        }
        self.compact_deferred.remove(id);
        view.update(cx, |view, cx| view.compact_now(cx));
        // Not started (the chat says why): there is no turn to wait for.
        if !view.read(cx).busy {
            self.set_compact_phase(id, None, cx);
        }
    }
    /// The chat is idle: the compaction turn ended and the status goes away, or the turn that
    /// held Compact now back ended and the compaction starts.
    pub(super) fn compact_finished(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.compacts.get(id) == Some(&CompactPhase::Compacting)
            && self.single_chat(id).is_some_and(|v| !v.read(cx).busy)
        {
            if self.compact_deferred.contains(id) {
                self.start_compaction(id, cx);
            } else {
                self.set_compact_phase(id, None, cx);
            }
        }
    }
}

/// "running: the condition", "met: ...", "not met (reason): ...".
fn goal_line(goal: &monocode_core::goal::Goal) -> String {
    use monocode_core::goal::Status;
    let status = match (&goal.status, &goal.reason) {
        (Status::Running, _) => "running".to_owned(),
        (Status::Met, _) => "met".to_owned(),
        (Status::Unconfirmed, _) => "unconfirmed".to_owned(),
        (Status::NotMet, Some(reason)) => format!("not met ({reason})"),
        (Status::NotMet, None) => "not met".to_owned(),
    };
    format!("{status}: {}", goal.condition)
}

/// The titles of today's open items this Mono may see. Empty when Today cannot be read.
fn open_today(store: &Database, caller: &monocode_core::today::MonoCaller) -> Vec<String> {
    let Ok(store) = locked(store) else {
        return Vec::new();
    };
    let Ok(list) = monocode_core::today::actions::handle(
        &*store,
        caller,
        "today.list",
        &serde_json::json!({ "limit": TODAY_LIMIT }),
        now_ms(),
    ) else {
        return Vec::new();
    };
    list["tasks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|task| matches!(task["status"].as_str(), Some("open" | "needs_check")))
        .filter_map(|task| task["title"].as_str().map(str::to_owned))
        .collect()
}
