//! Capability-checked app actions used by Mono provider subprocesses.
use super::*;
use monocode_core::mono::threads::RootBody;
use monocode_core::mono::workflows::cli::{LEGACY_ID_ERROR, MonoCaller, handle_value};
use monocode_core::mono::{
    Document, Launch,
    bridge::Call,
    cloud_api::{self, CloudApi},
    files, memory,
};
use monocode_core::{app_access as app, session_groups::Groups, time::now_ms};
use serde_json::{Value, json};
use std::path::Path;
pub(super) enum Effect {
    Card(Value),
    None,
    Start(Box<Started>),
    /// `cloud.delete` removed an instance and these sessions with it.
    CloudDeleted(monocode_core::cloud_sessions::CloudRef, Vec<i64>),
}
pub(super) struct Started {
    pub(super) summary: Session,
    settings: Settings,
    draft: bool,
    /// An explicit split beside a session (`placement` right or down), opened after install.
    placement: Option<(i64, crate::pane_layout::Edge)>,
    parent: Option<i64>,
    folder: Option<Folder>,
    /// Shown in the sidebar whatever the Mono's setting says (see `Launch::visible`).
    visible: bool,
}
/// What differs between `sessions.start` and a workflow run starting a session.
#[derive(Clone, Copy, Default)]
pub(super) struct StartOptions {
    /// A parent that does not qualify is dropped instead of refusing the start: a workflow's
    /// nesting is decoration, the run goes on at the top level.
    pub lenient_parent: bool,
    /// Filed in a folder and shown in the sidebar whatever the Mono's setting says.
    pub visible: bool,
    /// The model and effort were already checked against the workflow's own catalog, so the
    /// provider's catalog is not read again.
    pub catalog_checked: bool,
}
/// A model the caller vouches for, with no settings of its own.
fn bare_model(id: &str) -> monocode_core::catalog::Model {
    monocode_core::catalog::Model {
        id: id.into(),
        name: id.into(),
        alias_target: None,
        efforts: Vec::new(),
        default_effort: None,
        fast: false,
        thinking: false,
        default: false,
        tiers: Vec::new(),
        controls: Vec::new(),
    }
}
/// What the caller of `prepare_start` contributes beyond the request input.
pub(super) struct StartContext {
    /// Names the saved first prompt, so a retry of the same request reuses it.
    pub request: String,
    pub placement: Option<(i64, crate::pane_layout::Edge)>,
    pub options: StartOptions,
}
pub(super) type StartWork = Box<dyn FnOnce(Database) -> Result<(Value, Effect), String> + Send>;
/// Where a launch is filed: an existing folder, or a new one made for it.
pub enum Folder {
    Existing { id: String, name: String },
    New { id: String, name: String },
}
/// Refused for a cloud `sessions.start` whose `account` has no setup token or API key.
pub const CLOUD_ACCOUNT_NEEDS_TOKEN: &str = "A cloud session needs a Claude account with a setup token or API key. Run accounts.list and pick an account whose authKind is setupToken or apiKey.";

/// Why a cloud step cannot run as the account `selector` (`None` when it can): it names no
/// account, or one without a setup token or API key. The same lookup `prepare_start` makes for
/// a `sessions.start` with an account and a new cloud instance, so a workflow is judged the way
/// its step will be. The text never holds a credential.
pub(super) fn cloud_account_problem(
    book: &monocode_core::accounts::Book,
    has_token: impl Fn(&str) -> bool,
    selector: &str,
) -> Option<String> {
    match monocode_core::accounts::resolve(book, Kind::Claude, selector) {
        Err(error) => Some(error.to_string()),
        Ok(id) if !has_token(&id) => Some(CLOUD_ACCOUNT_NEEDS_TOKEN.into()),
        Ok(_) => None,
    }
}

/// A snapshot of the accounts as the workflow actions judge a cloud step's account (it is used
/// off the UI thread, so it holds copies). `None` while the accounts are not available.
pub fn workflow_account_check(
    cx: &gpui::App,
) -> Option<monocode_core::mono::workflows::cli::AccountCheck> {
    let center = crate::accounts::get(cx)?;
    let center = center.read(cx);
    let book = center.book.clone();
    let with_token: std::collections::HashSet<String> = book
        .list(Kind::Claude)
        .into_iter()
        .map(|account| account.id)
        .filter(|id| center.uses_claude_token(id))
        .collect();
    Some(std::sync::Arc::new(move |selector: &str| {
        cloud_account_problem(&book, |id| with_token.contains(id), selector)
    }))
}

impl Folder {
    fn entry(&self) -> (&str, &str) {
        match self {
            Folder::Existing { id, name } | Folder::New { id, name } => (id, name),
        }
    }
}
/// An existing folder wins over the name, which only names a new folder when
/// the id is unknown or absent. A bare unknown id is an error.
fn folder_choice(groups: &Groups, input: &Value) -> Result<Option<Folder>, String> {
    let field = |key: &str| input.get(key).and_then(Value::as_str).map(str::trim);
    let (id, name) = (field("folderId"), field("folderName"));
    if let Some(folder) = id.and_then(|id| groups.folder(id)) {
        return Ok(Some(Folder::Existing {
            id: folder.id.clone(),
            name: folder.name.clone(),
        }));
    }
    match (name, id) {
        (Some(name), _) => Ok(Some(Folder::New {
            id: mono::new_id(),
            name: name.into(),
        })),
        (None, Some(_)) => Err("Folder was not found in this project".into()),
        (None, None) => Ok(None),
    }
}
/// Whether a launch was itself started under another of this Mono's launches.
/// The shared database also links a Tauri direct launch (`app-<chat>-<id>`) to
/// the Mono chat; that link does not make it a child.
pub fn is_child_launch(
    links: &std::collections::HashMap<i64, i64>,
    launches: &[Launch],
    session: i64,
) -> bool {
    links
        .get(&session)
        .is_some_and(|caller| launches.iter().any(|l| l.session_id == *caller))
}
/// `waitingForInput` and, while it waits, `pendingInput {kind, summary}` of a session.
pub(super) fn annotate_waiting(row: &mut Value, pending: Option<&Value>) {
    if let Some(fields) = row.as_object_mut() {
        fields.insert("waitingForInput".into(), pending.is_some().into());
        fields.insert(
            "pendingInput".into(),
            pending.cloned().unwrap_or(Value::Null),
        );
    }
}
/// What a workflow's report to a Mono says about its run (7): the workflow's name and the run.
pub struct WorkflowReport {
    pub name: String,
    pub run: monocode_core::mono::threads::RunInfo,
}
/// One completion report: a turn's group, or a single "each" launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Batch {
    Group(u64),
    Each(i64),
}
const RESULT_CHARS: usize = 12_000;
const BATCH_CHARS: usize = 48_000;
/// Reports that can go out now. A group waits for its launching turn to end and
/// for every child to stop; an "each" launch only for itself. A launch an owner command
/// (`held`) has not reached yet, because its message still waits in the session's queue, is
/// not reported: what the session last did was not that command's work.
pub fn ready_batches(
    launches: &[Launch],
    source_busy: impl Fn(i64) -> bool,
    stopped: impl Fn(i64) -> bool,
    held: impl Fn(&Launch) -> bool,
) -> Vec<(Batch, Vec<(i64, String)>)> {
    let waiting = |l: &&Launch| l.notify_on_complete && !l.completed && !l.dismissed;
    let mut ready = Vec::new();
    let mut seen = HashSet::new();
    for launch in launches.iter().filter(waiting) {
        if launch.each {
            if stopped(launch.session_id) && !held(launch) {
                ready.push((
                    Batch::Each(launch.session_id),
                    vec![(launch.session_id, launch.title.clone())],
                ));
            }
            continue;
        }
        let turn = launch.origin_turn;
        if !seen.insert(turn) || source_busy((turn >> 32) as i64) {
            continue;
        }
        let children: Vec<_> = launches
            .iter()
            .filter(waiting)
            .filter(|l| !l.each && l.origin_turn == turn)
            .collect();
        if children.iter().all(|l| stopped(l.session_id) && !held(l)) {
            let sessions = children
                .iter()
                .map(|l| (l.session_id, l.title.clone()))
                .collect();
            ready.push((Batch::Group(turn), sessions));
        }
    }
    ready
}
/// Marks a delivered report's launches done, so it is never sent twice.
pub fn finish_batch(launches: &mut [Launch], batch: Batch) {
    for launch in launches {
        let part = match batch {
            Batch::Group(turn) => !launch.each && launch.origin_turn == turn,
            Batch::Each(session) => launch.each && launch.session_id == session,
        };
        if part {
            launch.completed = true;
        }
    }
}
/// The turn a launch reports under, and whether it reports on its own. A habit
/// run has no turn to group by, so its sessions report to the Mono's chat, each
/// as soon as it stops.
pub fn report_to(caller: i64, turn: u64, run_chat: Option<i64>, input: &Value) -> (u64, bool) {
    match run_chat {
        Some(chat) => ((chat as u64) << 32, true),
        None => (
            ((caller as u64) << 32) | turn,
            input.get("completionDelivery").and_then(Value::as_str) == Some("each"),
        ),
    }
}
/// Refused for a `sessions.start` that takes the account set in the Mono's settings after that
/// account was removed.
pub const DEFAULT_ACCOUNT_GONE: &str = "The account set for sessions this Mono starts no longer exists. Pass account (run accounts.list for the valid ones) or ask the user to choose another in the Mono's settings under Sessions it starts.";
/// What to do with the account the Mono's settings name for its sessions.
#[derive(Debug, PartialEq, Eq)]
pub enum DefaultAccount {
    Use,
    Drop,
    Gone,
}
pub fn default_account_check(
    book: Option<monocode_core::accounts::Book>,
    kind: Kind,
    id: &str,
) -> DefaultAccount {
    if !monocode_core::accounts::supports_accounts(kind) {
        return DefaultAccount::Drop;
    }
    match book {
        Some(book) if book.exists(kind, id) => DefaultAccount::Use,
        Some(_) => DefaultAccount::Gone,
        // The accounts are not loaded (they are in tests and very early at start): the
        // session starts on the provider's default account rather than failing every bare start.
        None => DefaultAccount::Drop,
    }
}
/// What a usage-limited session tells the Mono: the provider and the account's label (never a
/// token or email), so it does not keep starting work on an account that cannot run it.
pub fn usage_limit_note(
    provider: &str,
    label: &str,
    limit: &monocode_core::usage::Limit,
    now: i64,
) -> String {
    let reset = match limit.resets_at {
        Some(at) if at > now => {
            let minutes = (at - now) / 60_000 + 1;
            format!(" It resets in about {minutes} min.")
        }
        _ => String::new(),
    };
    format!(
        "[Stopped: the usage limit of the {} account \"{label}\" was reached.{reset} Start further work on another account or provider, or tell the user.]",
        Kind::from_id(provider).label()
    )
}
/// The message the Mono receives. The results share one budget, so a large
/// group still names every session.
#[cfg(any(test, feature = "test-support"))]
pub fn completion_message(batch: Batch, results: &[(i64, String, String)]) -> String {
    completion_message_for(batch, results, &[])
}
/// `completion_message`; `chief` holds the sessions an owner command relayed by the Chief
/// started or fed. When every result is one of them the lead tells the Mono to answer in one
/// line and not to carry on; a mixed batch keeps its normal lead and names them instead.
pub fn completion_message_for(
    batch: Batch,
    results: &[(i64, String, String)],
    chief: &[i64],
) -> String {
    let budget = (BATCH_CHARS / results.len().max(1)).clamp(200, RESULT_CHARS);
    let report = results
        .iter()
        .map(|(id, title, prose)| {
            // Titles and replies are a session's own words: they must not carry the header of a
            // command from the Chief.
            format!(
                "Session {id}: {}\n{}",
                mono::chief::neutralize_chief_header(title),
                mono::chief::neutralize_chief_header(&monocode_core::response::limit(
                    prose, budget
                ))
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let from_chief: Vec<i64> = results
        .iter()
        .map(|(id, _, _)| *id)
        .filter(|id| chief.contains(id))
        .collect();
    let all_chief = !results.is_empty() && from_chief.len() == results.len();
    let lead = match batch {
        _ if all_chief => mono::chief::COMPLETION_LEAD,
        Batch::Group(_) => {
            "All sessions in this group have stopped. Inspect their results and give an integrated update."
        }
        Batch::Each(_) => {
            "This session has stopped. Inspect its result and continue; other sessions report separately."
        }
    };
    let note = if from_chief.is_empty() || all_chief {
        String::new()
    } else {
        let ids: Vec<String> = from_chief.iter().map(|id| format!("#{id}")).collect();
        format!(
            "\nSessions {} were work an owner command relayed by the Chief started or fed: report their result in one line and do not continue them unless the owner asks.",
            ids.join(", ")
        )
    };
    format!("[Delegated work completed]\n{lead}{note}\n\n{report}")
}
/// The tab group palette index of a Mono's color.
fn folder_color(color: u32) -> Option<usize> {
    mono::COLORS_MONO
        .iter()
        .position(|c| *c == color)
        .map(|n| if n == 8 { 6 } else { n + 1 })
}
impl Monos {
    /// Ends a call that failed: when it carried a Chief proposal this Mono holds, the proposal
    /// is refused with the same reason first.
    fn finish_bound(
        &mut self,
        call: Call,
        proposal: Option<&str>,
        mono_id: &str,
        reason: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(proposal) = proposal {
            self.chief_refuse_bound(proposal, mono_id, &reason, cx);
        }
        self.finish_call(call, Err(reason), cx);
    }
}
pub fn text(v: &Value, key: &str, max: usize) -> Result<String, String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty() && s.len() <= max)
        .map(str::to_owned)
        .ok_or_else(|| format!("Provide {key} (up to {max} bytes)"))
}
pub(super) fn id(v: &Value, key: &str) -> Result<i64, String> {
    v.get(key)
        .and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()))
        // Cloud sessions live in the remote store, whose session IDs are negative.
        .filter(|n| *n > 0 || (matches!(key, "sessionId" | "besideSessionId") && *n != 0))
        .ok_or_else(|| format!("Provide {key}"))
}
fn flag(v: &Value, key: &str, default: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}
pub(super) fn fingerprint(call: &Call) -> String {
    files::content_hash(&format!("{}:{}", call.action, call.input))
}
/// What a `sessions.delete` with `providerFiles` answers, and whether the
/// launches it dismissed must be restored: they must whenever the delete may
/// not have happened, which includes a channel that closed with no outcome.
pub fn delete_reply(
    session: i64,
    outcome: Result<Result<FilesOutcome, String>, async_channel::RecvError>,
) -> (Result<Value, String>, bool) {
    match outcome {
        Ok(Ok(files)) => {
            let mut value = json!({"sessionId":session,"deleted":true});
            match files {
                FilesOutcome::Removed => value["providerFiles"] = json!("removed"),
                FilesOutcome::Nothing => value["providerFiles"] = json!("none"),
                FilesOutcome::Failed(problems) => {
                    value["providerFiles"] = json!("failed");
                    value["problems"] = json!(problems);
                }
            }
            (Ok(value), false)
        }
        Ok(Err(error)) => (Err(error), true),
        Err(_) => (
            Err("The outcome of the delete is unknown. Check sessions.list before retrying".into()),
            true,
        ),
    }
}
impl Monos {
    /// After `cloud.delete`: the sessions on the deleted instance are gone from the store, so
    /// their launches are dismissed and the window forgets them, or the Sub-agents panel keeps
    /// showing them (as working, when their start never finished).
    pub fn forget_deleted_cloud(
        &mut self,
        cloud: monocode_core::cloud_sessions::CloudRef,
        ids: Vec<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for m in &mut self.roster.monos {
            for launch in &mut m.launches {
                if ids.contains(&launch.session_id) {
                    launch.dismissed = true;
                }
            }
        }
        self.save(cx);
        let owner = self.owner.clone();
        let handle = window.window_handle();
        let app: &mut App = cx;
        // Deferred like the other removals, to stay clear of the entities being updated now.
        app.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.forget_deleted_cloud(&cloud, &ids, window, cx);
            });
        });
        cx.notify();
    }
    /// The thread a launch made by `caller` belongs to, so its results go back there (7). Only a
    /// Threads Mono's launches carry one: a Single Mono's resolve to the permanent thread. A
    /// launch of the main channel session never reports into that session: it belongs to the
    /// thread the agent opened this turn, else to a thread made now (see `main_launch_thread`).
    pub fn launch_thread(
        &mut self,
        mono_id: &str,
        caller: i64,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.launch_thread_titled(mono_id, caller, "Delegated work", "", true, cx)
    }
    /// [`Self::launch_thread`] naming the thread a main session's launch needs made (`title`),
    /// telling the thread's agent what the work is (`request`, the launch prompt or the message
    /// sent), and saying whether it may be made (`create`): work that reports nothing back needs
    /// none.
    pub fn launch_thread_titled(
        &mut self,
        mono_id: &str,
        caller: i64,
        title: &str,
        request: &str,
        create: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if self.roster.get(mono_id)?.chat_type != ChatType::Threads {
            return None;
        }
        if self.is_main_session(caller) {
            return self.main_launch_thread(mono_id, caller, title, request, create, cx);
        }
        self.session_thread(mono_id, caller, cx)
    }
    /// The thread the conversation of `caller` is (a Threads Mono's thread, or the home of a
    /// habit or heartbeat run). For a main session this is the main row itself, so what posts
    /// into the conversation it came from (a card, a notice) uses this and not `launch_thread`.
    pub fn session_thread(
        &mut self,
        mono_id: &str,
        caller: i64,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if self.roster.get(mono_id)?.chat_type != ChatType::Threads {
            return None;
        }
        self.thread_of_session(caller)
            .filter(|live| live.mono == mono_id)
            .and_then(|live| live.thread)
            // A habit or heartbeat run asking for a home gets it now, once.
            .or_else(|| {
                self.running
                    .get(&caller)
                    .is_some_and(|r| r.mono == mono_id)
                    .then(|| self.run_home(caller, cx))
                    .flatten()
                    .or_else(|| {
                        self.threads
                            .run_threads
                            .get(&caller)
                            .map(|(_, thread)| thread.clone())
                    })
            })
    }
    fn app_caller(&self, call: &Call) -> Result<Mono, String> {
        // `chief.*` belongs to the Chief's own chat, which never reaches this function.
        if mono::chief::is_action(&call.action) {
            return Err(super::chief::NOT_A_CHIEF.into());
        }
        let mono = self
            .mono_of_session(call.session)
            .or_else(|| {
                self.running
                    .get(&call.session)
                    .and_then(|r| self.roster.get(&r.mono))
            })
            .cloned()
            .ok_or("This Mono no longer owns an active app capability")?;
        // A habit run.
        let habit_run = self.running.contains_key(&call.session);
        let heartbeat = self
            .running
            .get(&call.session)
            .is_some_and(|r| r.habit == mono::heartbeat::RUN_ID);
        if call.action.starts_with("habits.")
            && !matches!(call.action.as_str(), "habits.list" | "habits.export")
            && habit_run
        {
            return Err("A habit run cannot schedule more runs".into());
        }
        // A terminal outlives the turn that started it and can run commands: only the Mono's
        // own chat drives them, never an unattended or injected context.
        if call.action.starts_with("terminals.") && (habit_run || heartbeat) {
            return Err("A habit run or heartbeat cannot use terminals".into());
        }
        // The checkpoint is the state of this Mono's own conversation: a habit run or
        // heartbeat reads untrusted text and must not rewrite what the chat will trust.
        if call.action == "checkpoint.write" && (habit_run || heartbeat) {
            return Err("A habit run or heartbeat cannot write the checkpoint".into());
        }
        // Restarting the app is only ever the user's request, made in the Mono's own chat.
        if call.action == "app.update" && (habit_run || heartbeat) {
            return Err("A habit run or heartbeat cannot update the app".into());
        }
        // Adding a project changes what the user sees and works in: only the Mono's own chat.
        if call.action == "projects.add" && (habit_run || heartbeat) {
            return Err("A habit run or heartbeat cannot add projects".into());
        }
        // Another Mono's chat starts a turn there, in projects this Mono was never given. Habit
        // runs read untrusted source text, and a heartbeat starts again at depth 0: only the
        // Mono's own chat sends. Listing the other Monos stays allowed.
        // A habit run reads untrusted text: only the Mono's chat answers for the user.
        if call.action == "sessions.answer" && (habit_run || heartbeat) {
            return Err(mono::needs_input::UNATTENDED.into());
        }
        if call.action == "monos.send" && (habit_run || heartbeat) {
            return Err("A habit run or heartbeat cannot message other Monos".into());
        }
        // Opening a thread or writing into one is the main channel's way to hand out work: an
        // unattended run reads untrusted text, and a thread's own agent works inside its thread
        // (it may list and read the others). A Single Mono is refused by `threads_call`.
        if matches!(call.action.as_str(), "threads.open" | "threads.send")
            && mono.chat_type == ChatType::Threads
            && !self.is_main_session(call.session)
        {
            return Err(if habit_run || heartbeat {
                "A habit run or heartbeat cannot open threads or send into them".into()
            } else {
                "threads.open and threads.send work only in the main channel".into()
            });
        }
        if call.action.starts_with("workflows.") && heartbeat {
            return Err("A heartbeat cannot use workflows".into());
        }
        // A habit run reads workflows and starts them; the Mono's chat changes them.
        if call.action.starts_with("workflows.")
            && habit_run
            && !matches!(
                call.action.as_str(),
                "workflows.list" | "workflows.get" | "workflows.runs" | "workflows.run"
            )
        {
            return Err("A habit run can only read and run workflows".into());
        }
        // Moving a session between this computer and the cloud pushes a branch and creates or
        // wakes a workspace: never from an unattended or injected context. Reading the state of
        // a move stays allowed.
        if matches!(
            call.action.as_str(),
            monocode_core::mono::move_api::MOVE_TO_CLOUD
                | monocode_core::mono::move_api::MOVE_TO_LOCAL
                | monocode_core::mono::move_api::CANCEL_MOVE
        ) && (habit_run || heartbeat)
        {
            return Err(
                "A habit run or heartbeat cannot move sessions to or from the cloud".into(),
            );
        }
        Ok(mono)
    }
    /// A session that a Mono must not manage through the app: its own, another Mono's chat, a
    /// habit run and a worker. The one rule of `sessions.delete`,
    /// `sessions.archive` with a cloud stop or delete, and the move actions.
    pub(super) fn unmanaged_session(&self, session: i64, caller: i64, cx: &App) -> bool {
        session == caller
            || self.is_mono_session(session)
            || self.running.contains_key(&session)
            || self.owner.mono_is_worker(session, cx) == Some(true)
    }
    pub(super) fn finish_call(
        &mut self,
        call: Call,
        result: Result<Value, String>,
        cx: &mut Context<Self>,
    ) {
        let result = self.decorate_main_result(&call, result);
        if call.action.starts_with("workflows.")
            && matches!(&result, Err(error) if error == LEGACY_ID_ERROR)
        {
            self.tell_legacy_workflow(&call, cx);
        }
        let key = (call.session, call.request_id.clone());
        self.app_pending.remove(&key);
        if let Some(draft) = self.audit_drafts.remove(&key) {
            self.audit(draft.finished(now_ms(), &result), cx);
        }
        // A read has nothing to replay, and a day's list is large to keep as a receipt.
        if matches!(
            call.action.as_str(),
            "today.list"
                | "board.list"
                | "playbook.read"
                | "usage.recent"
                | "recall.search"
                | "today.sources"
                | "today.statuses"
                | "today.tags"
                | "terminals.list"
                | "terminals.read"
                | "projects.list"
        ) {
            let _ = call.reply.send(result);
            return;
        }
        if self.app_results.len() > 1024
            && let Some(key) = self.app_results.keys().next().cloned()
        {
            self.app_results.remove(&key);
        }
        self.app_results
            .insert(key, (fingerprint(&call), result.clone()));
        let store = self.store.clone();
        let receipt_key = format!(
            "mono-app-receipt:{}:{}",
            call.session,
            files::content_hash(&call.request_id)
        );
        let receipt =
            serde_json::to_string(&(fingerprint(&call), result.clone())).unwrap_or_default();
        let previous = self.writes.take();
        self.writes = Some(cx.spawn(async move |_, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let work = cx
                .background_executor()
                .spawn(async move { locked(&store)?.save_setting(&receipt_key, &receipt) });
            let reply = work
                .await
                .map(|_| ())
                .map_err(|e| format!("Could not persist app result: {e}"));
            let _ = call.reply.send(reply.and(result));
        }));
    }
    /// `sessions.delete` with `providerFiles`: the reply waits for the delete
    /// and the file cleanup, so it can say what became of the files. The launch
    /// flags dismissed for the delete go back if the delete is refused.
    fn delete_with_files(
        &mut self,
        call: Call,
        session: i64,
        flipped: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (report, outcome) = async_channel::bounded(1);
        let owner = self.owner.clone();
        let handle = window.window_handle();
        let input = call.input.clone();
        let app: &mut App = cx;
        // Deferred like the other removals, to stay clear of the entities that
        // are being updated right now.
        app.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.mono_delete_with_files(session, report, &input, window, cx);
            });
        });
        cx.spawn(async move |this, cx| {
            let outcome = outcome.recv().await;
            let _ = this.update(cx, |this, cx| {
                let (result, undo) = delete_reply(session, outcome);
                if undo {
                    for m in &mut this.roster.monos {
                        if flipped.contains(&m.id) {
                            for launch in &mut m.launches {
                                if launch.session_id == session {
                                    launch.dismissed = false;
                                }
                            }
                        }
                    }
                    this.save(cx);
                }
                this.finish_call(call, result, cx);
            });
        })
        .detach();
    }
    /// `sessions.delete` with `removeWorktree`: the reply waits for the delete
    /// and the worktree removal. The launch flags dismissed for the delete go
    /// back if the delete is refused.
    fn delete_removing_worktree(
        &mut self,
        call: Call,
        session: i64,
        flipped: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (reply, answer) = async_channel::bounded(1);
        let owner = self.owner.clone();
        let handle = window.window_handle();
        let app: &mut App = cx;
        // Deferred like the other removals, to stay clear of the entities that
        // are being updated right now.
        app.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = owner.app_delete_removing_worktree(session, reply, window, cx);
            });
        });
        cx.spawn(async move |this, cx| {
            let result = answer.recv().await.unwrap_or_else(|_| {
                Err(
                    "The outcome of the delete is unknown. Check sessions.list before retrying"
                        .into(),
                )
            });
            let _ = this.update(cx, |this, cx| {
                if result.is_err() {
                    for m in &mut this.roster.monos {
                        if flipped.contains(&m.id) {
                            for launch in &mut m.launches {
                                if launch.session_id == session {
                                    launch.dismissed = false;
                                }
                            }
                        }
                    }
                    this.save(cx);
                }
                this.finish_call(call, result, cx);
            });
        })
        .detach();
    }
    /// `sessions.archive`: with `cloud`, keeps, stops or deletes the workspace of a cloud
    /// session after archiving it; without, only archives. Either way the reply is the real
    /// outcome of the store write. The launch flags dismissed for the archive go back if
    /// nothing was archived.
    fn archive_cloud(
        &mut self,
        call: Call,
        session: i64,
        flipped: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (reply, answer) = async_channel::bounded(1);
        let owner = self.owner.clone();
        let handle = window.window_handle();
        let choice = call.input["cloud"].as_str().unwrap_or_default().to_owned();
        // Kept for compatibility: an archive never waits for a local copy any more.
        let backup = call.input["backup"].as_bool().unwrap_or(true);
        let with_cloud = call.input.get("cloud").is_some();
        let app: &mut App = cx;
        app.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let _ = if with_cloud {
                    owner.app_archive_cloud(session, &choice, backup, reply, window, cx)
                } else {
                    owner.mono_archive(session, reply, cx)
                };
            });
        });
        cx.spawn(async move |this, cx| {
            let outcome = match answer.recv().await {
                Ok(result) => result,
                Err(_) => Err(crate::monos::ArchiveFailure {
                    message:
                        "The outcome of the archive is unknown. Check sessions.list before retrying"
                            .into(),
                    archived: false,
                }),
            };
            let archived = match &outcome {
                Ok(value) => value["archived"] == true,
                Err(failure) => failure.archived,
            };
            let result = outcome.map_err(|failure| failure.message);
            let _ = this.update(cx, |this, cx| {
                if !archived {
                    for m in &mut this.roster.monos {
                        if flipped.contains(&m.id) {
                            for launch in &mut m.launches {
                                if launch.session_id == session {
                                    launch.dismissed = false;
                                }
                            }
                        }
                    }
                    this.save(cx);
                }
                this.finish_call(call, result, cx);
            });
        })
        .detach();
    }
    /// `sessions.moveToCloud|moveToLocal|moveStatus|cancelMove`: quick answers on the UI thread;
    /// the moves themselves run on workers owned by the shell.
    fn move_call(
        &mut self,
        action: &str,
        input: &Value,
        project: &str,
        caller: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        use monocode_core::mono::move_api as api;
        if !self.owner.is_alive() {
            return Err("The app is not available right now".into());
        }
        let session = api::session_of(input)?;
        if action != api::MOVE_STATUS && self.unmanaged_session(session, caller, cx) {
            return Err("Only other regular project sessions can be managed here".into());
        }
        let shell = &self.owner;
        let gone = || "The app is not available right now".to_owned();
        match action {
            api::MOVE_TO_CLOUD => shell
                .api_move_to_cloud(project, api::parse_move_to_cloud(input)?, cx)
                .map_err(|_| gone())?,
            api::MOVE_TO_LOCAL => shell
                .api_move_to_local(project, session, window, cx)
                .map_err(|_| gone())?,
            api::MOVE_STATUS => shell
                .api_move_status(project, session, cx)
                .ok_or_else(gone)?,
            _ => shell
                .api_cancel_move(project, session, cx)
                .map_err(|_| gone())?,
        }
    }
    /// Puts the summary of a run in the Mono's chat, with a card for each session the run started
    /// (`cards` is the session id and title of each). A Mono that was deleted has no chat to report
    /// to. The Workflows entity calls this for `reportTo` and for the Mono that started the run.
    /// A Single Mono posts it into its permanent thread; a Threads Mono gets a new root thread
    /// `Workflow . <name>` with the run info (7).
    pub fn workflow_post(
        &mut self,
        mono_id: &str,
        text: String,
        cards: Vec<(i64, String)>,
        report: WorkflowReport,
        cx: &mut Context<Self>,
    ) {
        let Some(chat_type) = self.roster.get(mono_id).map(|m| m.chat_type) else {
            return;
        };
        let cards: Vec<String> = cards
            .into_iter()
            .map(|(session, title)| {
                json!({"id": mono::new_id(), "type": "session", "sessionId": session, "title": title, "state": "Saved"})
                    .to_string()
            })
            .collect();
        if chat_type == ChatType::Threads {
            let body = RootBody {
                text,
                run: Some(report.run),
                cards,
                ..RootBody::default()
            };
            self.route_report(
                mono_id,
                RouteEvent::Workflow { name: report.name },
                body,
                cx,
            );
            self.save(cx);
            return;
        }
        let Some(mono) = self.roster.get_mut(mono_id) else {
            return;
        };
        mono.pending_reports.push(text);
        mono.pending_reports
            .extend(cards.into_iter().map(|card| format!("mono-card:{card}")));
        self.ensure_chat(mono_id, cx);
        self.save(cx);
        self.dispatch(mono_id, cx);
    }

    /// A Mono used the id of a workflow from before workflows were global: it is told once, in its
    /// chat and without a phone push, what the error already said.
    fn tell_legacy_workflow(&mut self, call: &Call, cx: &mut Context<Self>) {
        let Ok(mono) = self.app_caller(call) else {
            return;
        };
        let Some(entry) = self
            .roster
            .get_mut(&mono.id)
            .filter(|m| !m.legacy_workflow_noticed)
        else {
            return;
        };
        entry.legacy_workflow_noticed = true;
        let text = format!(
            "{LEGACY_ID_ERROR}. Workflows are now shared by every Mono, and the old per-Mono ones are no longer used."
        );
        // Told in the thread that asked (a Threads Mono), else in its permanent chat.
        let thread = self.session_thread(&mono.id, call.session, cx);
        self.post_quiet(&mono.id, thread, text, cx);
    }

    /// Puts the result of a remote update in the Mono's chat. It waits in the Mono's pending
    /// reports until the chat can take it, so it also works right after a launch. False when
    /// the Mono is gone.
    /// `thread` is the thread of a Threads Mono that asked for the update: the result lands there,
    /// else in a new root post (7).
    pub fn post_update_result(
        &mut self,
        mono: &str,
        thread: Option<&str>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.roster.get(mono).is_none() {
            return false;
        }
        self.post_quiet(mono, thread.map(str::to_owned), text.to_owned(), cx);
        true
    }
    /// A quiet post (no turn) in the chat of a Mono: a Single Mono's permanent thread takes it
    /// through `quiet_reports`; a Threads Mono's goes to the thread given, else a new root post.
    fn post_quiet(
        &mut self,
        mono: &str,
        thread: Option<String>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if self.post_to_thread(
            mono,
            RouteEvent::Remote { thread },
            "assistant",
            text.clone(),
            cx,
        ) {
            self.save(cx);
            return;
        }
        let Some(entry) = self.roster.get_mut(mono) else {
            return;
        };
        entry.quiet_reports.push(text);
        self.ensure_chat(mono, cx);
        self.save(cx);
        self.dispatch(mono, cx);
    }
    pub(super) fn call_work(
        &mut self,
        call: Call,
        mono_id: String,
        work: impl FnOnce(Database) -> Result<(Value, Effect), String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let store = self.store.clone();
        let work = cx.background_executor().spawn(async move { work(store) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let result = result.map(|(value, effect)| {
                    match effect {
                        Effect::None => (),
                        Effect::Card(value) => {
                            this.hold_card(call.session, &mono_id, value, cx);
                            this.save(cx);
                        }
                        Effect::CloudDeleted(cloud, ids) => {
                            this.forget_deleted_cloud(cloud, ids, window, cx);
                        }
                        Effect::Start(started) => {
                            this.apply_started(
                                &mono_id,
                                call.session,
                                &call.input,
                                *started,
                                Some(window),
                                cx,
                            );
                        }
                    }
                    // Reads change nothing: they must not make the page reload.
                    if (call.action.starts_with("today.")
                        && !matches!(
                            call.action.as_str(),
                            "today.list" | "today.sources" | "today.statuses" | "today.tags"
                        ))
                        || (call.action == "sessions.pullEvidence"
                            && call.input.get("taskId").is_some_and(|v| !v.is_null()))
                    {
                        this.today.bump();
                    }
                    if call.action.starts_with("habits.") {
                        this.reload_today_habits(cx);
                    }
                    if call.action.starts_with("board.") && call.action != "board.list" {
                        this.board_changed(&mono_id, cx);
                    }
                    this.reload_files(&mono_id, cx);
                    // Workflows are global: the open page shows what a Mono saved, whichever Mono
                    // is open.
                    if call.action.starts_with("workflows.") && this.workflows_requested() {
                        this.refresh_workflows(cx);
                    }
                    this.refresh_cards(cx);
                    this.changed(cx);
                    value
                });
                // Whatever the start did, its proposal is no longer held; a start that failed
                // refuses it, so the turn cannot end as `NotAttempted` and be retried.
                if call.action == "sessions.start"
                    && let Some(proposal) = call.input.get("proposalId").and_then(Value::as_str)
                {
                    match &result {
                        Err(reason) => this.chief_start_failed(proposal, &mono_id, reason, cx),
                        Ok(_) => this.chief_start_ended(proposal),
                    }
                }
                this.finish_call(call, result, cx);
            });
        })
        .detach();
    }
    /// Installs a session `sessions.start` (or a workflow run) created: records the launch, opens
    /// the conversation, links it under its parent and files it. `caller` is the session that asked
    /// (a Mono chat or a habit run); `window` is only needed to reveal it.
    pub(super) fn apply_started(
        &mut self,
        mono_id: &str,
        caller: i64,
        input: &Value,
        started: Started,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Started {
            summary,
            settings,
            draft,
            placement,
            parent,
            folder,
            visible,
        } = started;
        let id = summary.id;
        // A cloud session runs on a codespace (its cwd is a remote key) but the sidebar lists it
        // under the local project it twins, so it is recorded and filed there.
        let project = launch_project(&self.store, id, &summary.cwd);
        let origin = self
            .chats
            .values()
            .chain(self.running.values().map(|r| &r.view))
            .find(|v| v.read(cx).summary.id == caller)
            .map(|v| v.read(cx).mono_turn)
            .unwrap_or(0);
        let run_chat = self.run_chat(caller, mono_id);
        let (origin_turn, each) = report_to(caller, origin, run_chat, input);
        // A start that carried a Chief proposal uses it now that the session exists; its launch
        // then reports back with the owner-command lead.
        let launch_origin = input
            .get("proposalId")
            .and_then(Value::as_str)
            .filter(|proposal| {
                let prompt = text(input, "prompt", 65536).unwrap_or_default();
                self.chief_start_accepted(proposal, mono_id, id, &summary.title, &prompt, cx)
            })
            .map(|proposal| mono::LaunchOrigin {
                proposal_id: proposal.to_owned(),
                follow_up_id: None,
            });
        let notify = flag(input, "notifyOnComplete", !draft);
        let request = text(input, "prompt", 65536).unwrap_or_default();
        let thread =
            self.launch_thread_titled(mono_id, caller, &summary.title, &request, notify, cx);
        if let Some(mono) = self.roster.get_mut(mono_id) {
            mono.launches.push(Launch {
                session_id: id,
                cwd: project.clone(),
                title: summary.title.clone(),
                harness: summary.provider.clone(),
                model: settings.model.clone(),
                origin_turn,
                notify_on_complete: notify,
                each,
                completed: false,
                dismissed: false,
                visible,
                origin: launch_origin,
                thread,
            });
        }
        self.note_run_session(caller, id, true);
        let _ = self.owner.mono_install_app(summary, settings, draft, cx);
        if let Some(parent) = parent {
            let _ = self.owner.mono_link_started(id, parent, cx);
        }
        self.save(cx);
        match folder {
            Some(folder) => self.file_launch(mono_id, &project, id, folder, cx),
            None => self.group_launch(mono_id, id, cx),
        }
        // Like Tauri, Mono launches stay in the background even if the agent asks to
        // reveal a tab. Only an explicit split places a new session in the workspace.
        if let Some(window) = window
            && placement.is_some()
        {
            let _ = self.owner.app_place_launch(id, placement, true, window, cx);
        }
    }
    /// Who a call comes from: a Mono's chat or run (`Some`), or the Chief's chat (`None`, which
    /// only the Chief's own actions get through).
    fn caller_of(&self, call: &Call) -> Result<Option<Mono>, String> {
        if self.is_chief_session(call.session) {
            self.chief_caller(call).map(|()| None)
        } else {
            self.app_caller(call).map(Some)
        }
    }
    pub fn app_call(&mut self, mut call: Call, _window: &mut Window, cx: &mut Context<Self>) {
        // What the Mono says about the call (why, based on what, its task category) is the
        // app's, never the action's: it is taken out before anything reads the input.
        let intent = match mono::autonomy::take_intent(&mut call.input) {
            Ok(intent) => intent,
            Err(error) => {
                let _ = call.reply.send(Err(error));
                return;
            }
        };
        if let Err(error) = self.caller_of(&call) {
            let _ = call.reply.send(Err(error));
            return;
        }
        if let Err(error) = mono::api::validate(&call.action, &call.input) {
            let _ = call.reply.send(Err(error));
            return;
        }
        let key = (call.session, call.request_id.clone());
        if let Some((hash, result)) = self.app_results.get(&key) {
            let _ = call.reply.send(if hash == &fingerprint(&call) {
                result.clone()
            } else {
                Err("Request ID was already used with different input".into())
            });
            return;
        }
        if !self.app_pending.insert(key.clone()) {
            let _ = call.reply.send(Err(
                "Request is still running; retry with the same request ID".into(),
            ));
            return;
        }
        let receipt_key = format!(
            "mono-app-receipt:{}:{}",
            call.session,
            files::content_hash(&call.request_id)
        );
        let store = self.store.clone();
        let lookup = cx.background_executor().spawn(async move {
            locked(&store)?
                .setting(&receipt_key)?
                .map(|raw| {
                    serde_json::from_str::<(String, Result<Value, String>)>(&raw)
                        .map_err(|error| error.to_string())
                })
                .transpose()
        });
        cx.spawn(async move |this, cx| {
            let stored = lookup.await;
            let _ = this.update_in(cx, |this, window, cx| {
                // Capabilities may have been revoked while storage was busy.
                let mono = match this.caller_of(&call) {
                    Ok(mono) => mono,
                    Err(error) => {
                        this.app_pending.remove(&key);
                        let _ = call.reply.send(Err(error));
                        return;
                    }
                };
                match stored {
                    Ok(None) => match mono {
                        Some(mono) => this.app_call_gated(call, mono, intent, window, cx),
                        None => this.chief_call(call, window, cx),
                    },
                    Ok(Some((hash, result))) => {
                        this.app_pending.remove(&key);
                        let _ = call.reply.send(if hash == fingerprint(&call) {
                            result
                        } else {
                            Err("Request ID was already used with different input".into())
                        });
                    }
                    Err(error) => {
                        this.app_pending.remove(&key);
                        // A failed read is not a missing receipt: replaying the
                        // action could repeat a mutation that already committed.
                        let _ = call
                            .reply
                            .send(Err(format!("Could not read app result: {error}")));
                    }
                }
            });
        })
        .detach();
    }
    /// The autonomy gate (`mono::autonomy`): every app call of a Mono passes here once, after
    /// its receipt was looked up and before anything runs. Observe refuses a change, Propose and
    /// the hard rules turn it into an approval card, Act runs it.
    fn app_call_gated(
        &mut self,
        call: Call,
        mono: Mono,
        mut intent: mono::autonomy::Intent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use mono::action_log::{self, Approver, Entry};
        use mono::autonomy::{self, Caller, Decision};
        // A nightly check reads and reports: its run is held at Observe whatever the Mono allows.
        let nightly = self
            .running
            .get(&call.session)
            .is_some_and(|run| run.habit == mono::playbook::NIGHTLY_ID);
        // A Mono action's turn runs at most at its task category's level; the call belongs to
        // that category unless the Mono names one itself (which can only lower it further).
        let quick = self.quick_turn_for(&mono, call.session);
        let autonomy_now = if nightly {
            mono::playbook::nightly_autonomy()
        } else if let Some(turn) = &quick {
            if intent.task.is_none() {
                intent.task = Some(turn.category.clone());
            }
            mono::quick_actions::capped(&mono.autonomy, turn.level)
        } else {
            mono.autonomy.clone()
        };
        let (held_by, level) =
            autonomy::level_of(&call.action, &call.input, &autonomy_now, &intent);
        let draft = |rule: Option<&str>| {
            Entry::new(
                now_ms(),
                &mono.id,
                call.session,
                &call.action,
                &call.input,
                level,
                &intent,
                rule,
            )
            .held_by(held_by)
        };
        let key = (call.session, call.request_id.clone());
        let logged = action_log::logged(&call.action);
        // The nightly check reads untrusted PR and session text, so it writes nothing at all, its
        // own notes (soul, memory, board) included: it only reports. Checked before the Chief's
        // `proposalId` path, so it cannot spend an approved proposal either.
        if nightly && !matches!(autonomy::kind_of(&call.action), Some(autonomy::Kind::Read)) {
            let reason = mono::playbook::NIGHTLY_REFUSED.to_owned();
            if logged {
                self.audit(draft(None).refused(now_ms(), &reason), cx);
            }
            self.finish_call(call, Err(reason), cx);
            return;
        }
        // An owner's command relayed by the Chief was approved on its own card; the app checks
        // the proposal before anything runs (`chief_check_bound`), so a made-up id gets nowhere.
        // That check binds the prompt (and refuses a hard-rule ask in the context around it);
        // any setting the card did not show is refused here.
        if matches!(call.action.as_str(), "sessions.send" | "sessions.start")
            && call.input.get("proposalId").is_some()
        {
            if let Some(reason) = autonomy::bound_call_refusal(&call.input) {
                if logged {
                    let mut entry = draft(None);
                    entry.approver = Some(Approver::Chief);
                    self.audit(entry.refused(now_ms(), &reason), cx);
                }
                self.finish_call(call, Err(reason), cx);
                return;
            }
            let mut entry = draft(None);
            entry.approver = Some(Approver::Chief);
            self.audit_drafts.insert(key, entry);
            self.app_call_ready(call, mono, window, cx);
            return;
        }
        // A call the app would refuse anyway is refused with its own reason, and never asks.
        if let Some(reason) = self.refused_before_asking(&call, cx) {
            if logged {
                self.audit(draft(None).refused(now_ms(), &reason), cx);
            }
            self.finish_call(call, Err(reason), cx);
            return;
        }
        let caller = if self.running.contains_key(&call.session) {
            Caller::Unattended
        } else {
            Caller::Chat
        };
        let gate_input = self.gate_input(&call, cx);
        match autonomy::decide(&call.action, &gate_input, &autonomy_now, &intent, caller) {
            Decision::Allow => {
                if logged {
                    let mut entry = draft(None);
                    entry.approver = Some(Approver::Autonomy);
                    self.audit_drafts.insert(key, entry);
                }
                self.app_call_ready(call, mono, window, cx)
            }
            Decision::Refuse(reason) => {
                if logged {
                    self.audit(draft(None).refused(now_ms(), &reason), cx);
                }
                self.finish_call(call, Err(reason), cx)
            }
            Decision::Ask(ask) => {
                let entry = draft(ask.rule.map(|rule| rule.id));
                self.autonomy_ask(call, mono, ask, intent, gate_input, entry, cx)
            }
        }
    }
    /// What the gate checks the hard rules against: the call's input and, for `sessions.answer`,
    /// the request it answers (`pendingRequest`), so approving a session's "gh pr merge" prompt
    /// or answering its "Merge the PR?" question asks the owner like merging does.
    fn gate_input(&self, call: &Call, cx: &App) -> Value {
        use mono::needs_input::Pending;
        let mut input = call.input.clone();
        if call.action != "sessions.answer" {
            return input;
        }
        let Some(pending) = id(&call.input, "sessionId")
            .ok()
            .and_then(|session| self.owner.mono_session_entity(session, cx))
            .and_then(|view| view.read(cx).mono_pending_input(cx))
        else {
            // Nothing waits now: a card for it is bound to "no request", so it can never answer
            // a request that arrives later.
            input["pendingRequestId"] = Value::String(String::new());
            return input;
        };
        input["pendingRequestId"] = Value::String(pending.fingerprint());
        let text = match pending {
            // Only an approval needs checking; a denial changes nothing.
            Pending::Approval(a) if call.input["approve"] == true => {
                format!("{}\n{}", a.title, a.detail)
            }
            Pending::Approval(_) => return input,
            Pending::Question(_) if call.input["skip"] == true => return input,
            Pending::Question(q) => std::iter::once(q.title)
                .chain(q.items.into_iter().map(|item| item.prompt))
                .collect::<Vec<_>>()
                .join("\n"),
        };
        input["pendingRequest"] = Value::String(text);
        input
    }
    /// The refusals of `app_call_ready` that do not depend on when the call runs (the Chief's
    /// chat, a session the Mono may not manage): checked before a card opens, and again when the
    /// approved call runs.
    fn refused_before_asking(&self, call: &Call, cx: &App) -> Option<String> {
        if call.action == "projects.add" {
            // The folder checks the app runs anyway: a path that cannot be added never asks.
            let raw = call.input["path"].as_str().unwrap_or_default();
            let home = monocode_core::project_add::home_dir();
            return monocode_core::project_add::resolve(raw, home.as_deref()).err();
        }
        if !call.action.starts_with("sessions.") {
            return None;
        }
        let target = id(&call.input, "sessionId").ok()?;
        if self.is_chief_session(target) {
            return Some(super::chief::CHIEF_CHAT_REFUSED.into());
        }
        let manages = call.action == "sessions.delete"
            || (call.action == "sessions.archive"
                && matches!(call.input["cloud"].as_str(), Some("stop" | "delete")));
        (manages && self.unmanaged_session(target, call.session, cx))
            .then(|| "Only other regular project sessions can be managed here".into())
    }
    /// Appends one row to the Mono's audit trail, off the UI thread. A row that cannot be written
    /// (a read-only store) is dropped: the trail never blocks or fails an action.
    pub(super) fn audit(&mut self, entry: mono::action_log::Entry, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let mono = entry.mono_id.clone();
        let write = cx
            .background_executor()
            .spawn(async move { locked(&store)?.mono_action_append(&entry) });
        cx.spawn(async move |this, cx| {
            if write.await.is_ok() {
                let _ = this.update(cx, |this, cx| this.action_log_changed(&mono, cx));
            }
        })
        .detach();
    }
    /// Opens the approval card of a call that asks and answers the call at once: nothing runs
    /// until the owner approves. The card waits on its own thread (the queue blocks); its answer
    /// runs exactly this call or tells the chat it was not approved.
    #[allow(clippy::too_many_arguments)]
    fn autonomy_ask(
        &mut self,
        call: Call,
        mono: Mono,
        ask: mono::autonomy::Ask,
        intent: mono::autonomy::Intent,
        shown: Value,
        mut entry: mono::action_log::Entry,
        cx: &mut Context<Self>,
    ) {
        use mono::action_log::Outcome as Logged;
        use mono::autonomy;
        use mono::browser::trust::approval::{self, Outcome, UserAnswer};
        let queue = approval::queue_for(&mono.id);
        let open = queue
            .pending()
            .iter()
            .filter(|c| c.session_id == autonomy::CARD_SESSION)
            .count();
        if open >= autonomy::MAX_OPEN_CARDS {
            self.audit(entry.refused(now_ms(), autonomy::TOO_MANY_CARDS), cx);
            self.finish_call(call, Err(autonomy::TOO_MANY_CARDS.into()), cx);
            return;
        }
        if !queue.has_listener() {
            let reason = "Autonomy: this needs the owner's approval, but no approval card can be shown right now. Nothing was done; ask the owner in your reply.";
            self.audit(entry.refused(now_ms(), reason), cx);
            self.finish_call(call, Err(reason.into()), cx);
            return;
        }
        let request =
            autonomy::card_request(&mono.id, &mono.label(), &call.action, &shown, &ask, &intent);
        let card = approval::new_card_id();
        entry.card = Some(card.clone());
        self.autonomy_card_sessions
            .insert(card.clone(), call.session);
        self.audit(entry.clone(), cx);
        let (done, answered) = async_channel::bounded(1);
        {
            let card = card.clone();
            let queue = queue.clone();
            std::thread::spawn(move || {
                let (_, outcome) = queue.ask_as(
                    card,
                    request,
                    autonomy::CARD_TIMEOUT,
                    std::time::Duration::from_secs(5),
                    || {},
                );
                let _ = done.send_blocking(outcome);
            });
        }
        // A `sessions.answer` card is for the request the owner was shown, not for whatever the
        // session asks by the time they approve (`answer_input` refuses when it changed).
        let mut bound = call.input.clone();
        if call.action == "sessions.answer" {
            bound["boundRequest"] = shown["pendingRequestId"].clone();
        }
        let pending = (mono.id.clone(), call.session, call.action.clone(), bound);
        self.finish_call(call, Ok(autonomy::waiting_reply(&card, &ask)), cx);
        cx.spawn(async move |this, cx| {
            let outcome = answered.recv().await.unwrap_or(Outcome::Withdrawn);
            let approved = matches!(
                outcome,
                Outcome::Answered(UserAnswer::AllowOnce | UserAnswer::AllowConversation)
            );
            let by = queue.take_answerer(&card);
            let now = now_ms();
            let entry = match outcome {
                _ if approved => {
                    let mut entry = entry;
                    entry.approver = Some(match by {
                        Some(approval::Answerer::Device) => mono::action_log::Approver::Device,
                        _ => mono::action_log::Approver::Computer,
                    });
                    entry.approved_at = Some(now);
                    entry
                }
                Outcome::Answered(_) => entry.with(now, Logged::Declined),
                Outcome::TimedOut | Outcome::Withdrawn => entry.with(now, Logged::Expired),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.autonomy_answered(pending, &card, entry, approved, window, cx)
            });
        })
        .detach();
    }
    /// A card was answered (or timed out): an approved call runs now, as the Mono, past the gate;
    /// either way its chat is told.
    fn autonomy_answered(
        &mut self,
        (mono_id, session, action, input): (String, i64, String, Value),
        card: &str,
        entry: mono::action_log::Entry,
        approved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use mono::autonomy::answered_post;
        self.autonomy_card_sessions.remove(card);
        if !approved {
            self.audit(entry, cx);
            self.autonomy_post(&mono_id, session, answered_post(&action, false, None), cx);
            return;
        }
        let (reply, result) = std::sync::mpsc::channel();
        let call = Call {
            session,
            request_id: format!("approved:{card}"),
            action: action.clone(),
            input,
            reply,
        };
        // The Mono, its chat or its run may be gone since the card opened.
        let mono = match self.caller_of(&call) {
            Ok(Some(mono)) if mono.id == mono_id => mono,
            _ => {
                let error = Err("The Mono can no longer run it (its chat or run ended)".to_owned());
                self.audit(entry.finished(now_ms(), &error), cx);
                self.autonomy_post(
                    &mono_id,
                    session,
                    answered_post(&action, true, Some(&error)),
                    cx,
                );
                return;
            }
        };
        self.audit_drafts
            .insert((call.session, call.request_id.clone()), entry);
        self.app_call_ready(call, mono, window, cx);
        let (done, finished) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let outcome = result
                .recv()
                .unwrap_or_else(|_| Err("The app closed before it finished".into()));
            let _ = done.send_blocking(outcome);
        });
        cx.spawn(async move |this, cx| {
            let result = finished
                .recv()
                .await
                .unwrap_or_else(|_| Err("The app closed before it finished".into()));
            let _ = this.update(cx, |this, cx| {
                this.autonomy_post(
                    &mono_id,
                    session,
                    answered_post(&action, true, Some(&result)),
                    cx,
                )
            });
        })
        .detach();
    }
    /// Puts what became of a card in the Mono's chat, like a run's report: a Single Mono's
    /// permanent chat, or the thread of a Threads Mono whose session (`session`) made the call.
    fn autonomy_post(&mut self, mono_id: &str, session: i64, text: String, cx: &mut Context<Self>) {
        let Some(chat_type) = self.roster.get(mono_id).map(|m| m.chat_type) else {
            return;
        };
        if chat_type == ChatType::Threads {
            // A Threads Mono never reads `pending_reports`: the report wakes the thread that
            // asked (a new root thread when that one is gone). A call of the main session
            // reports, like its cards, to the thread that turn opened, else to a new root thread.
            let thread = if self.is_main_session(session) {
                self.main_turn_thread(session)
            } else {
                self.session_thread(mono_id, session, cx)
            };
            self.enqueue_event(
                mono_id,
                RouteEvent::Completion { thread },
                mono::new_id(),
                text,
                Vec::new(),
                true,
                cx,
            );
            self.ensure_chat(mono_id, cx);
            return;
        }
        let Some(mono) = self.roster.get_mut(mono_id) else {
            return;
        };
        mono.pending_reports.push(text);
        self.ensure_chat(mono_id, cx);
        self.save(cx);
        self.dispatch(mono_id, cx);
    }
    fn app_call_ready(
        &mut self,
        call: Call,
        mono: Mono,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !call.input.is_object() {
            self.finish_call(call, Err("Input must be a JSON object".into()), cx);
            return;
        }
        // A call of the main channel session counts toward the nudge that moves long work into
        // a thread; the text is appended to this call's result (`finish_call`).
        if let Some(nudge) = self.main_nudge(call.session) {
            self.threads
                .nudges
                .insert((call.session, call.request_id.clone()), nudge);
        }
        let mut input = call.input.clone();
        let action = call.action.clone();
        if action.starts_with("sessions.")
            && let Ok(target) = id(&input, "sessionId")
        {
            if self.is_chief_session(target) {
                self.finish_call(call, Err(super::chief::CHIEF_CHAT_REFUSED.into()), cx);
                return;
            }
            // Never another Mono's chat, nor this one's own: a send or a stop there would drive
            // a Mono from outside its own queue.
            if matches!(action.as_str(), "sessions.send" | "sessions.stop")
                && self.mono_of_session(target).is_some()
            {
                self.finish_call(call, Err(super::chief::MONO_CHAT_REFUSED.into()), cx);
                return;
            }
        }
        // A session it starts without naming a model takes the one set for
        // its sessions, if any; the receipt still keys on what it sent.
        if action == "sessions.start"
            && let Some(subsessions) = &mono.subsessions
        {
            let own = self.own_provider_of(&mono.id, Some(call.session), cx);
            let named_account = input.get("account").is_some();
            subsessions.fill(&mut input, &own);
            let filled = input
                .get("account")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if !named_account && let Some(id) = filled {
                // Without a loaded chat the start would fall back to its own default provider,
                // which may not be the one the account belongs to.
                if input.get("harness").is_none()
                    && let Some(fields) = input.as_object_mut()
                {
                    fields.insert("harness".into(), own.clone().into());
                }
                let kind =
                    Kind::from_id(input.get("harness").and_then(Value::as_str).unwrap_or(&own));
                match default_account_check(
                    crate::accounts::get(cx).map(|center| center.read(cx).book.clone()),
                    kind,
                    &id,
                ) {
                    DefaultAccount::Use => {}
                    // A provider without accounts has nothing to choose.
                    DefaultAccount::Drop => {
                        if let Some(fields) = input.as_object_mut() {
                            fields.remove("account");
                        }
                    }
                    DefaultAccount::Gone => {
                        self.finish_call(call, Err(DEFAULT_ACCOUNT_GONE.into()), cx);
                        return;
                    }
                }
            }
        }
        let root = self.root.clone();
        let target = mono.id.clone();
        let project = if action.starts_with("sessions.")
            || action.starts_with("folders.")
            || action.starts_with("worktrees.")
            || action.starts_with("cloud.")
            || action.starts_with("terminals.")
        {
            match mono.project(input.get("project").and_then(Value::as_str)) {
                Ok(p) => p,
                Err(e) => {
                    self.finish_call(call, Err(e), cx);
                    return;
                }
            }
        } else {
            String::new()
        };
        // A start that carries a proposal is checked before anything is created: the app, not
        // the model, decides whether the owner's command may start a session through this Mono.
        if action == "sessions.start"
            && let Some(proposal) = input.get("proposalId").and_then(Value::as_str)
        {
            // The owner approved the prompt: text added beside it was never shown to them.
            if input.get("goal").is_some_and(|g| !g.is_null() && g != "") {
                self.finish_call(call, Err(autonomy_goal_refused()), cx);
                return;
            }
            let prompt = text(&input, "prompt", 65536).unwrap_or_default();
            let draft = flag(&input, "draft", false);
            if let Err(reason) =
                self.chief_check_bound_start(proposal, &mono.id, &project, &prompt, draft, cx)
            {
                self.finish_call(call, Err(reason), cx);
                return;
            }
        }
        let hidden = self.roster.hidden_sessions.clone();
        let run_chat = self.run_chat(call.session, &mono.id);
        let source = self
            .single_chat(&mono.id)
            .or_else(|| self.running.get(&call.session).map(|r| &r.view))
            .cloned();
        let result = match action.as_str() {
            "models.list" => {
                let profiles = Kind::ALL
                    .into_iter()
                    .map(|kind| {
                        let profile = source
                            .as_ref()
                            .filter(|s| s.read(cx).summary.provider == kind.id())
                            .map(|s| s.read(cx).settings.account.clone())
                            .unwrap_or_else(|| {
                                crate::accounts::get(cx)
                                    .map(|center| center.read(cx).selected(kind, &project))
                                    .unwrap_or_default()
                            });
                        (kind, profile)
                    })
                    .collect();
                self.call_work(
                    call,
                    target,
                    move |_| Ok((app::models_catalog(profiles)?, Effect::None)),
                    cx,
                );
                return;
            }
            "accounts.list" => crate::accounts::get(cx)
                .ok_or_else(|| "Provider accounts are unavailable".to_owned())
                .and_then(|center| center.read(cx).app_list(&input)),
            "sessions.start" => {
                self.start_call(call, &input, mono, project, source, cx);
                return;
            }
            action if monocode_core::mono::channel_main::is_action(action) => {
                self.threads_call(call, &mono, cx);
                return;
            }
            "sessions.answer" => self.answer_input(&mono, &input, cx),
            "sessions.list" | "sessions.read" => {
                let views = self.owner.mono_session_views(cx).unwrap_or_default();
                let waiting = self.waiting_input_values(cx);
                self.call_work(call,target,move|store|{
                    // Cloud sessions live on a codespace but belong to this project. Their targets
                    // are read (cached, never waking) before the store is locked.
                    let targets=CloudApi::shared(&store).map(|api|api.session_targets(&project)).unwrap_or_default();
                    let db=locked(&store)?;let all=db.sessions()?;
                    let sessions:Vec<_>=all.iter().filter(|s|!hidden.contains(&s.id)&&(s.cwd==project||targets.contains_key(&s.id))).collect();
                    let value=if action=="sessions.list" {
                        let drafts=db.draft_sessions()?;let metadata=db.mobile_session_metadata()?;
                        let mut facts=db.app_session_facts(&sessions,false)?;
                        json!({"cwd":project,"sessions":sessions.iter().map(|s|{let mut row=json!({"id":s.id,"sessionId":s.id,"title":s.title,"harness":s.provider,"model":metadata.get(&s.id).and_then(|m|m.model.clone()),"busy":views.iter().any(|v|v.id==s.id&&v.busy),"hasDraft":drafts.contains(&s.id),"archived":s.archived});if let Some(Value::Object(extra))=facts.remove(&s.id){row.as_object_mut().unwrap().extend(extra);}cloud_api::annotate(&mut row,targets.get(&s.id));annotate_waiting(&mut row,waiting.get(&s.id));row}).collect::<Vec<_>>()})
                    }else{
                        let session=if let Some(id)=input["sessionId"].as_str(){db.resolve_session_id(id)?}else{id(&input,"sessionId")?};
                        if !sessions.iter().any(|s|s.id==session){return Err("Session is outside the assigned project".into());}
                        let mut page=db.app_conversation(session,&input,views.iter().any(|v|v.id==session&&v.busy),db.draft_sessions()?.contains(&session))?;
                        cloud_api::annotate(&mut page,targets.get(&session));
                        annotate_waiting(&mut page,waiting.get(&session));
                        page
                    };
                    Ok((value,Effect::None))
                },cx);
                return;
            }
            "sessions.send" | "sessions.draft" | "sessions.stop" | "sessions.archive"
            | "sessions.delete" => {
                let session = match id(&input, "sessionId") {
                    Ok(id) => id,
                    Err(e) => {
                        self.finish_call(call, Err(e), cx);
                        return;
                    }
                };
                // Only other regular project sessions can be deleted. Checked before
                // anything is opened or changed.
                if (action == "sessions.delete"
                    || (action == "sessions.archive"
                        && matches!(input["cloud"].as_str(), Some("stop" | "delete"))))
                    && self.unmanaged_session(session, call.session, cx)
                {
                    self.finish_call(
                        call,
                        Err("Only other regular project sessions can be managed here".into()),
                        cx,
                    );
                    return;
                }
                // The proposal this send is bound to. Once it is matched to this Mono, every
                // later refusal is recorded on it, so the turn cannot end as `NotAttempted`
                // and the Mono cannot retry within it.
                let bound = if action == "sessions.send" {
                    input
                        .get("proposalId")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                } else {
                    None
                };
                let view = self
                    .owner
                    .mono_ensure_session(session, cx)
                    .ok()
                    .flatten()
                    .filter(|v| {
                        let cwd = &v.read(cx).summary.cwd;
                        monocode_core::files::path_key(cwd)
                            == monocode_core::files::path_key(&project)
                            // A cloud session is on a codespace but belongs to its local project.
                            || (cwd.starts_with("remote://")
                                && locked(&self.store).is_ok_and(|store| {
                                    cloud_api::is_cloud_session_of(&store, session, &project)
                                }))
                    });
                let Some(view) = view else {
                    self.finish_bound(
                        call,
                        bound.as_deref(),
                        &mono.id,
                        "Session is outside the assigned project".into(),
                        cx,
                    );
                    return;
                };
                // A send that carries a proposal is checked before anything else: the app, not
                // the model, decides whether the owner's command may go out through this Mono.
                if let Some(proposal) = &bound {
                    let prompt = text(&input, "prompt", 65536).unwrap_or_default();
                    if let Err(reason) =
                        self.chief_check_bound(proposal, &mono.id, session, &prompt, cx)
                    {
                        self.finish_call(call, Err(reason), cx);
                        return;
                    }
                }
                if matches!(action.as_str(), "sessions.send" | "sessions.draft")
                    && view.read(cx).move_locked()
                {
                    let reason = crate::conversation::MOVE_PAUSED.into();
                    self.finish_bound(call, bound.as_deref(), &mono.id, reason, cx);
                    return;
                }
                if matches!(action.as_str(), "sessions.send" | "sessions.draft")
                    && view.read(cx).auto_stopping
                {
                    let reason = crate::conversation::AUTO_STOPPING.into();
                    self.finish_bound(call, bound.as_deref(), &mono.id, reason, cx);
                    return;
                }
                if matches!(action.as_str(), "sessions.send" | "sessions.draft")
                    && (view.read(cx).cloud_locked
                        || self.owner.cloud_archive_in_progress(session, cx) == Some(true))
                {
                    let reason = crate::chrome::CLOUD_ARCHIVING.into();
                    self.finish_bound(call, bound.as_deref(), &mono.id, reason, cx);
                    return;
                }
                if action == "sessions.send"
                    && let Some(error) = locked(&self.store).ok().and_then(|store| {
                        monocode_core::cloud_sessions::starting_refusal(&store, session)
                    })
                {
                    self.finish_bound(call, bound.as_deref(), &mono.id, error, cx);
                    return;
                }
                if action == "sessions.send" || action == "sessions.draft" {
                    // An owner's command waits behind everything a Chief command respects (the
                    // follow-up queue included); a plain send only for a busy or drafting session.
                    let must_wait = if bound.is_some() {
                        view.read(cx).chief_must_queue(cx)
                    } else {
                        view.read(cx).busy
                            || view.read(cx).mono_external_pending()
                            || view.read(cx).has_saved_draft()
                            || !view.read(cx).input.read(cx).content.trim().is_empty()
                    };
                    // An owner's command waits in the session's queue; a plain send is refused.
                    if must_wait && bound.is_none() {
                        self.finish_call(
                            call,
                            Err("Session is busy or has an unsent draft".into()),
                            cx,
                        );
                        return;
                    }
                    match text(&input, "prompt", 65536) {
                        Ok(prompt) => {
                            let sent_text = prompt.clone();
                            let mut follow_up = None;
                            if must_wait {
                                match view.update(cx, |v, cx| v.chief_queue(prompt, cx)) {
                                    Ok(id) => follow_up = Some(id),
                                    Err(e) => {
                                        self.finish_bound(call, bound.as_deref(), &mono.id, e, cx);
                                        return;
                                    }
                                }
                            } else {
                                let sent = view.update(cx, |v, cx| {
                                    v.mono_external_send(prompt, action == "sessions.draft", cx)
                                });
                                if let Err(e) = sent {
                                    self.finish_bound(call, bound.as_deref(), &mono.id, e, cx);
                                    return;
                                }
                            }
                            // The send is queued until the history loads, which a stopped instance
                            // never allows: wake or reconnect it (a draft never does), and the queue flushes.
                            if action == "sessions.send"
                                && (if must_wait {
                                    view.read(cx).chief_cloud_asleep()
                                } else {
                                    !view.read(cx).ready_for_external(cx)
                                })
                            {
                                let store = self.store.clone();
                                let view = view.clone();
                                cx.spawn(async move |_, cx| {
                                    crate::cloud_wake::wake_for_send(store, session, view, cx)
                                        .await;
                                })
                                .detach();
                            }
                            // Used from here on: a second send with this proposal is refused.
                            let launch_origin = bound.as_ref().map(|proposal| {
                                self.chief_bound_accepted(
                                    proposal,
                                    follow_up.clone(),
                                    &sent_text,
                                    cx,
                                );
                                mono::LaunchOrigin {
                                    proposal_id: proposal.clone(),
                                    follow_up_id: follow_up.clone(),
                                }
                            });
                            if flag(&input, "notifyOnComplete", false) {
                                let title = view.read(cx).summary.title.clone();
                                let launch_thread = self.launch_thread_titled(
                                    &mono.id,
                                    call.session,
                                    &title,
                                    &sent_text,
                                    true,
                                    cx,
                                );
                                if let Some(m) = self.roster.get_mut(&mono.id) {
                                    let origin = source.map(|v| v.read(cx).mono_turn).unwrap_or(0);
                                    let (origin_turn, each) =
                                        report_to(call.session, origin, run_chat, &input);
                                    if let Some(launch) =
                                        m.launches.iter_mut().find(|l| l.session_id == session)
                                    {
                                        launch.completed = false;
                                        launch.dismissed = false;
                                        launch.notify_on_complete = true;
                                        launch.origin_turn = origin_turn;
                                        launch.each = each;
                                        launch.origin = launch_origin.clone();
                                        launch.thread = launch_thread;
                                    } else {
                                        let summary = &view.read(cx).summary;
                                        let cwd =
                                            launch_project(&self.store, session, &summary.cwd);
                                        m.launches.push(Launch {
                                            session_id: session,
                                            cwd,
                                            title: summary.title.clone(),
                                            harness: summary.provider.clone(),
                                            model: view.read(cx).mono_model(),
                                            origin_turn,
                                            notify_on_complete: true,
                                            each,
                                            completed: false,
                                            dismissed: false,
                                            visible: false,
                                            origin: launch_origin.clone(),
                                            thread: launch_thread,
                                        });
                                    }
                                }
                                self.save(cx);
                            }
                            if action == "sessions.send" {
                                self.note_run_session(call.session, session, false);
                            }
                            Ok(if follow_up.is_some() {
                                json!({"accepted":true,"queued":true})
                            } else {
                                json!({"accepted":true})
                            })
                        }
                        Err(e) => Err(e),
                    }
                } else {
                    let mut flipped = Vec::new();
                    for m in &mut self.roster.monos {
                        for launch in &mut m.launches {
                            if launch.session_id == session {
                                if !launch.dismissed {
                                    flipped.push(m.id.clone());
                                }
                                launch.dismissed = true;
                            }
                        }
                    }
                    self.save(cx);
                    if action == "sessions.delete" && flag(&input, "removeWorktree", false) {
                        self.delete_removing_worktree(call, session, flipped, window, cx);
                        return;
                    }
                    if action == "sessions.archive" {
                        // Answers after the store write, with its real outcome.
                        self.archive_cloud(call, session, flipped, window, cx);
                        return;
                    }
                    if action == "sessions.delete"
                        && (flag(&input, "providerFiles", false)
                            || matches!(input["cloud"].as_str(), Some("stop" | "delete")))
                    {
                        self.delete_with_files(call, session, flipped, window, cx);
                        return;
                    }
                    if action == "sessions.stop" {
                        view.update(cx, |v, cx| v.stop_if_busy(cx));
                        // An API stop ends the agent's whole process tree, like the app API.
                        monocode_core::provider::retire_session(session);
                    } else {
                        let delete = action == "sessions.delete";
                        let owner = self.owner.clone();
                        let handle = window.window_handle();
                        let app: &mut App = cx;
                        app.defer(move |cx| {
                            let _ = handle.update(cx, |_, window, cx| {
                                let _ = owner.mono_remove(session, delete, window, cx);
                            });
                        });
                    }
                    Ok(json!({"accepted":true}))
                }
            }
            action if monocode_core::mono::move_api::is_move_action(action) => {
                // Moves are Mono-only (an Operator is refused at validation). The session is
                // checked against the project inside the shell, which owns the moves.
                let result = self.move_call(action, &input, &project, call.session, window, cx);
                self.finish_call(call, result, cx);
                return;
            }
            "sessions.pullEvidence" => {
                let session = match id(&input, "sessionId") {
                    Ok(id) => id,
                    Err(e) => {
                        self.finish_call(call, Err(e), cx);
                        return;
                    }
                };
                // The caller comes from the checked session capability, never from the input.
                let scope = cloud_api::EvidenceScope::Mono(self.today_caller(&call, &mono));
                self.call_work(
                    call,
                    target,
                    move |store| {
                        let value = CloudApi::shared(&store)?.pull_evidence(
                            &store,
                            &project,
                            session,
                            &input,
                            &scope,
                            now_ms(),
                        )?;
                        Ok((value, Effect::None))
                    },
                    cx,
                );
                return;
            }
            "cloud.list" | "cloud.status" | "cloud.create" | "cloud.stop" | "cloud.resume"
            | "cloud.delete" => {
                // The keys of the workspaces an archive is converting, copied now: the worker
                // runs off the UI thread and cannot read the shell.
                let busy = self.owner.cloud_busy_snapshot(cx).unwrap_or_default();
                // gh/sbx/ssh calls, and for create or resume minutes of waiting: always off
                // the UI thread.
                self.call_work(
                    call,
                    target,
                    move |store| {
                        let value =
                            crate::cloud_actions::run(&store, &action, &project, &input, &busy)?;
                        let effect = crate::cloud_actions::deleted(&action, &value)
                            .map_or(Effect::None, |(cloud, ids)| {
                                Effect::CloudDeleted(cloud, ids)
                            });
                        Ok((value, effect))
                    },
                    cx,
                );
                return;
            }
            "folders.list" => Ok(json!(
                self.owner
                    .mono_project_folders(&project, cx)
                    .unwrap_or_default()
            )),
            "folders.move" => {
                let session = match id(&input, "sessionId") {
                    Ok(id) => id,
                    Err(e) => {
                        self.finish_call(call, Err(e), cx);
                        return;
                    }
                };
                let allowed = self
                    .owner
                    .mono_ensure_session(session, cx)
                    .ok()
                    .flatten()
                    .is_some_and(|v| v.read(cx).summary.cwd == project);
                if !allowed {
                    self.finish_call(call, Err("Session is outside this project".into()), cx);
                    return;
                }
                let mut groups = self.owner.mono_groups(&project, cx).unwrap_or_default();
                if let Some(name) = input.get("newFolderName").and_then(Value::as_str) {
                    if let Some(folder) = groups.create_folder(&[session], mono::new_id()) {
                        groups.rename_folder(&folder, name);
                    }
                } else if let Some(folder) = input.get("folderId").and_then(Value::as_str) {
                    // A folder that holds sessions is a folder of this project only when one of
                    // them is this project's.
                    let hidden = groups
                        .folder(folder)
                        .is_some_and(|f| !f.session_ids.is_empty())
                        && !self
                            .owner
                            .mono_project_folders(&project, cx)
                            .unwrap_or_default()
                            .iter()
                            .any(|f| f.id == folder);
                    if groups.folder(folder).is_none() || hidden {
                        self.finish_call(call, Err("Folder not found".into()), cx);
                        return;
                    }
                    groups.add_to_folder(folder, session);
                } else {
                    groups.remove_sessions(&[session]);
                }
                // Apply to the shell now, on this thread, and save through the
                // shell's queue: a delete finishing while the save runs would
                // otherwise be overwritten by this snapshot.
                let saved = self
                    .owner
                    .mono_apply_groups(project.clone(), groups.clone(), cx)
                    .ok();
                cx.spawn(async move |this, cx| {
                    let result = match saved {
                        Some(saved) => saved
                            .recv()
                            .await
                            .unwrap_or_else(|_| Err("Could not confirm the folder save".into())),
                        None => Err("The app window is gone".into()),
                    };
                    let _ = this.update(cx, |this, cx| {
                        this.finish_call(call, result.map(|()| json!({"moved":true})), cx);
                        this.changed(cx);
                    });
                })
                .detach();
                return;
            }
            "artifacts.list" => Ok(json!(
                mono.documents
                    .iter()
                    .filter(|d| input
                        .get("kind")
                        .and_then(Value::as_str)
                        .is_none_or(|k| k == d.kind))
                    .skip(input.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize)
                    .take(
                        input
                            .get("limit")
                            .and_then(Value::as_u64)
                            .unwrap_or(50)
                            .min(200) as usize
                    )
                    .collect::<Vec<_>>()
            )),
            "artifacts.read" => input
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| mono.documents.iter().find(|d| d.id == id))
                .map(|d| json!(d))
                .ok_or("Document not found".into()),
            "monos.list" => Ok(mono::peers::list(&self.roster, &mono.id)),
            "monos.send" => {
                let result = self.peer_send(&mono, call.session, &input, cx);
                self.finish_call(call, result, cx);
                return;
            }
            "chat.card" => {
                let mut card = match mono::cards::parse(&input) {
                    Ok(c) => c,
                    Err(e) => {
                        self.finish_call(call, Err(e), cx);
                        return;
                    }
                };
                // A choice card is answered by whoever sees it, and its answer goes to the thread
                // the card sits in. The main session has no thread of its own, so the answer
                // would reach an agent that never asked.
                if card["type"] == "choices" && self.is_main_session(call.session) {
                    self.finish_call(
                        call,
                        Err(monocode_core::mono::channel_main::MAIN_CHOICE_CARD_REFUSED.into()),
                        cx,
                    );
                    return;
                }
                card["id"] = json!(mono::new_id());
                if card["type"] == "session" {
                    let session = card["sessionId"].as_i64().unwrap();
                    let view = self
                        .owner
                        .mono_ensure_session(session, cx)
                        .ok()
                        .flatten()
                        .filter(|v| mono.works_on(&v.read(cx).summary.cwd));
                    let Some(view) = view else {
                        self.finish_call(
                            call,
                            Err("Session is outside assigned projects".into()),
                            cx,
                        );
                        return;
                    };
                    card["title"] = json!(view.read(cx).summary.title);
                    card["state"] = json!(if view.read(cx).busy {
                        "Working"
                    } else {
                        "Saved"
                    });
                }
                if card["type"] == "pr" {
                    let cwd =
                        mono.projects.first().cloned().unwrap_or_else(|| {
                            std::env::var("HOME").unwrap_or_else(|_| ".".into())
                        });
                    self.call_work(
                        call,
                        target,
                        move |_| {
                            let metadata = mono::cards::pull_request(
                                &cwd,
                                card["repo"].as_str(),
                                card["number"].as_u64().unwrap(),
                            )?;
                            for key in
                                ["title", "state", "url", "isDraft", "additions", "deletions"]
                            {
                                card[key] = metadata[key].clone();
                            }
                            Ok((card.clone(), Effect::Card(card)))
                        },
                        cx,
                    );
                    return;
                }
                self.hold_card(call.session, &mono.id, card.clone(), cx);
                self.save(cx);
                Ok(card)
            }
            "artifacts.write" => {
                let kind = input
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("document");
                if kind == "html" {
                    Err("HTML artifacts are no longer supported. Write kind document, and show charts or visuals with visual_show in your reply.".into())
                } else if !["document", "markdown"].contains(&kind) {
                    Err("Use kind document".into())
                } else {
                    match text(&input, "title", 512)
                        .and_then(|title| Ok((title, text(&input, "body", 512 * 1024)?)))
                    {
                        Err(e) => Err(e),
                        Ok((title, body)) => {
                            let id = input
                                .get("id")
                                .and_then(Value::as_str)
                                .map(str::to_owned)
                                .unwrap_or_else(mono::new_id);
                            let now = now_ms();
                            let document = Document {
                                id: id.clone(),
                                kind: kind.into(),
                                title,
                                summary: input
                                    .get("summary")
                                    .and_then(Value::as_str)
                                    .unwrap_or_default()
                                    .chars()
                                    .take(4000)
                                    .collect(),
                                body,
                                created_at: mono
                                    .documents
                                    .iter()
                                    .find(|d| d.id == id)
                                    .map(|d| d.created_at)
                                    .unwrap_or(now),
                                updated_at: now,
                            };
                            if let Some(m) = self.roster.get_mut(&mono.id) {
                                if let Some(old) = m.documents.iter_mut().find(|d| d.id == id) {
                                    *old = document.clone();
                                } else {
                                    m.documents.push(document.clone());
                                }
                            }
                            self.documents.remove(&id);
                            self.html_documents.remove(&id);
                            self.hold_card(call.session,&mono.id,json!({"id":mono::new_id(),"type":"document","documentId":id,"title":document.title,"summary":document.summary}), cx);
                            self.save(cx);
                            Ok(json!(document))
                        }
                    }
                }
            }
            "soul.read" | "soul.update" | "checkpoint.read" | "checkpoint.write"
            | "playbook.read" | "usage.recent" | "memory.read" | "memory.search" | "memory.add"
            | "memory.replace" | "memory.remove" | "memory.review" | "habits.list"
            | "habits.add" | "habits.export" | "habits.import" | "habits.update" | "habits.run"
            | "habits.remove" | "notes.list" | "notes.read" | "notes.write" | "worktrees.list"
            | "worktrees.create" => {
                let caller = call.session;
                let request = call.request_id.clone();
                let projects = mono.projects.clone();
                // The sessions `usage.recent` counts: the Mono's chat (a Threads Mono's main
                // channel and threads) and the sessions it started.
                let mut chats: Vec<i64> = mono.session_id.into_iter().collect();
                if mono.chat_type == ChatType::Threads {
                    let mut threads: Vec<i64> = self
                        .thread_session_owners()
                        .into_iter()
                        .filter(|(_, owner)| *owner == mono.id)
                        .map(|(session, _)| session)
                        .chain(self.main_session(&mono.id))
                        .collect();
                    threads.sort_unstable();
                    threads.dedup();
                    chats.extend(threads);
                }
                let own_sessions: Vec<(i64, String, &'static str)> = chats
                    .into_iter()
                    .map(|id| (id, "Mono chat".to_owned(), "chat"))
                    .chain(
                        mono.launches
                            .iter()
                            .map(|l| (l.session_id, l.title.clone(), "started")),
                    )
                    .collect();
                self.call_work(call,target.clone(),move|store|{
                    let value=match action.as_str(){
                        "soul.read"=>json!(files::read(&root,&target,None,"SOUL.md")?),
                        "soul.update"=>{let body=input.get("text").and_then(Value::as_str).filter(|t|t.len()<=128*1024).ok_or("Provide text")?;let expected=text(&input,"expectedHash",128)?;json!({"hash":files::save(&root,&target,None,"SOUL.md",body,Some(&expected)).map_err(|e|if e==files::CONFLICT{"conflict: soul changed by another thread, read it again".to_string()}else{e})?})},
                        "checkpoint.read"=>json!(monocode_core::mono::checkpoint::read(&root,&target)?),
                        "playbook.read"=>json!(files::read(&root,&target,None,files::PLAYBOOK_FILE)?),
                        "usage.recent"=>{
                            use monocode_core::mono::playbook::{usage_json, USAGE_MAX_HOURS};
                            let hours = match input.get("hours") {
                                None | Some(Value::Null) => 24,
                                Some(v) => v.as_u64().filter(|h| (1..=USAGE_MAX_HOURS).contains(h)).ok_or("hours must be 1 to 168")?,
                            };
                            let since = now_ms().saturating_sub(hours * 3_600_000);
                            let db = locked(&store)?;
                            // A session that is gone or unreadable counts as nothing used.
                            let rows: Vec<_> = own_sessions.iter().map(|(id, title, role)| {
                                (*id, title.clone(), *role, db.session_tokens_since(*id, since).unwrap_or_default())
                            }).collect();
                            usage_json(hours, &rows)
                        },
                        "checkpoint.write"=>{let body=input.get("text").and_then(Value::as_str).ok_or("Provide text")?;json!({"hash":monocode_core::mono::checkpoint::write(&root,&target,body)?})},
                        "memory.read"|"memory.search"|"memory.add"|"memory.replace"|"memory.remove"|"memory.review"=>memory::call(&root,&target,&action,&input)?,
                        "habits.list"=>json!(habits::load(&root,&target)?),
                        "habits.add"=>{let schedule=habits::Schedule::from_cli(input.get("schedule").ok_or("Provide schedule")?)?;let h=Habit::new(text(&input,"name",480)?,text(&input,"instructions",32000)?,schedule,now_ms())?;habits::update(&root,&target,|all|{all.push(h.clone());Ok(())})?;json!(h)},
                        "habits.update"|"habits.run"|"habits.remove"=>{let id=text(&input,"id",128)?;habits::update(&root,&target,|all|{let index=all.iter().position(|h|h.id==id).ok_or("Habit not found")?;if action=="habits.remove"{all.remove(index);return Ok(json!({"removed":true}));}let h=&mut all[index];if action=="habits.run"{h.request_run()?;}else{if let Some(name)=input.get("name").and_then(Value::as_str){if name.trim().is_empty()||name.chars().count()>120{return Err("Invalid habit name".into());}h.name=name.trim().into();}
if let Some(instructions)=input.get("instructions").and_then(Value::as_str){if instructions.trim().is_empty()||instructions.len()>32000{return Err("Invalid habit instructions".into());}h.instructions=instructions.into();}
if let Some(schedule)=input.get("schedule"){h.reschedule(habits::Schedule::from_cli(schedule)?,now_ms())?;}
if let Some(enabled)=input.get("enabled").and_then(Value::as_bool){h.set_enabled(enabled,now_ms())?;}}Ok(json!(h))})?},
                        "habits.export"=>{let id=text(&input,"id",128)?;let h=habits::load(&root,&target)?.into_iter().find(|h|h.id==id).ok_or("Habit not found")?;json!({"yaml":monocode_core::mono::habit_yaml::export_habit(&h)})},
                        "habits.import"=>{let preview=monocode_core::mono::habit_yaml::preview_habit_import(&text(&input,"yaml",monocode_core::mono::workflows::yaml::MAX_FILE_BYTES)?)?;let h=monocode_core::mono::habit_yaml::import_habit(&preview,now_ms())?;habits::update(&root,&target,|all|{all.push(h.clone());Ok(())})?;json!({"habit":h,"note":"Saved disabled: the user must review and approve this habit in the Habits panel before it can be enabled or run.","warnings":preview.warnings})},
                        "notes.list"|"notes.read"|"notes.write"=>app::notes_action(&*locked(&store)?,caller,&request,&action,&input,&projects)?,
                        "worktrees.list"=>json!(monocode_core::git::snapshot(Path::new(&project))?.worktrees.iter().map(|w|json!({"path":w.path,"branch":w.branch,"head":w.head,"main":w.main})).collect::<Vec<_>>()),
                        "worktrees.create"=>{let branch=text(&input,"branch",240)?;let tree=monocode_core::git::create_project_worktree(Path::new(&project),&branch,input.get("base").and_then(Value::as_str),flag(&input,"existing",false))?;json!({"path":tree.path,"branch":tree.branch})},
                        _=>unreachable!(),
                    };Ok((value,Effect::None))
                },cx);
                return;
            }
            "app.update" => {
                let request = match monocode_core::app_update::remote::parse_request(&input) {
                    Ok(request) => request,
                    Err(error) => {
                        self.finish_call(call, Err(error), cx);
                        return;
                    }
                };
                let origin = crate::monos::UpdateOrigin::Mono {
                    id: mono.id.clone(),
                    name: mono.label(),
                    session: call.session,
                };
                // Run after this update: the shell reads the Monos entity being updated now.
                let owner = self.owner.clone();
                let handle = window.window_handle();
                cx.spawn(async move |this, cx| {
                    let task = handle
                        .update(cx, |_, _, cx| owner.remote_update(origin, request, cx))
                        .ok()
                        .and_then(|task| task.ok());
                    let reply = match task {
                        Some(task) => task.await,
                        None => Err("The app window is gone".to_owned()),
                    };
                    let (result, begin) = match reply {
                        Ok(reply) => (Ok(reply.value), reply.begin),
                        Err(error) => (Err(error), None),
                    };
                    // The caller hears back first; the install starts after.
                    let _ = this.update(cx, |this, cx| this.finish_call(call, result, cx));
                    if let Some(begin) = begin {
                        // Handed back when the shell cannot take it, so it can be abandoned.
                        let slot = std::rc::Rc::new(std::cell::RefCell::new(Some(begin)));
                        let taker = slot.clone();
                        let _ = handle.update(cx, |_, _, cx| {
                            if owner.is_alive() {
                                let begin = taker.borrow_mut().take();
                                if let Some(begin) = begin {
                                    let _ = owner.remote_update_begin(begin, cx);
                                }
                            }
                        });
                        let left = slot.borrow_mut().take();
                        if let Some(begin) = left {
                            let _ = this.update(cx, |this, cx| begin.abandon(&this.store, cx));
                        }
                    }
                })
                .detach();
                return;
            }
            projects if projects.starts_with("projects.") => {
                // Run after this update: the shell may read the Monos entity being updated now.
                let owner = self.owner.clone();
                let handle = window.window_handle();
                let name = mono.label();
                cx.spawn(async move |this, cx| {
                    let result = handle
                        .update(cx, |_, _, cx| {
                            owner.mono_projects_call(&name, &action, &input, cx)
                        })
                        .map_err(|_| "The app window is gone".to_owned())
                        .and_then(|result| result.map_err(|_| "The app window is gone".to_owned()))
                        .and_then(|result| result);
                    let _ = this.update(cx, |this, cx| this.finish_call(call, result, cx));
                })
                .detach();
                return;
            }
            terminals if terminals.starts_with("terminals.") => {
                // Run after this update: the shell may read the Monos entity being updated now.
                let owner = self.owner.clone();
                let handle = window.window_handle();
                let mono = mono.id.clone();
                cx.spawn(async move |this, cx| {
                    let result = handle
                        .update(cx, |_, window, cx| {
                            let result =
                                owner.mono_terminals_call(&mono, &project, &action, &input, cx);
                            let _ = owner.settle_mono_focus(window, cx);
                            result
                        })
                        .map_err(|_| "The app window is gone".to_owned())
                        .and_then(|result| result.map_err(|_| "The app window is gone".to_owned()))
                        .and_then(|result| result);
                    let _ = this.update(cx, |this, cx| this.finish_call(call, result, cx));
                })
                .detach();
                return;
            }
            "recall.search" => {
                // The scope comes from the roster, never from the input: this Mono's chat, habit
                // runs and launches, and the sessions of its projects that are not hidden.
                let request = match monocode_core::search::recall::request(&input, &mono.projects) {
                    Ok(request) => request,
                    Err(error) => {
                        self.finish_call(call, Err(error), cx);
                        return;
                    }
                };
                let mut own: std::collections::HashSet<i64> =
                    mono.habit_sessions.iter().copied().collect();
                own.extend(mono.session_id);
                own.extend(mono.launches.iter().map(|l| l.session_id));
                let mut hidden: std::collections::HashSet<i64> =
                    self.roster.hidden_sessions.iter().copied().collect();
                // A Threads Mono's threads and main channel are its own chat; another Mono's are
                // never searched.
                for (session, owner) in self.thread_session_owners() {
                    if owner == mono.id {
                        own.insert(session);
                    } else {
                        hidden.insert(session);
                    }
                }
                own.extend(self.main_session(&mono.id));
                let scope = monocode_core::search::recall::Scope {
                    projects: mono.projects.clone(),
                    own,
                    hidden,
                };
                self.call_work(
                    call,
                    target,
                    move |store| {
                        // A read-only reader, so a long search never holds the writer's lock.
                        let reader = locked(&store)?.search_reader()?;
                        let value = match reader {
                            Some(reader) => reader.recall_search(&request, &scope)?,
                            None => locked(&store)?.recall_search(&request, &scope)?,
                        };
                        Ok((value, Effect::None))
                    },
                    cx,
                );
                return;
            }
            board if board.starts_with("board.") => {
                // The caller comes from the checked session capability, never from the input.
                let caller = monocode_core::mono::board::Caller {
                    mono_id: mono.id.clone(),
                    in_run: self.running.contains_key(&call.session),
                };
                let name = action.clone();
                self.call_work(
                    call,
                    target,
                    move |store| {
                        let value = monocode_core::mono::board::handle(
                            &*locked(&store)?,
                            &caller,
                            &name,
                            &input,
                            now_ms(),
                        )?;
                        Ok((value, Effect::None))
                    },
                    cx,
                );
                return;
            }
            today if today.starts_with("today.") => {
                // The caller comes from the checked session capability, never from the input.
                let caller = self.today_caller(&call, &mono);
                let name = action.clone();
                self.call_work(
                    call,
                    target,
                    move |store| {
                        let value = monocode_core::today::actions::handle(
                            &*store,
                            &caller,
                            &name,
                            &input,
                            now_ms(),
                        )?;
                        Ok((value, Effect::None))
                    },
                    cx,
                );
                return;
            }
            workflow if workflow.starts_with("workflows.") => {
                // Probing the model catalog may start a CLI, and run/resumeRun/get check a
                // workflow's requirements (up to 12 s), so the whole handler runs off the UI
                // thread. run/stop/resumeRun then only write their request into the file.
                // The files are the global store; the Mono is only the caller, whose projects
                // bound what it may add, change and run.
                // The caller is the Mono that owns the capability: a roster miss must never fall
                // back to the user's unscoped host.
                let mut host =
                    self.workflow_store(cx)
                        .with_legacy_root(root)
                        .with_caller(MonoCaller {
                            id: mono.id.clone(),
                            projects: mono.projects.clone(),
                        });
                let name = action.clone();
                self.call_work(
                    call,
                    target,
                    move |_| {
                        let value = handle_value(&name, &input, &mut host)?;
                        Ok((value, Effect::None))
                    },
                    cx,
                );
                return;
            }
            _ => Err("Unknown action. Run app help to see supported actions".into()),
        };
        self.finish_call(call, result, cx);
    }
    /// `monos.send`: queues `message` in another Mono's chat as a peer's request. The target
    /// keeps its own projects; the hop and rate limits stop runaway exchanges.
    fn peer_send(
        &mut self,
        sender: &mono::Mono,
        session: i64,
        input: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Value, String> {
        let message = app::text(input, "message", mono::peers::MESSAGE_MAX)?;
        let wanted = app::text(input, "mono", 200)?;
        let notify = flag(input, "notifyOnReply", true);
        let target = mono::peers::resolve(&self.roster, &sender.id, &wanted)?.clone();
        // Only the Mono's own chat turn can be one that a peer message started; a habit run or
        // heartbeat starts a fresh exchange.
        let inflight = self
            .thread_of_session(session)
            .filter(|live| live.mono == sender.id)
            .and_then(|_| self.inflight.get(&session))
            .map(|m| m.id.as_str());
        let depth = mono::peers::current_depth(sender, inflight);
        let recent = self.peer_sends.entry(sender.id.clone()).or_default();
        let depth = mono::peers::admit(depth, recent, now_ms())?;
        let text = mono::peers::request_text(sender, &message, notify);
        // The reply comes back to the thread that sent the message (7). A main session that
        // expects no reply has no thread to give it, and none is made for it.
        let reply_thread = self.launch_thread_titled(
            &sender.id,
            session,
            &format!("Message to {}", target.label()),
            &message,
            notify,
            cx,
        );
        let message_id = self
            .enqueue_peer(
                &sender.id,
                &target.id,
                text,
                depth,
                notify,
                PeerRoute::New { reply_thread },
                cx,
            )
            .ok_or("That Mono is gone")?;
        Ok(json!({
            "sent": true,
            "to": {"id": target.id, "name": target.label()},
            "messageId": message_id,
            "notifyOnReply": notify,
            "depth": depth,
        }))
    }
    /// sessions.start. Every check runs before the session row exists. `input` is the call's
    /// input with the Mono's subsession defaults filled in; the receipt keys on `call.input`.
    fn start_call(
        &mut self,
        call: Call,
        input: &Value,
        mono: mono::Mono,
        project: String,
        source: Option<Entity<Conversation>>,
        cx: &mut Context<Self>,
    ) {
        let target = mono.id.clone();
        let placement = self
            .owner
            .app_placement(input, call.session, &project, cx)
            .map_err(|e| e.to_string())
            .and_then(|placement| placement);
        let prepared = placement.and_then(|placement| {
            self.prepare_start(
                &mono,
                project,
                source,
                input,
                StartContext {
                    request: call.request_id.clone(),
                    placement,
                    options: StartOptions::default(),
                },
                cx,
            )
        });
        match prepared {
            Ok(work) => self.call_work(call, target, work, cx),
            Err(error) => {
                if let Some(proposal) = call.input.get("proposalId").and_then(Value::as_str) {
                    self.chief_start_failed(proposal, &target, &error, cx);
                }
                self.finish_call(call, Err(error), cx)
            }
        }
    }
    /// Everything a start decides on the UI thread; the returned work creates the session row off
    /// it and ends in `Effect::Start`. Every check that can fail runs before the row exists.
    pub(super) fn prepare_start(
        &self,
        mono: &mono::Mono,
        project: String,
        source: Option<Entity<Conversation>>,
        input: &Value,
        context: StartContext,
        cx: &App,
    ) -> Result<StartWork, String> {
        let input = input.clone();
        let StartContext {
            request,
            placement,
            options,
        } = context;
        let prompt = app::prompt(&input)?;
        let mut cloud = cloud_api::target_from_input(&input)?;
        // A new session on a workspace that is being stopped would be cut off.
        if let Some(target) = &cloud {
            self.owner.refuse_new_session_on(target, cx).transpose()?;
        }
        let provider = input["harness"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| cloud.as_ref().map(|_| "claude".to_owned()))
            .or_else(|| source.as_ref().map(|v| v.read(cx).summary.provider.clone()))
            .unwrap_or_else(|| "codex".into());
        let kind = Kind::parse(&provider).ok_or("Unknown provider")?;
        let source_provider = source
            .as_ref()
            .map(|v| v.read(cx).summary.provider.clone())
            .unwrap_or_else(|| provider.clone());
        let mut settings = source
            .as_ref()
            .map(|v| v.read(cx).settings.clone())
            .unwrap_or_default();
        if source
            .as_ref()
            .is_none_or(|v| v.read(cx).summary.cwd != project)
        {
            settings.worktree_cwd = None;
        }
        if source_provider != provider {
            settings.account = crate::accounts::get(cx)
                .map(|center| center.read(cx).selected(kind, &project))
                .unwrap_or_default();
        }
        // An explicit account (a Mono's own request) wins over inheritance and the project's
        // choice. It is resolved against the same book the GUI uses and before the model
        // catalog below, so models are validated for the chosen account.
        if let Some(selector) = input.get("account").and_then(Value::as_str) {
            // A cloud session takes the account only for a NEW instance: the account belongs to
            // the instance (the API validation refuses an existing one first).
            if cloud
                .as_ref()
                .is_some_and(|target| target.instance != cloud_api::InstanceChoice::New)
            {
                return Err(mono::api::ACCOUNT_EXISTING_INSTANCE.into());
            }
            let center = crate::accounts::get(cx).ok_or("Provider accounts are unavailable")?;
            let center = center.read(cx);
            let id = monocode_core::accounts::resolve(&center.book, kind, selector)
                .map_err(|error| error.to_string())?;
            // A cloud instance gets the account's token or key, so the account must carry one
            // (the CLI login of a machine does not travel to a codespace).
            if let Some(target) = cloud.as_mut() {
                if !center.uses_claude_token(&id) {
                    return Err(CLOUD_ACCOUNT_NEEDS_TOKEN.into());
                }
                target.account = Some(id.clone());
            }
            // Models and effort are validated against this account's catalog below, for a
            // cloud session too.
            settings.account = center.profile(&id);
        }
        let launches = mono.launches.clone();
        let draft = flag(&input, "draft", false);
        // The parent must be a session this Mono (or its habit run) started.
        let parent = match input.get("parentSessionId") {
            None => None,
            Some(_) => match id(&input, "parentSessionId") {
                Ok(parent) if mono.launches.iter().any(|l| l.session_id == parent) => Some(parent),
                _ if options.lenient_parent => None,
                Ok(_) => {
                    return Err("parentSessionId must be a session this Mono started".into());
                }
                Err(_) => {
                    return Err("parentSessionId must be a session ID (a positive number)".into());
                }
            },
        };
        // A launch hidden from the sidebar is validated like any other but not filed.
        let groups = self.owner.mono_groups(&project, cx).unwrap_or_default();
        // Only a launch that must show whatever the setting says is saved as visible; filing in a
        // folder follows the setting too.
        let filed_in_folder = options.visible || mono.show_started_sessions_in_sidebar;
        let folder = folder_choice(&groups, &input)?.filter(|_| filed_in_folder);
        let visible = options.visible;
        let filed = folder.as_ref().map(|f| {
            let (id, name) = f.entry();
            (id.to_owned(), name.to_owned())
        });
        Ok(Box::new(move |store| {
            let path = Path::new(&project);
            let worktree = input.get("workspaceMode").and_then(Value::as_str) == Some("worktree");
            if worktree && monocode_core::git::unborn(path) {
                return Err("This project has no commits yet; make an initial commit before using workspaceMode worktree".into());
            }
            let mut settings = if options.catalog_checked {
                // The workflow runner has already judged the model and effort against its own
                // catalog (which may be unable to list them), so they are applied as given.
                let model = input.get("model").and_then(Value::as_str).map(|m| {
                    monocode_core::store::native_model(m, kind.id()).unwrap_or_else(|| m.into())
                });
                let known: Vec<_> = model.iter().map(|id| bare_model(id)).collect();
                let mut bare = input.clone();
                if let Some(fields) = bare.as_object_mut() {
                    fields.remove("effort");
                }
                let mut settings =
                    app::launch_settings(&bare, &source_provider, settings, kind, &known)?;
                if let Some(effort) = input.get("effort").and_then(Value::as_str) {
                    settings.effort = Some(effort.into());
                }
                settings
            } else {
                // The catalog may start a CLI, so it is read here, off the UI thread.
                let models = if input.get("model").is_some()
                    || input.get("modelSettings").is_some()
                    || input.get("effort").is_some()
                {
                    monocode_core::catalog::models_for(kind, &settings.account)?
                } else {
                    monocode_core::catalog::cached_models_for(kind, &settings.account)
                        .unwrap_or_default()
                };
                app::launch_settings(&input, &source_provider, settings, kind, &models)?
            };
            settings.revision = 0;
            let title = app::optional_text(&input, "title", 160)?
                .unwrap_or_else(|| prompt.chars().take(160).collect());
            // Every check that needs the store runs before a codespace is created.
            let mut parent = parent;
            {
                let db = locked(&store)?;
                if let Some(candidate) = parent {
                    let key = monocode_core::files::path_key(&project);
                    let known = db.sessions()?.iter().any(|s| {
                        s.id == candidate && monocode_core::files::path_key(&s.cwd) == key
                    });
                    let child = is_child_launch(&db.started_links()?, &launches, candidate);
                    if !known || child {
                        if !options.lenient_parent {
                            return Err(if !known {
                                "Session was not found in this project"
                            } else {
                                "parentSessionId cannot be a session started under another one; a child of a child is not allowed"
                            }.into());
                        }
                        parent = None;
                    }
                }
            }
            let startup = match cloud {
                Some(target) => {
                    Some(CloudApi::shared(&store)?.begin_start(&project, target, &provider)?)
                }
                None => None,
            };
            let note = |e: String| crate::cloud_actions::failure_note(startup.as_ref(), e);
            let mut db = locked(&store).map_err(note)?;
            let mut summary = match &startup {
                Some(start) => start.session().clone(),
                None => db.create(&provider, &project).map_err(note)?,
            };
            let mut made = None;
            let built = (|| {
                // A cloud session has no local checkout to prepare.
                if startup.is_none() {
                    monocode_core::app_access::launch_checkout(
                        &input,
                        &project,
                        summary.id,
                        &mut settings,
                    )?;
                }
                if worktree {
                    made = settings.worktree_cwd.as_ref().map(std::path::PathBuf::from);
                }
                summary.title = title;
                db.title(summary.id, &summary.title)?;
                db.configure_agent(summary.id, &provider, &settings)?;
                db.prepare_app_prompt(summary.id, &request, &prompt)?;
                summary.has_messages = true;
                if let Some(parent) = parent {
                    db.save_started_link(summary.id, parent)?;
                }
                Ok::<_, String>(())
            })();
            if let Err(e) = built {
                // Nothing else refers to the row or its worktree yet (a sandbox row is kept:
                // it is the only handle on the sandbox, see `discard_failed_start`).
                crate::cloud_actions::discard_failed_start(
                    &mut db,
                    startup.as_ref(),
                    summary.id,
                    &e,
                );
                let e = match made.map(|tree| {
                    monocode_core::worktree_management::discard_new(&tree).map_err(|c| (tree, c))
                }) {
                    Some(Err((tree, cause))) => format!(
                        "{e} (the new worktree {} was left on disk: {cause})",
                        tree.display()
                    ),
                    _ => e,
                };
                return Err(note(e));
            }
            let mut result = json!({"sessionId":summary.id,"accepted":true,"project":project});
            if let Some(start) = &startup {
                crate::cloud_actions::describe_start(&mut result, start);
            }
            if let Some((id, name)) = filed {
                result["folderId"] = json!(id);
                result["folderName"] = json!(name);
            }
            Ok((
                result,
                Effect::Start(Box::new(Started {
                    summary,
                    settings,
                    draft,
                    placement,
                    parent,
                    folder,
                    visible,
                })),
            ))
        }))
    }
    /// The Mono chat that gets a habit run's reports (0 before it has a chat),
    /// or `None` when the caller is not a habit run.
    fn run_chat(&self, caller: i64, mono: &str) -> Option<i64> {
        self.running.contains_key(&caller).then(|| {
            self.roster
                .get(mono)
                .and_then(|m| m.session_id)
                .unwrap_or(0)
        })
    }
    /// Remembers a session a habit run started or sent a follow-up to, for its post.
    /// `created` marks the ones the run started itself: only those are stopped with
    /// the run, and only those count as "kept running" when it is stopped.
    pub fn note_run_session(&mut self, caller: i64, session: i64, created: bool) {
        if let Some(run) = self.running.get_mut(&caller) {
            if !run.sessions.contains(&session) {
                run.sessions.push(session);
            }
            if created && !run.created.contains(&session) {
                run.created.push(session);
            }
        }
    }
    fn apply_groups(&mut self, project: String, groups: Groups, cx: &mut Context<Self>) {
        // A failed save shows in the shell's error line; nobody waits for it here.
        let _ = self.owner.mono_apply_groups(project, groups, cx);
    }
    /// Files a launch where the request chose.
    pub fn file_launch(
        &mut self,
        mono: &str,
        project: &str,
        session: i64,
        folder: Folder,
        cx: &mut Context<Self>,
    ) {
        let color = self.roster.get(mono).and_then(|m| folder_color(m.color));
        let mut groups = self.owner.mono_groups(project, cx).unwrap_or_default();
        match folder {
            Folder::Existing { id, .. } if groups.folder(&id).is_some() => {
                groups.add_to_folder(&id, session)
            }
            // A new folder, or an existing one a delete removed since the start
            // began: make it again under the same id and name.
            Folder::Existing { id, name } | Folder::New { id, name } => {
                if let Some(folder) = groups.create_folder(&[session], id) {
                    groups.rename_folder(&folder, &name);
                    groups.set_color(&folder, color);
                }
            }
        }
        self.apply_groups(project.to_owned(), groups, cx);
    }
    pub(super) fn group_launch(&mut self, id: &str, session: i64, cx: &mut Context<Self>) {
        let Some(mono) = self
            .roster
            .get(id)
            .filter(|m| m.show_started_sessions_in_sidebar && m.use_sidebar_folders)
            .cloned()
        else {
            return;
        };
        let Some(launch) = mono.launches.iter().find(|l| l.session_id == session) else {
            return;
        };
        let project = launch.cwd.clone();
        let mut groups = self.owner.mono_groups(&project, cx).unwrap_or_default();
        let folder = groups
            .folders
            .iter()
            .find(|f| f.name == mono.label())
            .map(|f| f.id.clone())
            .or_else(|| groups.create_folder(&[session], mono::new_id()));
        if let Some(folder) = folder {
            groups.rename_folder(&folder, &mono.label());
            groups.set_color(&folder, folder_color(mono.color));
            groups.add_to_folder(&folder, session);
        }
        self.apply_groups(project, groups, cx);
    }
    /// The provider a Mono runs on: its open chat, else the habit run calling for it, else
    /// what its saved conversation says, so a Mono whose chat is not loaded (a habit or
    /// heartbeat run) is not taken for a Codex one.
    pub fn own_provider_of(&self, mono: &str, caller: Option<i64>, cx: &App) -> String {
        self.known_provider_of(mono, caller, cx)
            .unwrap_or_else(|| "codex".into())
    }
    /// `own_provider_of` without the Codex fallback: `None` when neither a chat nor the saved
    /// conversation says what the Mono runs on.
    pub(super) fn known_provider_of(
        &self,
        mono: &str,
        caller: Option<i64>,
        cx: &App,
    ) -> Option<String> {
        self.single_chat(mono)
            .or_else(|| caller.and_then(|c| self.running.get(&c)).map(|r| &r.view))
            .map(|v| v.read(cx).summary.provider.clone())
            .or_else(|| Some(self.threads_choice(mono)?.0.id().to_owned()))
            .or_else(|| {
                let session = self.roster.get(mono)?.session_id?;
                locked(&self.store)
                    .ok()?
                    .mono_session(session)
                    .ok()
                    .flatten()
                    .map(|s| s.provider)
            })
    }
    /// What the open sessions say about their usage limit now. The limit is set in memory when
    /// a turn ends and saved in the background, so a report must not read the saved copy of a
    /// session that is open. A session never opened has only the saved one.
    pub fn live_limits(&self, ids: &[i64], cx: &App) -> HashMap<i64, Option<LimitFacts>> {
        if !self.owner.is_alive() {
            return HashMap::new();
        }
        ids.iter()
            .filter_map(|&id| {
                let view = self.owner.mono_session_entity(id, cx)?;
                let view = view.read(cx);
                let facts = view.settings.usage_limit.clone().map(|limit| LimitFacts {
                    provider: view.summary.provider.clone(),
                    account: view.settings.account.id.clone(),
                    limit,
                });
                Some((id, facts))
            })
            .collect()
    }
    /// The goal of each open session, as it stands in memory (it is saved in the background, so
    /// a report must not read the saved copy of a session that is open).
    pub(super) fn live_goals(
        &self,
        ids: &[i64],
        cx: &App,
    ) -> HashMap<i64, Option<monocode_core::goal::Goal>> {
        if !self.owner.is_alive() {
            return HashMap::new();
        }
        ids.iter()
            .filter_map(|&id| {
                let view = self.owner.mono_session_entity(id, cx)?;
                Some((id, view.read(cx).settings.goal.clone()))
            })
            .collect()
    }
    /// How many completion reports of the thread whose session is `session` are being composed.
    pub fn completion_work_of(&self, session: i64) -> usize {
        self.completion_work
            .iter()
            .filter(|(owner, _)| *owner == session)
            .count()
    }
    pub fn check_completions(&mut self, cx: &mut Context<Self>) {
        self.chief_sync_follow_ups(cx);
        let views = self.owner.mono_session_views(cx).unwrap_or_default();
        let mut ready = Vec::new();
        for mono in &self.roster.monos {
            let source_busy = |source: i64| {
                self.chats
                    .values()
                    .chain(self.running.values().map(|r| &r.view))
                    .any(|v| v.read(cx).summary.id == source && v.read(cx).busy)
            };
            let stopped = |id: i64| {
                views
                    .iter()
                    .find(|v| v.id == id)
                    .is_none_or(|v| !v.busy && v.has_messages)
            };
            // A command still in the session's queue holds the report: the roster says so (the
            // proposal is `QueuedInSession`), whether or not the session's view is loaded.
            let held = |launch: &Launch| {
                launch.origin.as_ref().is_some_and(|origin| {
                    origin.follow_up_id.is_some()
                        && self.all_proposals().any(|p| {
                            p.id == origin.proposal_id
                                && p.state == mono::chief::ProposalState::QueuedInSession
                        })
                })
            };
            for (batch, sessions) in ready_batches(&mono.launches, source_busy, stopped, held) {
                // Per thread: the session that started the work (the high bits of its turn) and
                // the thread it reports to.
                let launch = mono
                    .launches
                    .iter()
                    .find(|l| sessions.iter().any(|(id, _)| *id == l.session_id));
                let owner = launch.map_or(0, |l| (l.origin_turn >> 32) as i64);
                let thread = launch.and_then(|l| l.thread.clone());
                if !self.completion_work.contains(&(owner, batch)) {
                    let from_chief: Vec<i64> = mono
                        .launches
                        .iter()
                        .filter(|l| {
                            l.origin.is_some() && sessions.iter().any(|(id, _)| *id == l.session_id)
                        })
                        .map(|l| l.session_id)
                        .collect();
                    ready.push((mono.id.clone(), owner, thread, batch, sessions, from_chief));
                }
            }
        }
        for (id, owner, thread, batch, sessions, from_chief) in ready {
            self.completion_work.insert((owner, batch));
            let store = self.store.clone();
            let book = crate::accounts::get(cx).map(|center| center.read(cx).book.clone());
            let ids = sessions.iter().map(|(id, _)| *id).collect::<Vec<_>>();
            let live = self.live_limits(&ids, cx);
            let live_goals = self.live_goals(&ids, cx);
            let work = cx.background_executor().spawn(async move {
                let results = completion_results(&store, sessions, book.as_ref(), live);
                with_goals(&store, results, live_goals)
            });
            cx.spawn(async move |this, cx| {
                let results = work.await;
                let _ = this.update(cx, |this, cx| {
                    this.completion_work.remove(&(owner, batch));
                    if let Some(mono) = this.roster.get_mut(&id) {
                        finish_batch(&mut mono.launches, batch);
                    }
                    // Work a habit or heartbeat run started reports to the thread of that run,
                    // also while the run is still going, never to a new root of its own.
                    let thread = thread.or_else(|| {
                        this.running
                            .get(&owner)
                            .is_some_and(|r| r.mono == id)
                            .then(|| this.run_home(owner, cx))
                            .flatten()
                            .or_else(|| {
                                this.threads
                                    .run_threads
                                    .get(&owner)
                                    .map(|(_, thread)| thread.clone())
                            })
                    });
                    // The thread that started the work: a Single Mono's permanent thread, a
                    // Threads Mono's launching thread, else a new root thread (7). A habit
                    // run's sessions report there too.
                    this.enqueue_event(
                        &id,
                        RouteEvent::Completion { thread },
                        mono::new_id(),
                        completion_message_for(batch, &results, &from_chief),
                        Vec::new(),
                        true,
                        cx,
                    );
                    this.ensure_chat(&id, cx);
                });
            })
            .detach();
        }
    }
}

/// Leads each report with its session's goal once the goal has an answer: met, not met (with the
/// reason: turn limit, stopped by the user, failed) or unconfirmed. `live` holds the open
/// sessions, which win over the saved copy.
pub fn with_goals(
    store: &Database,
    mut results: Vec<(i64, String, String)>,
    mut live: HashMap<i64, Option<monocode_core::goal::Goal>>,
) -> Vec<(i64, String, String)> {
    for (id, _, prose) in &mut results {
        let goal = match live.remove(id) {
            Some(goal) => goal,
            None => locked(store)
                .ok()
                .and_then(|db| db.agent_settings(*id).ok().flatten())
                .and_then(|settings| settings.goal),
        };
        if let Some(goal) = goal.filter(|g| !g.active()) {
            *prose = format!("{}\n{prose}", goal.report_line());
        }
    }
    results
}

/// A session's usage limit and the account it was on.
pub struct LimitFacts {
    pub provider: String,
    pub account: String,
    pub limit: monocode_core::usage::Limit,
}
/// What each stopped session reports: its last prose, led by a usage-limit note naming the
/// account when it stopped on one. A limit is cleared when a new turn starts, so a set one
/// belongs to the latest turn. `live` holds the open sessions, which win over the saved copy.
pub fn completion_results(
    store: &Database,
    sessions: Vec<(i64, String)>,
    book: Option<&monocode_core::accounts::Book>,
    mut live: HashMap<i64, Option<LimitFacts>>,
) -> Vec<(i64, String, String)> {
    sessions
        .into_iter()
        .map(|(id, title)| {
            let db = locked(store);
            let mut prose = db
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|db| db.load(id))
                .map(|t| monocode_core::response::prose(&t.rows))
                .unwrap_or_else(|_| "Session was removed".into());
            let facts = match live.remove(&id) {
                Some(facts) => facts,
                None => db.as_ref().ok().and_then(|db| stored_limit(db, id)),
            };
            if let Some(facts) = facts {
                let note = usage_limit_note(
                    &facts.provider,
                    &account_label(book, &facts.provider, &facts.account),
                    &facts.limit,
                    monocode_core::usage::now_ms(),
                );
                prose = format!("{note}\n{prose}");
            }
            (id, title, prose)
        })
        .collect()
}
/// The label of a session's account; never its id's credentials, and "unknown" when it is gone.
fn account_label(
    book: Option<&monocode_core::accounts::Book>,
    provider: &str,
    account: &str,
) -> String {
    book.and_then(|book| {
        book.list(Kind::from_id(provider))
            .into_iter()
            .find(|a| a.id == account)
    })
    .map(|a| a.label)
    .unwrap_or_else(|| "unknown".into())
}
/// The saved limit of a session that is not open.
fn stored_limit(db: &monocode_core::store::Store, id: i64) -> Option<LimitFacts> {
    let session = db.mono_session(id).ok().flatten()?;
    let settings = db.agent_settings(id).ok().flatten()?;
    Some(LimitFacts {
        provider: session.provider,
        account: settings.account.id,
        limit: settings.usage_limit?,
    })
}

/// The project a launch is recorded and filed under: a cloud session belongs to the local project
/// it twins (its cwd is a remote key no sidebar shows), every other session to its own cwd.
pub(super) fn launch_project(store: &Database, id: i64, cwd: &str) -> String {
    locked(store)
        .ok()
        .and_then(|store| store.remote_session(id).ok().flatten())
        .and_then(|remote| remote.project.local_project)
        .unwrap_or_else(|| cwd.to_owned())
}

/// Why a start that carries a `proposalId` may not also carry a `goal`.
fn autonomy_goal_refused() -> String {
    "A start with a proposalId runs exactly the prompt the owner approved: put the goal in that prompt instead".into()
}
