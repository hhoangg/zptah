//! Mono workspaces: one runtime per identity, shared by the rail, title tabs,
//! overview, settings and floating windows.
pub mod ask_sweep;
pub use zptah_base::avatar;
pub mod browser_approval;
pub mod browser_ardia;
pub mod browser_sites;
pub mod browser_ui;
pub mod cards;
mod changes;
pub mod channel;
mod checkpoint_flow;
pub mod chief;
pub mod chief_commands;
pub mod chief_desktops_ui;
pub mod chief_history;
mod chief_main;
mod dock_feed;
mod dock_menu;
pub use chief_commands::ChiefProposalsChanged;
pub use chief_main::ShowChiefSettings;
pub use dock_menu::{ShowDockSettings, bring_app_forward};
pub mod chief_settings;
pub mod chief_ui;
pub use chief_ui::CHIEF_ID;
pub use floating::{DockOpen, DockPlacement, Floating, Placement, placeholder_surface};
mod chief_web;
mod dashboard;
pub mod emoji_ui;
mod files;
mod filters;
pub mod floating;
pub mod habit_share;
pub mod habit_stop;
pub mod host;
pub mod hotkeys;
#[allow(unused_imports)]
pub(crate) use zptah_widgets::{color_picker, html};
pub mod clone_dialog;
pub mod main_channel;
mod memory_ui;
mod mobile;
mod mobile_browser;
mod needs_input;
mod notifications;
mod overview;
mod panel_stack;
pub mod panels;
pub mod peer_exec;
pub mod peer_hub;
pub mod peer_machines;
pub mod peer_overview;
pub mod peer_primary;
mod peer_queue;
pub mod reset;
pub mod scheduler;
mod search;
pub use search::SearchOpen;
mod channel_chat;
pub mod channel_ui;
pub mod settings_pages;
pub mod shell_access;
#[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
mod status;
pub mod thread_page;
pub mod threads;
pub mod today_bridge;
#[cfg(test)]
mod transcript_card_tests;
mod work;
mod workflow_link;
pub mod workflows_ui;
use crate::{
    conversation::{Conversation, MonoSubmitted, SessionChanged},
    input::{self, Input},
    popover::{Anchor, AnchorSlot, Menu, MenuEvent, menu_popover, popover},
    runtime::{Database, locked},
    theme::*,
};
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, Focusable, MouseButton, Role, SharedString,
    Subscription, WeakEntity, Window, div, prelude::*, px, rgb,
};
use monocode_core::{
    agent::{AccessMode, Settings},
    mono::{
        self, ChatType, Message, Mono, Roster,
        files::AgentFiles,
        habits::{self, Habit},
        threads::RouteEvent,
    },
    provider::Kind,
    store::Session,
};
use panels::{OpenPicker, OverviewTab, Route, SettingsSection};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    time::Duration,
};
pub struct Changed;
pub struct TabOpened(pub String);
/// The user asked, in a Mono's chat, for a new session that carries a summary of it. The shell
/// creates the session (the same path as a response's Handoff).
pub struct TransferRequested(pub zptah_base::response_actions::Transfer);
pub struct ShowDetails(pub String);
/// A workflow run page asked to open a session the run used (its id).
pub struct OpenWorkflowSession(pub i64);
/// A folder of a workflow run (its worktree) the user asked to open in a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenWorkflowTerminal(pub String);
/// "Ask Mono to build a workflow" picked a Mono (its id): open it and start the sentence.
pub struct AskMonoForWorkflow(pub String);
/// The event inspector's Connect link: open Settings > Integrations.
pub struct OpenInboxSettings;
/// The event inspector is shown and does not know yet which sources are connected: the shell
/// starts the Inbox, whose connections and items it then pushes in.
pub struct NeedEventSources;
/// The Mono's emoji settings asked for the shared library: Settings > Monos > Emoji.
pub struct ShowEmojiLibrary;
/// A link asked for Settings > Monos (the "Chat type for new Monos" choice).
pub struct ShowMonosSettings;
/// The Browser tab saved a new path for npx (empty is automatic): the shell keeps it in the
/// preferences.
pub struct NodePathChanged(pub String);
/// The tray item "Show/Hide Agent Dock" asked for the dock preference to become this value; the
/// shell stores it and tells Settings.
pub struct AgentDockToggled(pub bool);
/// The Agent Dock was dragged along its edge: the shell stores the offset (0..=1) for that
/// display (found again by uuid or bounds).
pub struct AgentDockMoved {
    pub display: crate::agent_dock::displays::DisplayKey,
    pub offset: f32,
}
/// A Mono's chat has opened, so a paired phone can follow it.
pub struct ChatOpened;
pub use host::{CLOUD_ACCOUNT_NEEDS_TOKEN, WorkflowReport, workflow_account_check};
pub use notifications::{
    NotificationChanged, NotificationFinished, NotificationPosted, NotificationWaiting,
};
pub use shell_access::{
    ArchiveFailure, FilesOutcome, MonoSession, PendingUpdate, ShellAccess, ShellHandle,
    UpdateBegin, UpdateOrigin, UpdateReply,
};
pub use workflows_ui::WorkflowsPage;
use workflows_ui::{Scope, WfRoute};
#[derive(Clone, PartialEq)]
pub struct OverviewChrome {
    active: Option<String>,
    tab: OverviewTab,
    routed: bool,
    counts: (usize, usize, usize, usize),
}
pub struct RunningHabit {
    pub mono: String,
    pub habit: String,
    /// The habit's name, or "Heartbeat": the report thread is named by it (7).
    pub name: String,
    /// The habit's schedule as the run info says it.
    pub schedule: Option<String>,
    pub view: Entity<Conversation>,
    pub started: u64,
    pub launched: u64,
    pub failure: Option<String>,
    pub waiting_since: Option<u64>,
    pub cards: Vec<serde_json::Value>,
    /// Sessions the run started or asked to report; the run does not wait for them.
    pub sessions: Vec<i64>,
    /// The ones among them the run created, as opposed to ones it only wrote to.
    pub created: Vec<i64>,
    /// The user's stop request; it belongs to this run alone.
    pub stop: Option<habit_stop::StopMode>,
}
/// What the registered Mono shortcuts were built from.
#[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
struct HotkeyState {
    monos: bool,
    pref: Option<Option<String>>,
    ids: Vec<String>,
}
/// How a message between Monos is routed (7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PeerRoute {
    /// A new message: the sender's thread is where its reply goes back to.
    New { reply_thread: Option<String> },
    /// The reply to a message, going to the thread of the one that sent it.
    Reply { thread: Option<String> },
}
/// The accessibility label of a Mono's sidebar row. A Single Mono's is what it always was; the
/// failed and limit wording is only for a Threads Mono, whose thread states are more than one.
pub(crate) fn rail_label(
    label: &str,
    state: &str,
    unread: usize,
    attention: &str,
    threads_mono: bool,
) -> String {
    if threads_mono && (attention == "limit" || attention == "failed") {
        format!("{label}, {state}, {attention}")
    } else if unread == 0 {
        format!("{label}, {state}")
    } else {
        format!(
            "{label}, {state}, {unread} new {}",
            if unread == 1 { "reply" } else { "replies" }
        )
    }
}

/// What the phone is told when it sends to a Threads Mono (15).
pub const OPEN_ON_DESKTOP: &str = "Open this Mono on the desktop";
pub struct Monos {
    #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
    status: Option<status::Status>,
    #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
    hotkey_registrations: Vec<crate::global_hotkey::Registration>,
    #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
    hotkey_state: Option<HotkeyState>,
    #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
    hotkey_task: Option<gpui::Task<()>>,
    /// Why the Mono shortcuts could not be registered, for Keybindings.
    pub hotkey_error: Option<String>,
    pub parent_window: Option<gpui::AnyWindowHandle>,
    pub owner: ShellHandle,
    pub store: Database,
    pub root: PathBuf,
    pub prefs: crate::prefs::Preferences,
    pub roster: Roster,
    pub active: Option<String>,
    /// The loaded thread views by session id. A Single Mono's is its permanent thread's; a Threads
    /// Mono's are loaded on demand (spec 5.2, 14.6). `single_chat` and `open_chat` find a Mono's.
    pub chats: HashMap<i64, Entity<Conversation>>,
    /// The per-thread state: live map, status and unread, counts and the writes they queue.
    pub threads: threads::ThreadState,
    bridge: Option<mono::bridge::Server>,
    observations: Vec<Subscription>,
    _bridge_task: Option<gpui::Task<()>>,
    _clock: Option<gpui::Task<()>>,
    writes: Option<gpui::Task<()>>,
    /// Chats being loaded: a Single Mono's id, or a thread's id.
    pub loading_chats: HashSet<String>,
    /// The Chief's hidden chat, once it exists and is open.
    pub chief_chat: Option<Entity<Conversation>>,
    chief_loading: bool,
    /// Whether Claude Code was found, from a probe off the UI thread; `None` until it ran,
    /// and then taken as found.
    claude_installed: Option<bool>,
    claude_probing: bool,
    accounts_observed: bool,
    /// Why the Chief's chat is not running (a harness it cannot use, a lost conversation).
    pub chief_status: Option<String>,
    /// A send of the owner's text the Chief did not take (busy, not ready, text only): shown
    /// in the header until the next send goes through. Not a harness problem.
    pub chief_notice: Option<String>,
    /// A hand-off of the proposals to the chats is already queued.
    chief_sync_pending: bool,
    /// Whether the open Monos' chats were last configured with the Chief's rules.
    chief_rules_applied: bool,
    /// What the last click on a card was refused with, by proposal id.
    pub chief_card_errors: HashMap<String, String>,
    /// The inline editors of cards being edited, by proposal id.
    chief_editors: HashMap<String, Entity<Input>>,
    /// The proposals whose delivery notice was already posted (each is posted once).
    chief_notified: HashSet<String>,
    /// Start proposals whose bound `sessions.start` passed the check and is still running, so a
    /// second start with the same proposal cannot slip in before the first one records it.
    chief_starting: HashSet<String>,
    work: work::Cache,
    pub error: Option<String>,
    /// The roster could not be loaded, so `roster` is empty by default, not by choice.
    pub roster_failed: bool,
    pub reset: Option<reset::ResetDialog>,
    pub clone_dialog: Option<clone_dialog::CloneDialog>,
    /// Monos a paired phone is resetting; there is no dialog to mark them busy.
    pub phone_resets: HashSet<String>,
    pub cleanup: reset::CleanupRunner,
    /// The one emoji library every Mono picks packs from.
    pub emoji_store: Entity<crate::emoji_library::EmojiStore>,
    /// Whether each emoji file exists, shared by every picture list built for phones and the
    /// web; cleared whenever the library changes.
    emoji_exists: crate::transcript::emoji::ExistsCache,
    pub emoji_ui: emoji_ui::EmojiUi,
    pub browser_ui: browser_ui::BrowserUi,
    notice_region: AnchorSlot,
    pub details: Entity<overview::Overview>,
    original_chrome: bool,
    pub overview_tab: OverviewTab,
    pub overview_previous: OverviewTab,
    /// When the Overview tab last appeared for a Mono, so its graph draws in.
    dashboard_shown: Option<(String, std::time::Instant)>,
    /// Each Mono's contributions as last loaded, and those loading now.
    contributions: HashMap<String, dashboard::Loaded>,
    contributions_loading: HashSet<String>,
    pub overview_reveal: Option<crate::project_tabs::TabReveal<OverviewTab>>,
    pub route: Option<Route>,
    /// The Threads surface: its channels, thread page, drafts and pins.
    pub thread_ui: channel_ui::ThreadUi,
    pub settings: Option<SettingsSection>,
    settings_focus: gpui::FocusHandle,
    pub fields: HashMap<String, Entity<Input>>,
    memory_edit: Option<String>,
    pub memory_adding: bool,
    memory_pending: HashSet<String>,
    field_blurs: HashSet<gpui::EntityId>,
    file_versions: HashMap<String, (String, String)>,
    saving_files: HashSet<String>,
    file_load_revision: u64,
    files: Option<AgentFiles>,
    pub habits: Vec<Habit>,
    habit_ui: scheduler::HabitUi,
    pub habit_share: habit_share::HabitShare,
    pub picker: Option<OpenPicker>,
    settings_anchor: AnchorSlot,
    model_anchor: AnchorSlot,
    subsession_model_anchor: AnchorSlot,
    subsession_effort_anchor: AnchorSlot,
    subsession_account_anchor: AnchorSlot,
    mono_account_anchor: AnchorSlot,
    projects_anchor: AnchorSlot,
    access_anchor: AnchorSlot,
    pub menu: Option<(String, Entity<Menu>, Vec<Subscription>)>,
    menu_anchor: Anchor,
    pub documents: HashMap<String, Entity<crate::transcript::TranscriptView>>,
    pub html_documents: HashMap<String, Entity<html::Html>>,
    /// Set while an app-level modal sits above the Mono page: a native web
    /// view would draw over it, so HTML documents stay hidden.
    suppress_html: bool,
    /// Watches the accounts while Mono settings are open: the modal lists
    /// accounts and models the cached view does not otherwise observe.
    accounts_watch: Option<Subscription>,
    /// Times the view rendered, to tell a cached reuse from a redraw.
    #[cfg(any(test, feature = "test-support"))]
    pub renders: usize,
    /// The wall-clock minute of the last tick that woke the view, so on-screen
    /// times still move on while nothing else changes.
    last_tick_minute: u64,
    /// What the view shows from other entities as of the last tick.
    last_fingerprint: u64,
    /// Native visuals the Mono published in its chat, opened as documents.
    visual_documents: HashMap<String, Entity<crate::visuals::VisualView>>,
    project_changes: changes::ProjectChanges,
    review: Option<Entity<crate::review::ReviewPane>>,
    activity: Option<(String, Entity<crate::transcript::TranscriptView>)>,
    activity_turn: Option<usize>,
    pub rail_ids: Vec<String>,
    /// The "Hidden" group under the sidebar rail is expanded.
    hidden_open: bool,
    pub running: HashMap<i64, RunningHabit>,
    pub active_run: Option<i64>,
    /// Completion reports being composed, per thread: the session of the thread that started the
    /// work (the caller bits of `origin_turn`) and the batch.
    completion_work: HashSet<(i64, host::Batch)>,
    /// The questions and prompts of launched sessions the Mono was told of, and when each began.
    input_watch: mono::needs_input::Tracker,
    /// The open background dialog, centred in the window it opened in.
    background: Option<(
        Entity<crate::project_settings::BackgroundDialog>,
        Subscription,
        gpui::Point<gpui::Pixels>,
    )>,
    backgrounds: HashMap<String, Entity<crate::project_background::ProjectBackground>>,
    drag: Option<(String, gpui::Point<gpui::Pixels>, Option<String>)>,
    pub rail_bounds: HashMap<String, AnchorSlot>,
    skip_click: bool,
    pub floating: Vec<gpui::AnyWindowHandle>,
    scheduling: bool,
    pub persisted_messages: HashSet<String>,
    pub failed_reports: HashSet<String>,
    /// The Agent Dock controller, alive only while the dock is on.
    pub dock: Option<Entity<crate::agent_dock::AgentDock>>,
    /// What the user has seen of each failed Mono (spec 6.2.1). It lives here, not in the
    /// dock, so turning the dock off and on does not bring old dots back. In memory only.
    failed_seen: std::cell::RefCell<crate::agent_dock::feed::Failures>,
    /// The one floating panel the dock owns (8.3): reused by every seat, kept
    /// hidden after a close.
    pub dock_panel: Option<gpui::WindowHandle<floating::Floating>>,
    /// The dock panel's window is being made (its creation is deferred).
    dock_panel_opening: bool,
    /// The last place the dock asked for, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) last_dock_placement: Option<DockPlacement>,
    /// The last seat asked for while it was being made.
    dock_panel_request: Option<(String, DockPlacement)>,
    /// What the sessions the Monos started tell the dock, kept current by the tick.
    dock_launch: dock_feed::LaunchFacts,
    /// The display of the main window, kept so a dock started from Settings or
    /// the tray (not from a render) still follows it.
    dock_main_display: Option<gpui::DisplayId>,
    #[cfg(any(test, feature = "test-support"))]
    dispatch_calls: usize,
    #[cfg(any(test, feature = "test-support"))]
    pub dispatch_limit: Option<usize>,
    /// Test support: every thread view made from now on records its sends and starts no provider.
    #[cfg(any(test, feature = "test-support"))]
    pub hold_new_chats: bool,
    /// Test support: an idle thread of a Threads Mono keeps its view (a test that reads it later).
    #[cfg(any(test, feature = "test-support"))]
    pub keep_idle_threads: bool,
    /// The message each running thread is sending, by session id.
    pub inflight: HashMap<i64, Message>,
    /// Per Mono, whether its chat was already asked for a checkpoint at this climb toward
    /// compaction (memory only: a restart may ask once more).
    checkpoint_triggers: HashMap<String, mono::checkpoint::Trigger>,
    /// Per Mono, the hash of CHECKPOINT.md when the Mono was last asked to rewrite it. If the
    /// conversation is compacted and the hash is still the same, the app saves a mechanical
    /// brief (`checkpoint::with_fallback`).
    checkpoint_asks: HashMap<String, String>,
    /// Per Mono, the hash of CHECKPOINT.md as last seen when nothing asked for a rewrite (the
    /// first look, or the last compaction): if the chat is compacted and the file still has it,
    /// the Mono did not write a checkpoint since and the app saves its own.
    checkpoint_seen: HashMap<String, String>,
    /// Per Mono, how many finished compactions its chat showed at the last look.
    compactions_seen: HashMap<String, usize>,
    /// Monos whose Compact now is under way, and which step it is at.
    compacts: HashMap<String, checkpoint_flow::CompactPhase>,
    /// Per Mono, which Compact now run is under way (its token). The 60 s timer of an earlier
    /// run does nothing to a later one.
    compact_runs: HashMap<String, u64>,
    /// The token the next Compact now run gets.
    compact_run_seq: u64,
    /// Monos whose Compact now found the chat busy once the wait was over: the compaction
    /// starts when the chat is idle.
    compact_deferred: HashSet<String>,
    /// Each chat's provider, model and account as last seen: a change retries the user's
    /// failed messages on the new route (see `route_observed`).
    pub routes: HashMap<i64, crate::conversation::MonoRoute>,
    /// This desktop as a primary: its links to the owner's other desktops.
    pub peer: peer_primary::PeerPrimary,
    /// What this desktop, as an executor, has pushed to its peers (memory only).
    pub(crate) peer_push: peer_exec::PeerPushState,
    /// When each Mono last sent `monos.send` messages, for the rate limit.
    peer_sends: HashMap<String, std::collections::VecDeque<u64>>,
    card_refresh: HashMap<String, u64>,
    session_filters: filters::Filters,
    session_filter_anchor: AnchorSlot,
    pub app_results: HashMap<(i64, String), (String, Result<serde_json::Value, String>)>,
    app_pending: HashSet<(i64, String)>,
    /// What the workflows.* actions and the workflow runner tell each other. The actions read
    /// `is_running` and call `request_check_now`, which rings the waker `start_workflow_checks`
    /// installed, so a `run`, `stop` or `resumeRun` request is acted on at once; the runner calls
    /// `set_running` when a run starts and ends.
    pub workflow_signals: std::sync::Arc<mono::workflows::cli::Signals>,
    /// The live workflow runs, one per workflow (shared with the `Workflows` entity that drives
    /// them).
    pub workflows: crate::workflows::WorkflowRunner,
    /// The `Workflows` entity (made after this one), which owns how workflows are judged.
    pub(crate) workflows_entity: Option<WeakEntity<crate::workflows::Workflows>>,
    /// The Mono open last, which "Ask Mono to build a workflow" offers first.
    last_active: Option<String>,
    /// The global workflow files.
    pub(crate) workflow_dir: mono::workflows::global::WorkflowsDir,
    /// The Workflows view and its pages.
    pub wf: workflows_ui::WorkflowsUi,
    /// The Today page's view of the Monos: its revision and every Mono's habits.
    today: today_bridge::Bridge,
}
impl EventEmitter<Changed> for Monos {}
impl EventEmitter<TabOpened> for Monos {}
impl EventEmitter<TransferRequested> for Monos {}
impl EventEmitter<ShowDetails> for Monos {}
impl EventEmitter<OpenWorkflowSession> for Monos {}
impl EventEmitter<OpenWorkflowTerminal> for Monos {}
impl EventEmitter<AskMonoForWorkflow> for Monos {}
impl EventEmitter<OpenInboxSettings> for Monos {}
impl EventEmitter<NeedEventSources> for Monos {}
impl EventEmitter<ShowEmojiLibrary> for Monos {}
impl EventEmitter<ShowMonosSettings> for Monos {}
impl EventEmitter<NodePathChanged> for Monos {}
impl EventEmitter<AgentDockToggled> for Monos {}
impl EventEmitter<AgentDockMoved> for Monos {}
impl EventEmitter<ChatOpened> for Monos {}
impl Monos {
    #[cfg(any(test, feature = "test-support"))]
    pub fn observation_count(&self) -> usize {
        self.observations.len()
    }
    pub fn resource_sessions(&self, cx: &App) -> Vec<(i64, crate::resource_pressure::SessionInfo)> {
        self.chats
            .values()
            .chain(self.running.values().map(|r| &r.view))
            .map(|v| {
                let s = &v.read(cx).summary;
                (
                    s.id,
                    crate::resource_pressure::SessionInfo {
                        title: s.title.clone().into(),
                        provider: s.provider.clone(),
                    },
                )
            })
            .collect()
    }
    pub fn stop_session(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(view) = self
            .chats
            .values()
            .chain(self.running.values().map(|r| &r.view))
            .find(|v| v.read(cx).summary.id == id)
        {
            view.update(cx, |v, cx| v.stop_if_busy(cx));
        }
    }
    pub fn bind_window(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.parent_window = Some(window.window_handle());
        self.sync_status(cx);
        self.sync_dock(window, cx);
    }
    /// Starts or stops the Agent Dock controller to match its preference. Runs on
    /// every preference change, so the Settings and tray switches act at once.
    fn sync_dock_controller(&mut self, cx: &mut Context<Self>) {
        let on = self.dock_prefs().agent_dock;
        if on && self.dock.is_none() {
            let monos = cx.entity();
            let main = self.dock_main_display;
            self.dock = Some(cx.new(|cx| {
                let mut dock = crate::agent_dock::AgentDock::new(&monos, cx);
                dock.set_main_display(main, cx);
                dock
            }));
        } else if !on && let Some(dock) = self.dock.take() {
            dock.update(cx, |dock, cx| dock.shutdown(cx));
        }
    }
    /// Starts or stops the Agent Dock controller with its preference, and tells
    /// it which display the main window is on.
    fn sync_dock(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.dock_main_display = window.display(cx).map(|d| d.id());
        self.sync_dock_controller(cx);
        if let Some(dock) = &self.dock {
            let display = self.dock_main_display;
            dock.update(cx, |dock, cx| dock.set_main_display(display, cx));
        }
    }
    /// The index (into `agent_dock::display_infos`) of the main window's display:
    /// the same source of truth the dock follows.
    pub fn dock_main_index(&self, cx: &App) -> Option<crate::agent_dock::displays::DisplayId> {
        let (ids, _) = crate::agent_dock::display_infos(cx);
        let main = self.dock_main_display?;
        ids.iter().position(|d| *d == main).map(|i| i as u32)
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_dock_main_display_for_test(&mut self, id: Option<gpui::DisplayId>) {
        self.dock_main_display = id;
    }
    /// The tray item: only asks for the flipped preference. The shell stores it
    /// (the same path as the Settings switch), pushes it to Settings and back
    /// to `set_preferences`, which starts or stops the dock.
    #[cfg(any(target_os = "macos", test, feature = "test-support"))]
    pub fn toggle_agent_dock(&mut self, cx: &mut Context<Self>) {
        let on = self.prefs.dock.toggled();
        cx.emit(AgentDockToggled(on));
    }
    /// The dock was dragged: the shell stores the offset for that display.
    pub(crate) fn dock_moved(
        &mut self,
        display: crate::agent_dock::displays::DisplayKey,
        offset: f32,
        cx: &mut Context<Self>,
    ) {
        cx.emit(AgentDockMoved { display, offset });
    }
    /// The tray's Quit: the window's own quit path, so busy terminals and unsaved
    /// files are asked about. The window is shown first so the dialog is seen.
    #[cfg(any(target_os = "macos", test, feature = "test-support"))]
    pub fn request_quit(&mut self, cx: &mut Context<Self>) {
        let (Some(handle), true) = (self.parent_window, self.owner.is_alive()) else {
            crate::app_control::quit(cx);
            return;
        };
        let owner = self.owner.clone();
        let app: &mut App = cx;
        app.defer(move |cx| {
            let asked = handle.update(cx, |_, window, cx| {
                window.activate_window();
                let _ = owner.request_quit(window, cx);
            });
            if asked.is_err() {
                crate::app_control::quit(cx);
            }
        });
    }
    /// The shortcut key equivalents the tray shows, one per Mono.
    #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
    fn hotkey_modifiers(&self) -> Option<String> {
        if !self.prefs.monos {
            return None;
        }
        hotkeys::modifiers(&self.prefs.keybindings)
    }
    /// Pressing a Mono's shortcut: hides the panel showing it, else opens it.
    #[cfg(any(target_os = "macos", test, feature = "test-support"))]
    pub fn toggle_floating(&mut self, id: String, cx: &mut Context<Self>) {
        match hotkeys::press(self.floating_shows(&id, cx)) {
            hotkeys::Press::Hide => self.hide_floating(&id, cx),
            hotkeys::Press::Open => self.open_floating(id, cx),
        }
    }
    /// Registers the system-wide shortcuts for the first nine Monos, whether or
    /// not the menu bar icon is on. Runs again only when they would change.
    #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
    fn sync_hotkeys(&mut self, cx: &mut Context<Self>) {
        // Runs on every render of the shell, so compare without allocating.
        let ids = || {
            self.roster
                .monos
                .iter()
                .take(hotkeys::MAX)
                .map(|m| m.id.as_str())
        };
        if self.hotkey_state.as_ref().is_some_and(|s| {
            s.monos == self.prefs.monos
                && s.pref.as_ref() == self.prefs.keybindings.get(hotkeys::COMMAND)
                && s.ids.iter().map(String::as_str).eq(ids())
        }) {
            return;
        }
        // Kept even when registering fails, so a failure is retried on a
        // preference or roster change, not on every render.
        self.hotkey_state = Some(HotkeyState {
            monos: self.prefs.monos,
            pref: self.prefs.keybindings.get(hotkeys::COMMAND).cloned(),
            ids: ids().map(str::to_string).collect(),
        });
        let modifiers = self.hotkey_modifiers();
        let assigned = hotkeys::assignments(ids());
        self.hotkey_registrations.clear();
        self.hotkey_task = None;
        self.hotkey_error = None;
        let Some(modifiers) = modifiers else {
            return;
        };
        let (tx, rx) = async_channel::bounded::<String>(16);
        for (id, digit) in assigned {
            let tx = tx.clone();
            let mono = id.clone();
            match crate::global_hotkey::Registration::new(
                &hotkeys::shortcut(&modifiers, digit),
                "Mono shortcut",
                move || {
                    let _ = tx.try_send(mono.clone());
                },
            ) {
                Ok(registration) => self.hotkey_registrations.push(registration),
                Err(e) => {
                    self.hotkey_error = Some(e);
                    break;
                }
            }
        }
        if self.hotkey_error.is_some() {
            self.hotkey_registrations.clear();
        } else {
            self.hotkey_task = Some(cx.spawn(async move |this, cx| {
                while let Ok(id) = rx.recv().await {
                    let _ = this.update(cx, |this, cx| this.toggle_floating(id, cx));
                }
            }));
        }
    }
    fn sync_status(&mut self, _cx: &mut Context<Self>) {
        #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
        {
            self.sync_hotkeys(_cx);
            if !self.prefs.mono_menu_bar_icon {
                self.status = None;
                return;
            }
            if self.status.is_none() {
                self.status = status::Status::new();
            }
            let entity = _cx.weak_entity();
            let app = std::cell::RefCell::new(_cx.to_async());
            let run = std::rc::Rc::new(move |id: &str| {
                let _ = entity.update(&mut *app.borrow_mut(), |this, cx| {
                    if id == "quit" {
                        this.request_quit(cx);
                    } else if id == chief_ui::CHIEF_ID {
                        // "Ask <Chief>...": the floating panel, on the Chief.
                        this.open_floating(id.into(), cx);
                    } else if id == crate::agent_dock::settings::TRAY_ITEM_ID {
                        this.toggle_agent_dock(cx);
                    } else if id == "composer" {
                        // The composer is its own panel: the workspace window
                        // stays where it is, as in the Tauri menu.
                        if let Some(handle) = this.parent_window {
                            let owner = this.owner.clone();
                            let app: &mut App = cx;
                            app.defer(move |cx| {
                                let _ = handle.update(cx, |_, window, cx| {
                                    let _ = owner.mono_quick_compose(window, cx);
                                });
                            });
                        }
                    } else if this.roster.get(id).is_some() {
                        // Only the floating chat opens; the workspace keeps
                        // whichever Mono or session it was showing.
                        this.open_floating(id.into(), cx);
                    }
                });
            });
            let monos = self
                .roster
                .monos
                .iter()
                .map(|m| (m.id.clone(), m.label()))
                .collect::<Vec<_>>();
            let modifiers = self
                .hotkey_modifiers()
                .filter(|_| self.hotkey_error.is_none());
            let chief = self.chief_enabled().then(|| self.chief_label());
            let dock = self.prefs.dock.agent_dock;
            if let Some(status) = &mut self.status {
                status.update(chief.as_deref(), &monos, modifiers.as_deref(), dock, run);
            }
        }
    }
    pub fn set_suppress_html(&mut self, suppress: bool) {
        // Set from the shell's render, where a notify could not schedule a
        // frame. It only matters while an HTML document shows, and then Monos
        // is not cached (see `native_detail_content`), so it redraws anyway.
        self.suppress_html = suppress;
    }
    /// While settings are open, redraws when the accounts change (sign-in,
    /// sign-out, a refreshed model catalog); otherwise watches nothing.
    fn watch_accounts(&mut self, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            self.accounts_watch = None;
        } else if self.accounts_watch.is_none()
            && let Some(accounts) = crate::accounts::get(cx)
        {
            self.accounts_watch = Some(cx.observe(&accounts, |_, _, cx| cx.notify()));
        }
    }
    /// Whether a Mono lists the session among its launches, so changes to it
    /// can reach the view.
    pub fn lists_session(&self, id: i64) -> bool {
        self.roster
            .monos
            .iter()
            .any(|m| m.launches.iter().any(|l| l.session_id == id))
    }
    pub fn hide_html(&self, cx: &App) {
        for view in self.html_documents.values() {
            view.read(cx).hide();
        }
    }
    pub fn sidebar_preferences(
        &mut self,
        id: &str,
        show: bool,
        folders: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(m) = self.roster.get_mut(id) {
            m.show_started_sessions_in_sidebar = show;
            m.use_sidebar_folders = folders;
        }
        let sessions = self
            .roster
            .get(id)
            .map(|m| m.launches.iter().map(|l| l.session_id).collect::<Vec<_>>())
            .unwrap_or_default();
        for session in sessions {
            self.group_launch(id, session, cx);
        }
        self.configure_chat(id, cx);
        self.save(cx);
    }
    pub fn new(
        store: Database,
        owner: ShellHandle,
        prefs: crate::prefs::Preferences,
        active: Option<String>,
        notice_region: AnchorSlot,
        cx: &mut Context<Self>,
    ) -> Self {
        let (roster, root, roster_error) = match locked(&store) {
            Ok(db) => match Roster::load(&db) {
                Ok(roster) => (roster, mono::root(&db), None),
                Err(error) => (Roster::default(), mono::root(&db), Some(error)),
            },
            Err(error) => (
                Roster::default(),
                std::env::temp_dir().join(mono::new_id()),
                Some(error),
            ),
        };
        let (bridge, rx) = if cx.is_test() {
            (None, None)
        } else {
            match mono::bridge::Server::start() {
                Ok((server, rx)) => (Some(server), Some(rx)),
                Err(_) => (None, None),
            }
        };
        let persisted_messages = roster
            .monos
            .iter()
            .flat_map(|m| m.outbox.iter().map(|q| q.id.clone()))
            .collect();
        let session_filters = locked(&store)
            .ok()
            .and_then(|s| s.setting("mono-session-filters").ok().flatten())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let emoji_store = crate::emoji_library::get(cx).unwrap_or_else(|| {
            crate::emoji_library::install(store.clone(), root.parent().unwrap_or(&root), cx)
        });
        let manager = cx.entity();
        let details = cx.new(|cx| overview::Overview::new(manager, cx));
        let signals = std::sync::Arc::<mono::workflows::cli::Signals>::default();
        let workflow_dir = match locked(&store) {
            Ok(db) => mono::workflows::global::WorkflowsDir::for_store(&db),
            // `root` is `<app data>/monos`; the global workflows sit next to it, as `workflows_root` has them.
            Err(_) => mono::workflows::global::WorkflowsDir::new(
                root.parent()
                    .unwrap_or(&root)
                    .join(mono::workflows::global::WORKFLOWS_DIR),
            ),
        };
        let store_for_peers = store.clone();
        let mut this = Self {
            #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
            status: None,
            #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
            hotkey_registrations: Vec::new(),
            #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
            hotkey_state: None,
            #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
            hotkey_task: None,
            hotkey_error: None,
            parent_window: None,
            owner,
            store,
            root,
            prefs,
            roster,
            active: None,
            chats: HashMap::new(),
            threads: threads::ThreadState::default(),
            bridge,
            observations: Vec::new(),
            _bridge_task: None,
            _clock: None,
            writes: None,
            loading_chats: HashSet::new(),
            chief_chat: None,
            chief_loading: false,
            claude_installed: None,
            claude_probing: false,
            accounts_observed: false,
            chief_status: None,
            chief_notice: None,
            chief_sync_pending: false,
            chief_rules_applied: false,
            chief_card_errors: HashMap::new(),
            chief_editors: HashMap::new(),
            chief_notified: HashSet::new(),
            chief_starting: HashSet::new(),
            work: work::Cache::default(),
            roster_failed: roster_error.is_some(),
            error: roster_error,
            reset: None,
            clone_dialog: None,
            phone_resets: HashSet::new(),
            emoji_exists: Default::default(),
            cleanup: reset::default_cleanup(),
            emoji_store,
            emoji_ui: emoji_ui::EmojiUi::new(),
            browser_ui: browser_ui::BrowserUi::new(),
            notice_region,
            details,
            original_chrome: false,
            overview_tab: OverviewTab::Overview,
            overview_previous: OverviewTab::Overview,
            dashboard_shown: None,
            contributions: HashMap::new(),
            contributions_loading: HashSet::new(),
            overview_reveal: None,
            route: None,
            thread_ui: Default::default(),
            settings: None,
            settings_focus: cx.focus_handle(),
            fields: HashMap::new(),
            memory_edit: None,
            memory_adding: false,
            memory_pending: HashSet::new(),
            field_blurs: HashSet::new(),
            file_versions: HashMap::new(),
            saving_files: HashSet::new(),
            file_load_revision: 0,
            files: None,
            habits: Vec::new(),
            habit_ui: scheduler::HabitUi::default(),
            habit_share: habit_share::HabitShare::default(),
            picker: None,
            settings_anchor: AnchorSlot::default(),
            model_anchor: AnchorSlot::default(),
            subsession_model_anchor: AnchorSlot::default(),
            subsession_effort_anchor: AnchorSlot::default(),
            subsession_account_anchor: AnchorSlot::default(),
            mono_account_anchor: AnchorSlot::default(),
            projects_anchor: AnchorSlot::default(),
            access_anchor: AnchorSlot::default(),
            menu: None,
            menu_anchor: Anchor::Point(gpui::Point::default()),
            documents: HashMap::new(),
            html_documents: HashMap::new(),
            suppress_html: false,
            accounts_watch: None,
            #[cfg(any(test, feature = "test-support"))]
            renders: 0,
            last_tick_minute: 0,
            last_fingerprint: 0,
            visual_documents: HashMap::new(),
            project_changes: Default::default(),
            review: None,
            activity: None,
            activity_turn: None,
            rail_ids: Vec::new(),
            hidden_open: false,
            running: HashMap::new(),
            active_run: None,
            completion_work: HashSet::new(),
            input_watch: Default::default(),
            background: None,
            backgrounds: HashMap::new(),
            drag: None,
            rail_bounds: HashMap::new(),
            skip_click: false,
            floating: Vec::new(),
            scheduling: false,
            persisted_messages,
            failed_reports: HashSet::new(),
            dock: None,
            failed_seen: Default::default(),
            dock_panel: None,
            dock_panel_opening: false,
            #[cfg(any(test, feature = "test-support"))]
            last_dock_placement: None,
            dock_panel_request: None,
            dock_launch: Default::default(),
            dock_main_display: None,
            #[cfg(any(test, feature = "test-support"))]
            dispatch_calls: 0,
            #[cfg(any(test, feature = "test-support"))]
            dispatch_limit: None,
            #[cfg(any(test, feature = "test-support"))]
            hold_new_chats: false,
            #[cfg(any(test, feature = "test-support"))]
            keep_idle_threads: false,
            inflight: HashMap::new(),
            checkpoint_triggers: HashMap::new(),
            checkpoint_asks: HashMap::new(),
            checkpoint_seen: HashMap::new(),
            compactions_seen: HashMap::new(),
            compacts: HashMap::new(),
            compact_runs: HashMap::new(),
            compact_run_seq: 0,
            compact_deferred: HashSet::new(),
            routes: HashMap::new(),
            peer: peer_primary::PeerPrimary::load(&store_for_peers),
            peer_push: peer_exec::PeerPushState::default(),
            peer_sends: HashMap::new(),
            card_refresh: HashMap::new(),
            session_filters,
            session_filter_anchor: AnchorSlot::default(),
            app_results: HashMap::new(),
            app_pending: HashSet::new(),
            workflow_signals: signals.clone(),
            workflows: crate::workflows::WorkflowRunner::new(signals),
            workflows_entity: None,
            last_active: active.clone(),
            workflow_dir,
            wf: Default::default(),
            today: Default::default(),
        };
        this.load_thread_counts();
        this.load_reply_picks(cx);
        this.prefill_thread_sessions(cx);
        this.watch_emoji_library(cx);
        this.sweep_asks(cx);
        this.browser_sites_load();
        this.browser_approval_start(cx);
        if let Some(rx) = rx {
            this._bridge_task = Some(cx.spawn(async move |this, cx| {
                while let Ok(call) = rx.recv().await {
                    if this
                        .update_in(cx, |this, window, cx| this.app_call(call, window, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
        this._clock = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| this.tick(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        if this.prefs.monos
            && let Some(id) = active.filter(|id| {
                this.roster.get(id).is_some() || (id == chief_ui::CHIEF_ID && this.chief_enabled())
            })
        {
            this.active = Some(id.clone());
            this.ensure_chat_for(&id, cx);
            this.reload_files(&id, cx);
        }
        this.chief_fix_interrupted(cx);
        this.chief_changed(cx);
        this.peer_start(cx);
        this
    }
    pub fn is_mono_session(&self, id: i64) -> bool {
        self.is_chief_session(id)
            || self.roster.hidden_sessions.contains(&id)
            || self.thread_of_session(id).is_some()
            || self
                .roster
                .monos
                .iter()
                .any(|m| m.habit_sessions.contains(&id))
    }
    /// A Mono started this session, or fed it, and has not dismissed it.
    pub fn owned_by_a_mono(&self, id: i64) -> bool {
        !matches!(
            mono::chief::owners_of(&self.roster, id),
            mono::chief::Owners::None
        )
    }
    pub fn hidden_session(&self, id: i64) -> bool {
        self.is_mono_session(id)
            || self.roster.monos.iter().any(|m| {
                !m.show_started_sessions_in_sidebar
                    && m.launches.iter().any(|l| l.session_id == id && !l.visible)
            })
    }
    pub fn set_preferences(&mut self, prefs: crate::prefs::Preferences, cx: &mut Context<Self>) {
        let was = self.prefs.monos;
        self.prefs = prefs;
        if was && !self.prefs.monos {
            self.active = None;
        }
        // Try again after a failed registration, whatever changed.
        #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
        if self.hotkey_error.is_some() {
            self.hotkey_state = None;
        }
        self.sync_status(cx);
        self.sync_dock_controller(cx);
        cx.notify();
    }
    /// Arms the Mono chats that are waiting on a usage limit.
    pub fn sweep_auto_resume(&mut self, cx: &mut Context<Self>) {
        for chat in self.chats.values() {
            chat.update(cx, |chat, cx| chat.sweep_auto_resume(cx));
        }
    }
    pub fn set_original_chrome(&mut self, original: bool, cx: &mut Context<Self>) {
        if self.original_chrome == original {
            return;
        }
        self.original_chrome = original;
        self.details
            .update(cx, |view, cx| view.set_original_chrome(original, cx));
        cx.notify();
    }
    /// The session the details panel shows as a page, if any.
    pub fn routed_session(&self) -> Option<i64> {
        match self.route {
            Some(Route::Session(id)) => Some(id),
            _ => None,
        }
    }
    pub fn overview_chrome(&self) -> OverviewChrome {
        let counts = self.current().map_or((0, 0, 0, 0), |mono| {
            (
                mono.launches.len(),
                mono.documents.len(),
                self.habits.len(),
                self.project_changes.count(&mono.id),
            )
        });
        OverviewChrome {
            active: self.active.clone(),
            tab: self.overview_tab,
            routed: self.route.is_some(),
            counts,
        }
    }
    fn show_overview(&self, cx: &mut Context<Self>) {
        if let Some(id) = self.active.clone() {
            cx.emit(ShowDetails(id));
        }
    }
    /// TitleBar.tsx's MonoTitle, used by the original full-width Mono view.
    pub fn original_title(&self, inset: f32, cx: &App) -> AnyElement {
        let Some(mono) = self.active_identity() else {
            return div().flex_1().min_w_0().into_any_element();
        };
        let state = self
            .chat_for(&mono.id)
            .map(|chat| chat.read(cx).mono_status())
            .unwrap_or("idle");
        let status = match state {
            "working" => "Working",
            "needs-you" => "Needs you",
            _ => "Idle",
        };
        div()
            .id("original-mono-title")
            .debug_selector(|| "original-mono-title".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .pl(px(inset))
            .pr_4()
            .flex()
            .items_center()
            .gap_2()
            .child(avatar::avatar(
                &mono.mascot,
                mono.color,
                state,
                16.,
                state == "idle",
            ))
            .child(
                div()
                    .debug_selector(|| "original-mono-name".into())
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(content(1.))
                    .child(mono.label()),
            )
            .child(
                div()
                    .debug_selector(|| "original-mono-status".into())
                    .flex_shrink_0()
                    .text_size(px(12.))
                    .font_weight(gpui::FontWeight::NORMAL)
                    .text_color(if state == "needs-you" {
                        accent_color()
                    } else {
                        content(0.45)
                    })
                    .child(status),
            )
            .into_any_element()
    }
    pub fn open_current_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.active.clone() else {
            return;
        };
        self.settings = Some(SettingsSection::General);
        self.note_settings_model(cx);
        window.focus(&self.settings_focus, cx);
        self.reload_files(&id, cx);
        cx.notify();
    }
    pub fn current(&self) -> Option<&Mono> {
        self.active.as_deref().and_then(|id| self.roster.get(id))
    }
    pub fn chat(&self) -> Option<Entity<Conversation>> {
        self.active.as_ref().and_then(|id| self.chat_for(id))
    }
    /// A Mono's chat when it is open, without opening it.
    pub fn open_chat(&self, id: &str) -> Option<Entity<Conversation>> {
        self.single_chat(id).cloned()
    }
    /// A Mono's chat for a paired phone, opening it in the background when
    /// it is not open yet.
    pub fn mobile_chat(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Conversation>> {
        self.pane_chat(id, cx)
    }
    /// A Mono's chat for a split pane, loading it when it is not open yet.
    pub fn pane_chat(&mut self, id: &str, cx: &mut Context<Self>) -> Option<Entity<Conversation>> {
        self.ensure_chat(id, cx);
        self.single_chat(id).cloned()
    }
    /// A phone's message to a Mono, queued as one typed in its chat.
    pub fn mobile_send(
        &mut self,
        id: &str,
        text: String,
        attachments: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let Some(mono) = self.roster.get(id) else {
            return Err("Mono is no longer available".into());
        };
        // A Threads Mono has no chat the phone can write to (15).
        if mono.chat_type == ChatType::Threads {
            return Err(OPEN_ON_DESKTOP.into());
        }
        // The phone has no Retry button: a message it sends behind one that failed is the
        // user going on, so the failed ones are tried again first, in order. Left failed, they
        // would hold this one back with nothing on the phone saying so.
        if self.apply_failures(id, cx) {
            self.save(cx);
        }
        self.retry_held(id);
        self.ensure_chat(id, cx);
        self.enqueue(id, text, attachments, false, cx);
        Ok(())
    }
    /// Clears the error of the user's failed messages, which hold back every later one (see
    /// `next_message`), as Retry does. Failed reports do not hold anything back and keep theirs.
    /// Whether anything changed.
    fn retry_held(&mut self, id: &str) -> bool {
        let Some(mono) = self.roster.get_mut(id) else {
            return false;
        };
        let mut changed = false;
        for message in mono.outbox.iter_mut().filter(|m| !m.internal) {
            changed |= message.error.take().is_some();
        }
        changed
    }
    /// A chat moved to another provider, model or account (on the desktop or from the phone):
    /// a message that failed on the old route, such as an account its organization refused, is
    /// tried again on the new one instead of silently holding back what the user sends next.
    pub fn route_observed(&mut self, id: &str, cx: &mut Context<Self>) {
        for (session, _) in self.views_of(id) {
            self.route_observed_in(id, session, cx);
        }
    }
    fn route_observed_in(&mut self, id: &str, session: i64, cx: &mut Context<Self>) {
        // A chat still loading has not applied its saved model and account: that is no route to
        // compare against, and the load itself must not look like a change.
        let Some(route) = self
            .chats
            .get(&session)
            .and_then(|v| v.read(cx).mono_route())
        else {
            return;
        };
        // A turn that just failed reaches the outbox only here or in `dispatch`: read it first,
        // so a message that failed on the old route is retried on the new one.
        let failed = self.apply_failures(id, cx);
        let changed = self
            .routes
            .insert(session, route.clone())
            .is_some_and(|before| before != route);
        // A Threads thread keeps its failed message until the user clicks Retry: picking another
        // account there only changes the route.
        let threads = self
            .roster
            .get(id)
            .is_some_and(|m| m.chat_type == ChatType::Threads);
        let retried = changed && !threads && self.retry_held(id);
        if retried || failed {
            self.save(cx);
            self.configure_chat(id, cx);
        }
    }
    pub fn account_changed(&mut self, kind: Kind, id: &str, removed: bool, cx: &mut Context<Self>) {
        for view in self.chats.values() {
            if view.read(cx).summary.provider == kind.id()
                && view.read(cx).settings.account.id == id
            {
                view.update(cx, |view, cx| {
                    if removed {
                        view.account_unavailable(cx)
                    } else {
                        view.account_authenticated(cx)
                    }
                });
            }
        }
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.sync_status(cx);
        cx.emit(Changed);
        cx.notify();
    }
    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.save_reporting(cx);
    }
    /// `save`, and a receiver that gets the outcome of this write once it is on disk (writes go
    /// one after another, so everything saved before it is on disk by then too).
    fn save_reporting(
        &mut self,
        cx: &mut Context<Self>,
    ) -> async_channel::Receiver<Result<(), String>> {
        let (written, outcome) = async_channel::bounded(1);
        let roster = self.roster.clone();
        let store = self.store.clone();
        let queued = roster
            .monos
            .iter()
            .map(|m| {
                (
                    m.id.clone(),
                    m.outbox.iter().map(|q| q.id.clone()).collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>();
        self.browser_approval_sync(cx);
        let ops = self.threads.ops.clone();
        let previous = self.writes.take();
        self.writes = Some(cx.spawn(async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let work = cx.background_executor().spawn(async move {
                // Taken only now, after the writes before this one: a save that failed put its ops
                // back in front, so nothing a later save wrote can overtake them.
                // The queue is emptied with the store locked, so a reader of a row that is still
                // queued finds it there or in the database (`row_of_thread`).
                let (mut db, mut taken) = match threads::lock_and_take(&store, &ops) {
                    Ok(taken) => taken,
                    Err(e) => return (Err(e), threads::Applied::default()),
                };
                if let Err(e) = roster.save(&db) {
                    threads::requeue(&ops, taken);
                    return (Err(e), threads::Applied::default());
                }
                // The permanent row of each Single Mono follows `Mono.session_id` (5.1).
                if let Err(e) = monocode_core::mono::threads::sync_singles(
                    &db,
                    &roster.monos,
                    monocode_core::time::now_ms(),
                ) {
                    eprintln!("mono threads: cannot sync the single rows: {e}");
                }
                // The thread rows follow, in the order they were queued (5.1). What is not applied
                // goes back to the queue for the next save.
                let applied = threads::apply_ops(&mut db, &mut taken);
                threads::requeue(&ops, taken);
                // The cache of replies has its own file: its docs go with the store unlocked.
                let reader = if applied.forgotten.is_empty() {
                    None
                } else {
                    db.search_reader().unwrap_or(None)
                };
                drop(db);
                if let Some(reader) = reader
                    && let Err(error) = reader.forget_thread_replies(&applied.forgotten)
                {
                    eprintln!("mono threads: cannot drop the indexed replies: {error}");
                }
                (Ok(()), applied)
            });
            let (result, applied) = work.await;
            let _ = written.send(result.clone()).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(error) = &applied.error {
                    eprintln!("mono threads: cannot write the thread rows: {error}");
                }
                // A session the delete could not remove stays hidden (5.4).
                let mut hide = false;
                for session in applied.undeleted {
                    if !this.roster.hidden_sessions.contains(&session) {
                        this.roster.hidden_sessions.push(session);
                        hide = true;
                    }
                }
                if hide {
                    this.save(cx);
                }
                let mut unhide = false;
                for (mono, sessions) in applied.deleted {
                    this.stop_deleted_sessions(&mono, &sessions);
                    // The deleted sessions (the composers' hidden drafts too) leave the hidden list.
                    let before = this.roster.hidden_sessions.len();
                    this.roster
                        .hidden_sessions
                        .retain(|session| !sessions.contains(session));
                    unhide |= this.roster.hidden_sessions.len() != before;
                }
                if unhide {
                    this.save(cx);
                }
                // A run's report whose thread was deleted meanwhile gets a new root.
                for (mono, source, author, body) in applied.lost_roots {
                    if this.roster.get(&mono).is_some() {
                        let body = monocode_core::mono::threads::RootBody::parse(&body);
                        this.create_report_thread(&mono, source, &author, body, cx);
                    }
                }
                match result {
                    Err(error) => {
                        this.error = Some(error);
                        cx.notify();
                    }
                    Ok(()) => {
                        for (id, messages) in queued {
                            this.persisted_messages.extend(messages);
                            this.dispatch(&id, cx);
                        }
                    }
                }
            });
        }));
        self.changed(cx);
        outcome
    }
    pub fn ensure_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        // A Threads Mono has no main chat: its threads open when they have work or are shown.
        if self
            .roster
            .get(id)
            .is_none_or(|m| m.chat_type != ChatType::Single)
        {
            return;
        }
        self.open_thread(id, threads::OpenThread::Single, cx);
    }
    /// Loads a thread of a Threads Mono (or makes its session, for a report nobody answered).
    #[cfg(any(test, feature = "test-support"))]
    pub fn ensure_thread(&mut self, mono: &str, thread: &str, cx: &mut Context<Self>) {
        self.open_thread(mono, threads::OpenThread::Thread(thread.into()), cx);
    }
    /// A session for a chat of a Mono: Auto access and low effort, as a Mono's chat always had,
    /// unless `defaults` name others.
    fn create_chat_session(
        db: &monocode_core::store::Store,
        prefs: &crate::prefs::Preferences,
        title: &str,
        defaults: Option<&monocode_core::mono::ChatDefaults>,
    ) -> Result<(Session, Settings), String> {
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".into());
        // A clone starts from its source's chat settings, once (spec 11.1).
        let chosen = defaults.cloned().unwrap_or_default();
        let harness = chosen.harness.as_deref().and_then(Kind::parse);
        let provider = harness
            .or_else(|| prefs.default_provider.as_deref().and_then(Kind::parse))
            .unwrap_or(Kind::Codex);
        // A model and effort belong to the harness they were picked for.
        let same_harness = harness == Some(provider);
        // Always a chat: the app drives this session, whatever the surface preference.
        let mut summary = db.create(provider.id(), &home)?;
        summary.title = title.to_owned();
        db.title(summary.id, &summary.title)?;
        // A Mono's chat is conversation: it answers quickly at low effort
        // and hands heavy work to background sessions. Only new chats get
        // this; existing Monos keep whatever effort they already have.
        let settings = Settings {
            // A Threads Mono's own access (a clone of a Single Mono has none: Auto as ever).
            access: chosen.access.unwrap_or(AccessMode::Auto),
            model: chosen
                .model
                .clone()
                .filter(|_| same_harness)
                .or_else(|| prefs.default_models.get(provider.id()).cloned()),
            effort: chosen
                .effort
                .clone()
                .filter(|_| same_harness)
                .or(Some("low".into())),
            ..Default::default()
        };
        db.configure_agent(summary.id, provider.id(), &settings)?;
        Ok((summary, settings))
    }
    /// Opens one thread's view: a Single Mono's permanent thread (made on first use exactly as
    /// the Mono chat always was) or a thread of a Threads Mono, loaded from its row or created
    /// with its session (spec 5.2, 6, 14.6).
    pub(super) fn open_thread(
        &mut self,
        id: &str,
        open: threads::OpenThread,
        cx: &mut Context<Self>,
    ) {
        let key = match &open {
            threads::OpenThread::Single => id.to_owned(),
            threads::OpenThread::Thread(thread) => thread.clone(),
        };
        let loaded = match &open {
            threads::OpenThread::Single => self.single_chat(id).is_some(),
            threads::OpenThread::Thread(thread) => self
                .threads
                .live
                .values()
                .any(|l| l.thread.as_deref() == Some(thread.as_str())),
        };
        // The composer's choice is used by this call or by no call: it never waits in the map
        // after an early return (the thread is loaded, loading, or its Mono is gone).
        let choice = match &open {
            threads::OpenThread::Thread(thread) => self
                .threads
                .choices
                .remove(thread)
                .or_else(|| self.reply_pick(thread)),
            threads::OpenThread::Single => None,
        };
        // A reset is deleting the conversation this would open; it makes the
        // fresh chat itself, and a failed one opens the kept chat again.
        if self.resetting(id) || loaded || !self.loading_chats.insert(key.clone()) {
            return;
        }
        let Some(mono) = self.roster.get(id).cloned() else {
            self.loading_chats.remove(&key);
            return;
        };
        let store = self.store.clone();
        let prefs = self.prefs.clone();
        let id = id.to_string();
        let expected = mono.session_id;
        let single = matches!(open, threads::OpenThread::Single);
        let fresh = match &open {
            threads::OpenThread::Thread(thread) => self.threads.fresh.get(thread).cloned(),
            threads::OpenThread::Single => None,
        };
        let ops = self.threads.ops.clone();
        // A Threads Mono's new sessions start from its clone defaults when no composer chose.
        let mut defaults = (!single).then(|| mono.chat_defaults.clone()).flatten();
        // A model the account withdrew is not started: the session runs the catalog's default
        // (the stored choices are left as they are).
        let mut choice = choice;
        if let Some(c) = choice.as_mut() {
            self.resolve_choice_model(
                Some(&c.harness),
                &mut c.model,
                &mut c.effort,
                c.account.as_deref(),
                cx,
            );
        }
        if let Some(d) = defaults.as_mut() {
            let (harness, account) = (d.harness.clone(), d.account.clone());
            self.resolve_choice_model(
                harness.as_deref(),
                &mut d.model,
                &mut d.effort,
                account.as_deref(),
                cx,
            );
        }
        let work = cx.background_executor().spawn(async move {
            let mut db = locked(&store)?;
            let delivered_of = |db: &monocode_core::store::Store, session: i64| {
                mono.outbox
                    .iter()
                    .filter(|q| {
                        db.setting(&format!("mono-delivered:{session}:{}", q.id))
                            .ok()
                            .flatten()
                            .is_some()
                    })
                    .map(|q| q.id.clone())
                    .collect::<Vec<_>>()
            };
            let row_of = |db: &monocode_core::store::Store, session: i64| {
                monocode_core::mono::threads::open(db)
                    .and_then(|conn| monocode_core::mono::threads::by_session(&conn, session).ok())
                    .flatten()
            };
            match open {
                threads::OpenThread::Single => {
                    if let Some(missing) = &mono.unavailable_session {
                        return Err(format!("This Mono's saved conversation ({missing}) is unavailable. Its identity and history have been preserved."));
                    }
                    if let Some(session) = mono.session_id {
                        let summary = db.mono_session(session)?
                            .ok_or("This Mono's saved conversation is unavailable. Reset its conversation explicitly to start a new one.")?;
                        let delivered = delivered_of(&db, summary.id);
                        let row = row_of(&db, summary.id);
                        return Ok::<_, String>(threads::Loaded {
                            summary,
                            settings: None,
                            account: None,
                            delivered,
                            row,
                        });
                    }
                    let (summary, settings) = Self::create_chat_session(&db, &prefs, &mono.label(), mono.chat_defaults.as_ref())?;
                    Ok(threads::Loaded {
                        summary,
                        settings: Some(settings),
                        account: None,
                        delivered: Vec::new(),
                        row: None,
                    })
                }
                threads::OpenThread::Thread(thread) => {
                    let row = match &fresh {
                        Some(fresh) => fresh.row.clone(),
                        None => threads::row_of_thread(&db, &ops, &thread)
                            .ok_or(threads::THREAD_GONE)?,
                    };
                    if fresh.is_none()
                        && let Some(session) = row.session_id
                    {
                        let summary = db
                            .mono_session(session)?
                            .ok_or("This thread's saved conversation is unavailable.")?;
                        let delivered = delivered_of(&db, summary.id);
                        return Ok(threads::Loaded {
                            summary,
                            settings: None,
                            account: None,
                            delivered,
                            row: Some(row),
                        });
                    }
                    let title = fresh.as_ref().map_or_else(
                        || row.root_excerpt.chars().take(60).collect(),
                        |f| f.title.clone(),
                    );
                    // A new thread starts with what its composer shows, else with the Mono's own
                    // values as they are now, and keeps them from then on.
                    let (summary, settings) = Self::create_chat_session(
                        &db,
                        &prefs,
                        &title,
                        choice.as_ref().map(|c| c.defaults()).or(defaults.clone()).as_ref(),
                    )?;
                    // A report thread's first reply: the report goes first, with its run info and
                    // its cards, so the provider reads it as context (6).
                    if let Some((seed, cards)) = row.seed() {
                        let mut posted = monocode_core::transcript::Transcript::default();
                        posted.begin("mono-system");
                        posted.append(&seed);
                        for card in cards {
                            posted.begin("mono-card");
                            posted.append(&card);
                        }
                        db.write_rows(summary.id, 0, &posted.rows)?;
                    }
                    Ok(threads::Loaded {
                        summary,
                        settings: Some(settings),
                        // The composer's account, else the Mono's own.
                        account: choice
                            .as_ref()
                            .and_then(|c| c.account.clone())
                            .or_else(|| defaults.as_ref().and_then(|d| d.account.clone())),
                        delivered: Vec::new(),
                        row: Some(row),
                    })
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.loading_chats.remove(&key);
                // A reset started while this read the conversation it is
                // deleting: that one is not opened. Whoever resets opens the
                // fresh one, or the kept one if the reset fails.
                if single
                    && expected.is_some()
                    && (this.resetting(&id)
                        || this.roster.get(&id).map(|m| m.session_id) != Some(expected))
                {
                    this.ensure_chat(&id, cx);
                    return;
                }
                let loaded = match result {
                    Ok(value) => value,
                    Err(e) => {
                        this.threads.fresh.remove(&key);
                        if !single && e == threads::THREAD_GONE {
                            // 7: its messages go to a new root thread (Threads) or the permanent
                            // thread (Single) instead of failing on every dispatch.
                            this.thread_gone(&id, &key, cx);
                            return;
                        }
                        this.error = Some(e);
                        this.changed(cx);
                        return;
                    }
                };
                this.finish_open_thread(&id, &key, single, loaded, cx);
            });
        })
        .detach();
    }
    fn finish_open_thread(
        &mut self,
        id: &str,
        key: &str,
        single: bool,
        loaded: threads::Loaded,
        cx: &mut Context<Self>,
    ) {
        let threads::Loaded {
            summary,
            settings,
            account,
            delivered,
            row,
        } = loaded;
        let session = summary.id;
        let id = id.to_string();
        let fresh = self.threads.fresh.remove(key);
        // A session made now was seeded with the row as the load read it: a report that row
        // already holds must not be posted again from the held posts.
        if !single
            && settings.is_some()
            && let Some(row) = &row
        {
            self.drop_seeded_posts(&id, row);
        }
        if single && !self.roster.hidden_sessions.contains(&session) {
            self.roster.hidden_sessions.push(session);
        }
        let Some(mono) = self.roster.get_mut(&id) else {
            return;
        };
        if single {
            mono.session_id = Some(session);
        }
        mono.outbox.retain(|q| !delivered.contains(&q.id));
        // The clone's chat settings are used for its first session only.
        let account_choice = if single {
            (settings.is_some())
                .then(|| mono.chat_defaults.take())
                .flatten()
                .and_then(|d| d.account)
        } else {
            // A thread's session starts on the account its composer or its Mono chose.
            account
        };
        let seen = mono.seen_rows;
        let thread_id = row.as_ref().map(|r| r.id.clone());
        // The hidden row of the main channel: it has a session but is no thread of the channel.
        let is_main = row
            .as_ref()
            .is_some_and(|r| r.source == monocode_core::mono::threads::ThreadSource::Main);
        // A new thread stores its row with its session, and a report that got its session now
        // points its row at it (5.1). Both go through the ordered writer.
        if let Some(mut row) = row.clone().filter(|_| !single) {
            if fresh.is_some() {
                row.session_id = Some(session);
                // The main row is never listed or counted: only stored.
                if !is_main {
                    self.channel_insert(&row, cx);
                }
                self.push_thread_op(threads::ThreadOp::Insert(row.clone()));
                if !is_main {
                    let counts = self.threads.counts.entry(id.clone()).or_default();
                    threads::shift(counts, row.status, row.unread, true);
                }
                self.threads
                    .meta
                    .insert(session, threads::ThreadMeta::of_row(&row));
            } else if row.session_id.is_none() {
                self.push_thread_op(threads::ThreadOp::SetSession {
                    thread: row.id.clone(),
                    session,
                });
                // The session is made: the pick of its reply composer is not kept any more.
                self.forget_reply_pick(&row.id, cx);
            }
        }
        let mut live_row = row.clone();
        if let Some(row) = live_row.as_mut() {
            row.session_id = Some(session);
        }
        self.thread_attach(
            session,
            threads::LiveThread {
                mono: id.clone(),
                thread: thread_id.clone(),
            },
            live_row.as_ref().filter(|_| fresh.is_none()),
            single.then_some(seen),
            cx,
        );
        let context = self.thread_context(&id, session);
        let kind = Kind::parse(&summary.provider);
        let saved_store = self.store.clone();
        let view = cx.new(|cx| Conversation::new(summary, self.store.clone(), cx));
        // The account a clone's source used, when this machine still has it.
        let account_profile = account_choice.and_then(|id| {
            let center = crate::accounts::get(cx)?.read(cx);
            (!single && id == monocode_core::accounts::DEFAULT || center.book.exists(kind?, &id))
                .then(|| center.profile(&id))
        });
        let root = self.root.clone();
        let env = self
            .bridge
            .as_ref()
            .map(|b| b.environment(view.read(cx).summary.id))
            .unwrap_or_default();
        #[cfg(any(test, feature = "test-support"))]
        let hold = self.hold_new_chats;
        view.update(cx, |view, cx| {
            #[cfg(any(test, feature = "test-support"))]
            if hold {
                view.test_hold_launches_running();
            }
            if let Some(mono) = context {
                view.configure_mono(mono, root, env, cx);
            }
            // A Threads Mono's thread picks its account in its composer (the model picker).
            view.set_account_row(!single, cx);
            if let Some(mut settings) = settings {
                // A new chat was saved without an account. Keep the one
                // Conversation::new chose (the project's choice, else the
                // provider's default account): install_transfer marks the
                // chat loaded, so load() would never apply it.
                if settings.account.id == monocode_core::accounts::DEFAULT {
                    settings.account = view.settings.account.clone();
                }
                if let Some(profile) = account_profile {
                    settings.account = profile;
                    // `install_transfer` does not save: keep the clone's account.
                    let (id, provider) = (view.summary.id, view.summary.provider.clone());
                    if let Ok(db) = locked(&saved_store) {
                        let _ = db.configure_agent(id, &provider, &settings);
                    }
                }
                let config = view.settings.mono.take();
                let env = std::mem::take(&mut view.settings.environment);
                view.install_transfer(settings, None, cx);
                view.settings.mono = config;
                view.settings.environment = env;
            }
            view.load(cx);
        });
        // Pushed after `configure_mono`, so the chat draws emoji right away when
        // the library finished loading first; otherwise the library's `Changed`
        // follows it.
        self.push_emoji(&id, &view, cx);
        let mut subs = Vec::new();
        let source = id.clone();
        subs.push(
            cx.subscribe(&view, move |this, _, event: &MonoSubmitted, cx| {
                this.thread_submitted(session, &source, event, cx);
            }),
        );
        subs.push(cx.subscribe(&view, move |this, _, _: &SessionChanged, cx| {
            this.thread_changed(session, cx);
        }));
        let source = id.clone();
        subs.push(cx.subscribe(
            &view,
            move |this, _, _: &crate::conversation::CompactRequested, cx| {
                if single {
                    // A Single Mono saves its checkpoint first, then compacts.
                    let _ = this.request_compact(&source, cx);
                } else if let Some(thread) = this
                    .threads
                    .live
                    .get(&session)
                    .and_then(|live| live.thread.clone())
                {
                    // A thread of a Threads Mono is compacted on its own (6.1).
                    this.compact_thread(&thread, cx);
                }
            },
        ));
        subs.push(cx.subscribe(
            &view,
            |_, _, transfer: &zptah_base::response_actions::Transfer, cx| {
                cx.emit(TransferRequested(transfer.clone()));
            },
        ));
        let source = id.clone();
        subs.push(cx.subscribe(
            &view,
            move |this, _, resumed: &crate::conversation::UsageResumed, cx| {
                let automatic = resumed.automatic;
                let thread = this
                    .threads
                    .live
                    .get(&session)
                    .and_then(|l| l.thread.clone());
                let empty = this.roster.get(&source).is_none_or(|m| {
                    !m.outbox
                        .iter()
                        .any(|q| threads::belongs(m, thread.as_deref(), q))
                });
                if empty {
                    this.enqueue_in(
                        &source,
                        thread.filter(|_| this.is_threads(&source)),
                        mono::new_id(),
                        "Continue from where you left off.".into(),
                        Vec::new(),
                        // Resumed by the app at the reset: not words the user wrote.
                        automatic,
                        cx,
                    );
                } else {
                    if let Some(mono) = this.roster.get_mut(&source) {
                        // Only this thread's messages: another thread's failure waits for its own Retry.
                        let own: Vec<bool> = mono
                            .outbox
                            .iter()
                            .map(|q| threads::belongs(mono, thread.as_deref(), q))
                            .collect();
                        for (message, own) in mono.outbox.iter_mut().zip(own) {
                            if own {
                                message.error = None;
                            }
                        }
                    }
                    this.save(cx);
                    this.configure_chat(&source, cx);
                }
            },
        ));
        let source = id.clone();
        subs.push(cx.observe(&view, move |this, _, cx| {
            if this.active.as_ref() == Some(&source) {
                cx.notify();
            }
            this.route_observed_in(&source, session, cx);
            this.dispatch_thread(&source, session, cx);
        }));
        let source = id.clone();
        subs.push(cx.subscribe(
            &view,
            move |this, _, event: &crate::conversation::MonoQueueChanged, cx| {
                this.queue_changed(&source, &event.id, event.remove, cx)
            },
        ));
        let transcript = view.read(cx).transcript.clone();
        let source = id.clone();
        subs.push(cx.subscribe(
            &transcript,
            move |this, _, event: &crate::transcript::MonoResponseAction, cx| match event {
                crate::transcript::MonoResponseAction::Queue { id, remove } => {
                    this.queue_changed(&source, id, *remove, cx)
                }
                crate::transcript::MonoResponseAction::Activity(turn) => {
                    this.activity_turn = Some(*turn);
                    this.show_overview(cx);
                    this.wf_leave_page();
                    this.route = None;
                    this.overview_tab = OverviewTab::Activity;
                    cx.notify();
                }
                // The conversation opens its account list itself.
                crate::transcript::MonoResponseAction::SwitchAccount => {}
            },
        ));
        let source = id.clone();
        subs.push(cx.subscribe(
            &transcript,
            move |this, _, event: &cards::CardAction, cx| {
                this.card_action_in(&source, Some(session), &event.0, cx)
            },
        ));
        subs.extend(self.browser_approval_attach(&id, session, &view, cx));
        self.threads.subs.insert(session, subs);
        self.chats.insert(session, view);
        self.browser_approval_refresh(&id, true, cx);
        // Settings may have opened before this chat existed: remember its model now.
        if single && self.settings.is_some() && self.active.as_deref() == Some(&id) {
            self.note_settings_model(cx);
        }
        cx.emit(ChatOpened);
        self.chief_sync_cards(cx);
        if let Some(handle) = self.parent_window {
            let owner = cx.weak_entity();
            let id = id.clone();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        if this.active.as_deref() == Some(&id)
                            && this.settings_focus.is_focused(window)
                        {
                            this.focus_active(window, cx);
                        }
                    });
                });
            });
        }
        self.save(cx);
        self.dispatch(&id, cx);
    }
    /// The Mono as a thread's chat sees it: the same Mono, with only the thread's own messages
    /// in its queue and the Chief's rules when they apply.
    fn thread_context(&self, id: &str, session: i64) -> Option<Mono> {
        let live = self.threads.live.get(&session)?;
        let mut mono = self.roster.get(id)?.clone();
        mono.chief_rules = self.chief_enabled();
        // The main channel session carries the channel rules; every thread keeps the plain ones.
        if self.is_main_session(session) {
            mono.session_role = monocode_core::mono::SessionRole::Main;
        }
        let thread = live.thread.clone();
        let snapshot = mono.clone();
        mono.outbox
            .retain(|m| threads::belongs(&snapshot, thread.as_deref(), m));
        Some(mono)
    }
    fn is_threads(&self, id: &str) -> bool {
        self.roster
            .get(id)
            .is_some_and(|m| m.chat_type == ChatType::Threads)
    }
    /// A message typed in a thread's composer.
    fn thread_submitted(
        &mut self,
        session: i64,
        mono: &str,
        event: &MonoSubmitted,
        cx: &mut Context<Self>,
    ) {
        let thread = self
            .threads
            .live
            .get(&session)
            .and_then(|l| l.thread.clone())
            .filter(|_| self.is_threads(mono));
        let attachments = event
            .attachments
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        self.enqueue_in(
            mono,
            thread,
            mono::new_id(),
            event.text.clone(),
            attachments,
            false,
            cx,
        );
    }
    /// Test support: a message that starts a thread of a Threads Mono, as the agent's
    /// `threads.open` does (6), or a Single Mono's message. The main composer does not do this
    /// any more: see `submit_chat`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn submit_main(
        &mut self,
        mono: &str,
        text: String,
        attachments: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if self.is_threads(mono) {
            let thread = self.create_thread(
                mono,
                monocode_core::mono::threads::ThreadSource::You,
                "You",
                &text,
                cx,
            );
            return self.enqueue_in(
                mono,
                Some(thread),
                mono::new_id(),
                text,
                attachments,
                false,
                cx,
            );
        }
        self.enqueue(mono, text, attachments, false, cx)
    }
    /// Test support: a message from the main composer as the app routes it, for a mobile or
    /// remote command: a Threads Mono answers it in its main channel.
    #[cfg(any(test, feature = "test-support"))]
    pub fn submit_chat(
        &mut self,
        mono: &str,
        text: String,
        attachments: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.enqueue(mono, text, attachments, false, cx)
    }
    /// Retry clears a queued message's error; discard drops it.
    pub fn queue_changed(&mut self, source: &str, id: &str, remove: bool, cx: &mut Context<Self>) {
        if self.roster.get(source).is_some() {
            let inflight = self.mono_inflight(source).map(|m| m.id.clone());
            if let Some(mono) = self.roster.get_mut(source) {
                if remove {
                    mono.outbox.retain(|m| m.id != id);
                    mono::peers::forget_discarded(mono, inflight.as_deref());
                } else if let Some(message) = mono.outbox.iter_mut().find(|m| m.id == id) {
                    message.error = None;
                }
            }
        }
        if remove {
            self.chief_outbox_lost(id, "The message was discarded from the Mono's queue", cx);
        }
        self.save(cx);
        self.configure_chat(source, cx);
    }
    pub fn configure_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        self.configure_chat_with(id, true, cx);
    }
    /// `configure_chat`; without `push_emoji` the caller pushes the library itself right after.
    fn configure_chat_with(&mut self, id: &str, push_emoji: bool, cx: &mut Context<Self>) {
        self.refresh_work(id, cx);
        if let Some(mono) = self.roster.get(id) {
            // The shell may be mid-update when this runs; reach it afterwards.
            let launches = mono.launches.iter().map(|l| l.session_id).collect();
            let owner = self.owner.clone();
            cx.defer(move |cx| {
                let _ = owner.mono_track_sessions(launches, cx);
            });
        }
        // Every loaded thread of the Mono gets the Mono, with its own messages in the queue.
        for (session, view) in self.views_of(id) {
            let Some(mono) = self.thread_context(id, session) else {
                continue;
            };
            let env = self
                .bridge
                .as_ref()
                .map(|b| b.environment(view.read(cx).summary.id))
                .unwrap_or_default();
            let root = self.root.clone();
            view.update(cx, |view, cx| view.configure_mono(mono, root, env, cx));
            if push_emoji {
                self.push_emoji(id, &view, cx);
            }
        }
    }
    /// A turn that handled a message from another Mono ended: its reply goes back to the
    /// sender's chat, the way a delegated completion report does.
    pub fn peer_turn_finished(
        &mut self,
        id: &str,
        sent: &str,
        requeued: Option<&str>,
        outcome: mono::peers::Outcome,
        cx: &mut Context<Self>,
    ) {
        let view = self.single_chat(id).cloned();
        self.peer_turn_finished_in(id, view, sent, requeued, outcome, cx);
    }
    /// [`Self::peer_turn_finished`] for the thread whose view ran the turn.
    fn peer_turn_finished_in(
        &mut self,
        id: &str,
        view: Option<Entity<Conversation>>,
        sent: &str,
        requeued: Option<&str>,
        outcome: mono::peers::Outcome,
        cx: &mut Context<Self>,
    ) {
        // Most turns were not started by a peer message: nothing to route, nothing to compute.
        let is_peer = self
            .roster
            .get(id)
            .is_some_and(|m| m.peer_inbox.iter().any(|p| p.message_id == sent));
        if !is_peer {
            return;
        }
        let reply = view
            .map(|v| monocode_core::response::final_reply(v.read(cx).mono_rows(cx)))
            .unwrap_or_default();
        let routed =
            mono::peers::turn_finished(&mut self.roster, id, sent, requeued, &reply, outcome);
        if let Some((to, text, depth, thread)) = routed {
            self.enqueue_peer(id, &to, text, depth, false, PeerRoute::Reply { thread }, cx);
        } else {
            self.save(cx);
        }
    }
    /// Queues a message from another Mono in `to`'s chat and remembers it for the reply.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn enqueue_peer(
        &mut self,
        from: &str,
        to: &str,
        text: String,
        depth: u8,
        notify_on_reply: bool,
        route: PeerRoute,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.roster.get(to)?;
        let message_id = mono::new_id();
        // Where it lands: a Single Mono's permanent thread; for a Threads Mono a new root thread
        // named after the sender, or the sender's own thread for a reply (7).
        let (event, reply_thread) = match route {
            PeerRoute::New { reply_thread } => (
                RouteEvent::Peer {
                    sender_name: self
                        .roster
                        .get(from)
                        .map_or_else(|| "Mono".into(), |m| m.label()),
                },
                reply_thread,
            ),
            PeerRoute::Reply { thread } => (
                RouteEvent::PeerReply {
                    reply_thread: thread,
                },
                None,
            ),
        };
        let thread = self.route_event(to, event, &text, cx)?;
        self.thread_routed(to, thread.as_deref(), cx);
        let mono = self.roster.get_mut(to)?;
        mono.peer_inbox.push(mono::peers::PeerMessage {
            message_id: message_id.clone(),
            from: from.to_owned(),
            depth,
            notify_on_reply,
            reply_thread,
            target_thread: thread.clone(),
        });
        mono.outbox.push(Message {
            id: message_id.clone(),
            text,
            sent_at: Some(monocode_core::time::now_ms()),
            internal: true,
            error: None,
            attachments: Vec::new(),
            thread,
        });
        self.save(cx);
        self.configure_chat(to, cx);
        self.dispatch(to, cx);
        self.ensure_chat(to, cx);
        Some(message_id)
    }
    fn enqueue(
        &mut self,
        id: &str,
        text: String,
        attachments: Vec<String>,
        internal: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.enqueue_with(id, mono::new_id(), text, attachments, internal, cx)
    }
    /// [`Self::enqueue`] under a message id the caller chose (a command from a primary desktop
    /// is stored with its outbox id before the message is queued).
    fn enqueue_with(
        &mut self,
        id: &str,
        message_id: String,
        text: String,
        attachments: Vec<String>,
        internal: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let event = if internal {
            RouteEvent::Completion { thread: None }
        } else {
            RouteEvent::UserMain
        };
        // The message carries no thread: a Single Mono's goes to its permanent thread; a Threads
        // Mono's starts a new one (6, 7).
        self.enqueue_event(id, event, message_id, text, attachments, internal, cx)
    }
    /// Queues a message for the thread `event` resolves to (7): the permanent thread for a Single
    /// Mono, the section 7 target for a Threads Mono. A routed internal message marks its thread
    /// unread.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn enqueue_event(
        &mut self,
        id: &str,
        event: RouteEvent,
        message_id: String,
        text: String,
        attachments: Vec<String>,
        internal: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let thread = self.route_event(id, event, &text, cx)?;
        if internal {
            self.thread_routed(id, thread.as_deref(), cx);
        }
        self.enqueue_in(id, thread, message_id, text, attachments, internal, cx)
    }
    /// Queues a message for one thread of the Mono (`None`: a Single Mono's permanent thread).
    #[allow(clippy::too_many_arguments)]
    pub fn enqueue_in(
        &mut self,
        id: &str,
        thread: Option<String>,
        message_id: String,
        text: String,
        attachments: Vec<String>,
        internal: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        // A message a user wrote for the main channel is a chat row of the channel, answered in
        // place (or by a thread the agent opens). Recorded before the message joins the queue,
        // so a message already waiting there makes this one queued behind it.
        if !internal && let Some(main) = thread.as_deref().filter(|t| self.is_main_thread(id, t)) {
            let main = main.to_owned();
            self.chat_enqueued(id, &main, &message_id, &text, &attachments, cx);
        }
        let mono = self.roster.get_mut(id)?;
        mono.outbox.push(Message {
            id: message_id.clone(),
            text,
            sent_at: Some(monocode_core::time::now_ms()),
            internal,
            error: None,
            attachments,
            thread,
        });
        self.save(cx);
        self.configure_chat(id, cx);
        self.dispatch(id, cx);
        Some(message_id)
    }
    /// Moves the failures the chats have recorded into the outbox (each failed message keeps its
    /// error and holds the later ones of its thread back). They are taken from the chat, so
    /// applying them here and again in `dispatch` never doubles them. Whether the outbox
    /// changed; the caller saves.
    fn apply_failures(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let mut failures = Vec::new();
        for (_, view) in self.views_of(id) {
            failures.extend(view.update(cx, |view, _| view.mono_take_failures()));
        }
        let mut changed = false;
        let mut refused = Vec::new();
        if let Some(mono) = self.roster.get_mut(id) {
            for (id, error) in failures {
                if let Some(message) = mono.outbox.iter_mut().find(|m| m.id == id) {
                    message.error = Some(report_error(&error));
                    changed = true;
                    refused.push((id, report_error(&error)));
                }
            }
        }
        for (message, error) in refused {
            self.chief_outbox_lost(
                &message,
                &format!("The Mono could not take the message: {error}"),
                cx,
            );
        }
        changed
    }
    /// Sends what waits in each of the Mono's threads, loading the threads that have work.
    pub fn dispatch(&mut self, id: &str, cx: &mut Context<Self>) {
        self.ensure_threads_for_outbox(id, cx);
        for (session, _) in self.views_of(id) {
            self.dispatch_thread(id, session, cx);
        }
    }
    /// `dispatch` for one thread: its own `next_message`, `inflight` and busy state (6).
    pub fn dispatch_thread(&mut self, id: &str, session: i64, cx: &mut Context<Self>) {
        let Some(live) = self.threads.live.get(&session).cloned() else {
            return;
        };
        let thread = live.thread.clone();
        let delivered = self
            .chats
            .get(&session)
            .map(|v| v.read(cx).mono_delivered().clone())
            .unwrap_or_default();
        let mut changed = false;
        if let Some(mono) = self.roster.get_mut(id) {
            let before = mono.outbox.len();
            mono.outbox
                .retain(|message| !delivered.contains(&message.id));
            changed = before != mono.outbox.len();
        }
        changed |= self.apply_failures(id, cx);
        if changed {
            self.save(cx);
            self.configure_chat(id, cx);
        }
        // A reset is deleting this conversation: reports and queued messages
        // wait for the fresh one instead of starting work on the old row.
        if self.resetting(id) {
            return;
        }
        // Reports are posted into a Single Mono's permanent thread (7); a Threads Mono turns
        // them into threads of their own, which never use these lists.
        let permanent = self
            .roster
            .get(id)
            .is_some_and(|m| m.chat_type == ChatType::Single && m.session_id == Some(session));
        if permanent
            && let Some(view) =
                self.chats.get(&session).cloned().filter(|v| {
                    !self.reports_blocked(id, session) && v.read(cx).ready_for_external(cx)
                })
        {
            let quiet = self
                .roster
                .get_mut(id)
                .map(|m| std::mem::take(&mut m.quiet_reports))
                .unwrap_or_default();
            let drained = !quiet.is_empty();
            let mut kept = Vec::new();
            for text in quiet {
                if view
                    .update(cx, |v, cx| v.mono_post("assistant", text.clone(), cx))
                    .is_err()
                {
                    kept.push(text);
                }
            }
            if let Some(mono) = self.roster.get_mut(id) {
                mono.quiet_reports.extend(kept);
            }
            if drained {
                self.save(cx);
            }
            let reports = self
                .roster
                .get_mut(id)
                .map(|m| std::mem::take(&mut m.pending_reports))
                .unwrap_or_default();
            if !reports.is_empty() {
                let mut failed = Vec::new();
                for report in reports {
                    if self.reports_blocked(id, session) {
                        failed.push(report);
                        continue;
                    }
                    // A habit's or a workflow's report is text from other sessions: it must not
                    // carry the header of a command from the Chief.
                    let (role, text) = report
                        .strip_prefix("mono-card:")
                        .map(|s| ("mono-card", s.to_string()))
                        .unwrap_or_else(|| ("assistant", report.clone()));
                    let text = mono::chief::neutralize_chief_header(&text);
                    let body = (role == "assistant").then(|| {
                        text.strip_prefix("**Habit report**")
                            .unwrap_or(&text)
                            .trim()
                            .to_owned()
                    });
                    if let Err(error) = view.update(cx, |v, cx| v.mono_post(role, text, cx)) {
                        self.error = Some(error);
                        self.report_failed_thread(session);
                        failed.push(report);
                    } else if let Some(body) = body {
                        let session = view.read(cx).summary.id;
                        cx.emit(NotificationPosted { session, body });
                    }
                }
                if let Some(mono) = self.roster.get_mut(id) {
                    mono.pending_reports.extend(failed);
                }
                self.save(cx);
            }
        }
        // A Threads Mono's cards and quiet results wait for their thread to be idle.
        if let Some(thread) = thread.as_deref()
            && !permanent
            && self.has_held(thread)
            && let Some(view) = self
                .chats
                .get(&session)
                .cloned()
                .filter(|v| v.read(cx).ready_for_external(cx))
        {
            let mut kept = Vec::new();
            for post in self.take_held(thread) {
                if view
                    .update(cx, |v, cx| v.mono_post(&post.role, post.text.clone(), cx))
                    .is_err()
                {
                    kept.push(post);
                }
            }
            self.restore_held(id, kept);
            self.save(cx);
        }
        let Some(view) = self.chats.get(&session).cloned() else {
            return;
        };
        let busy = view.read(cx).busy;
        #[cfg(any(test, feature = "test-support"))]
        {
            if let Some(limit) = self.dispatch_limit {
                self.dispatch_calls += 1;
                assert!(
                    self.dispatch_calls < limit,
                    "dispatch is re-entering forever"
                );
            }
        }
        // One turn at a time in the main channel: a message that arrives while it answers waits
        // in the outbox (a chat row marked queued) instead of steering the running turn, so each
        // message gets its own answer.
        let main = self.is_main_session(session);
        if main && (busy || self.inflight.contains_key(&session)) {
            return;
        }
        let Some(message) = self.next_thread_message(id, thread.as_deref(), busy) else {
            return;
        };
        let rows_before = view.read(cx).mono_rows(cx).len();
        let sent = view.update(cx, |v, cx| v.mono_dispatch(&message, cx));
        // A usage limit keeps the message queued: its row says so instead of "Working".
        if main && !sent && view.read(cx).mono_usage_limited() {
            self.main_limited(id, &message, cx);
        }
        if sent && !busy {
            if main {
                self.main_turn_started(session, &message, rows_before, cx);
            }
            self.inflight.insert(session, message);
            // The next turn starts: the last one's failure no longer shows.
            if let Some(meta) = self.threads.meta.get_mut(&session) {
                meta.failed = false;
            }
            self.thread_observe(session, None, cx);
            self.flush_thread_ops(cx);
        }
    }
    /// The message `dispatch` sends next for a thread (`None`: a Single Mono's permanent one).
    pub fn next_message(&self, id: &str, busy: bool) -> Option<Message> {
        let thread = self.single_thread_id(id);
        self.next_thread_message(id, thread.as_deref(), busy)
    }
    pub fn next_thread_message(
        &self,
        id: &str,
        thread: Option<&str>,
        busy: bool,
    ) -> Option<Message> {
        // The messages of the main channel are independent chat rows, each with its own Retry and
        // Dismiss: a failed one does not hold the later ones back.
        let main = thread.is_some_and(|thread| self.is_main_thread(id, thread));
        self.roster
            .get(id)
            .and_then(|m| {
                // A failed report waits for Retry or Discard without holding
                // back the user's messages; a failed user message still does.
                m.outbox.iter().find(|message| {
                    threads::belongs(m, thread, message)
                        && (!busy || !message.internal)
                        && !((message.internal || main) && message.error.is_some())
                })
            })
            .cloned()
            .filter(|m| m.error.is_none() && self.persisted_messages.contains(&m.id))
    }
    /// A Mono's chats changed (every loaded thread of it is looked at).
    pub fn chat_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        for (session, _) in self.views_of(id) {
            self.thread_changed(session, cx);
        }
    }
    /// One thread's view changed: its turn ended or its rows moved (6).
    pub fn thread_changed(&mut self, session: i64, cx: &mut Context<Self>) {
        let Some(live) = self.threads.live.get(&session).cloned() else {
            return;
        };
        let id = live.mono.as_str();
        let Some(view) = self.chats.get(&session) else {
            return;
        };
        let thread_view = view.clone();
        // The Mono's turn on a command the owner confirmed in the Chief is not the owner's own
        // turn: nothing notifies about it.
        let relay = self.chief_relay_of_session(id, session);
        let view = view.read(cx);
        let finished = !view.busy;
        let completion = (finished && self.inflight.contains_key(&session) && relay.is_none())
            .then(|| NotificationFinished {
                summary: view.summary.clone(),
                body: view.notification_reply_text(cx),
                habit: false,
                was_cancelled: view.notification_was_cancelled(),
            });
        cx.emit(NotificationChanged);
        if let Some(completion) = completion {
            cx.emit(completion);
        }
        let mut turn_failed = None;
        if finished {
            if let Some(mut sent) = self.inflight.remove(&session) {
                let (ok, status) = thread_view.read(cx).external_outcome(cx);
                let sent_id = sent.id.clone();
                let stopped = status.starts_with("Stopped");
                // The main channel's turn ends: its chat row gets the answer of this turn.
                let was_main = self.is_main_session(session) && !sent.internal;
                self.main_turn_finished(session, ok, stopped, cx);
                let mut requeued = None;
                let mut renamed: Option<(String, String)> = None;
                if let Some(proposal) = &relay {
                    let reply = thread_view.read(cx).chief_final_reply(cx);
                    self.chief_relay_ended(proposal, ok, &status, &reply, cx);
                }
                turn_failed = Some(!ok && !stopped);
                if !ok && !stopped {
                    if let Some(mono) = self.roster.get_mut(id) {
                        if let Some(queued) = mono.outbox.iter_mut().find(|m| m.id == sent.id) {
                            queued.error = Some(report_error(&status));
                            requeued = Some(queued.id.clone());
                        } else {
                            // The conversation refuses an id it delivered, hence the new one.
                            let old = sent.id.clone();
                            sent.id = mono::new_id();
                            sent.error = Some(report_error(&status));
                            requeued = Some(sent.id.clone());
                            renamed = Some((old, sent.id.clone()));
                            mono.outbox.insert(0, sent);
                        }
                    }
                    // The chat row of the first try follows the new id, so the retried turn
                    // answers into that row.
                    if let (true, Some((old, new))) = (was_main, renamed) {
                        self.main_requeued(id, &old, &new);
                    }
                    self.save(cx);
                    self.configure_chat(id, cx);
                }
                let outcome = match (ok, stopped) {
                    (true, _) => mono::peers::Outcome::Replied,
                    (false, true) => mono::peers::Outcome::Stopped,
                    (false, false) => mono::peers::Outcome::Failed,
                };
                self.peer_turn_finished_in(
                    id,
                    Some(thread_view.clone()),
                    &sent_id,
                    requeued.as_deref(),
                    outcome,
                    cx,
                );
            }
            self.check_completions(cx);
            self.reload_files(id, cx);
            self.ask_for_checkpoint(id, cx);
        }
        self.thread_observe(session, turn_failed, cx);
        self.dispatch_thread(id, session, cx);
        self.flush_thread_ops(cx);
        if finished {
            // After `dispatch_thread`, which drops the delivered checkpoint request from the
            // outbox. Only a Single Mono's permanent thread has a checkpoint and Compact now.
            if self.single_session(id) == Some(session) {
                self.compact_finished(id, cx);
                self.run_pending_compact(id, false, cx);
            }
            self.unload_if_idle(session, cx);
        }
        self.changed(cx);
    }
    pub fn open(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.prefs.monos || self.identity_for(id).is_none() {
            return;
        }
        // Looking at the Mono in the main window clears its failed dot (6.2.1).
        self.acknowledge_dock_failures(id, cx);
        if self.active.as_deref() != Some(id) {
            self.save_open_file(cx);
            self.pause_changes(cx);
            self.route = None;
            // A thread page and its "Back to thread" belong to the Mono they were opened in.
            self.thread_ui.page = None;
            self.thread_ui.back_to_thread = None;
            self.details.update(cx, |details, cx| details.reset(cx));
            self.fields.retain(|k, _| k.starts_with("file:"));
            self.files = None;
            self.activity_turn = None;
            self.memory_adding = false;
            self.memory_edit = None;
            self.settings = None;
        }
        self.active = Some(id.into());
        self.last_active = Some(id.into());
        self.ensure_chat_for(id, cx);
        self.reload_files(id, cx);
        cx.emit(TabOpened(id.into()));
        self.focus_active(window, cx);
        if let Some(session) = self.single_chat(id).map(|v| v.read(cx).summary.id) {
            self.thread_seen(session, cx);
        }
        self.save(cx);
    }
    pub fn focus_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_none()
            && let Some(chat) = self.chat()
        {
            window.focus(&chat.read(cx).input.focus_handle(cx), cx);
        } else {
            window.focus(&self.settings_focus, cx);
        }
    }
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.save_open_file(cx);
        self.pause_changes(cx);
        self.hide_html(cx);
        if self.active.take().is_some() {
            self.details.update(cx, |details, cx| details.reset(cx));
            self.settings = None;
            self.picker = None;
            self.save(cx);
        }
    }
    /// Escape on the thread page of the Mono view closes it (10.3). The settings modal and the
    /// other overlays take the key first (`dismiss_settings`).
    pub fn dismiss_thread(&mut self, cx: &mut Context<Self>) -> bool {
        if self.settings.is_some() || self.open_thread_id().is_none() {
            return false;
        }
        self.close_thread_page(cx);
        true
    }
    pub fn dismiss_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.picker.take().is_some() || self.menu.take().is_some() {
            cx.notify();
            return true;
        }
        // The Run dialog is a window-level modal, so Escape reaches it here: the Workspace
        // binding runs before any key handler of the dialog itself.
        if self.wf_gate_shown() {
            self.wf_gate_close(cx);
            if let Some(chat) = self.chat() {
                window.focus(&chat.read(cx).input.focus_handle(cx), cx);
            }
            return true;
        }
        // Escape on a step's session shown beside the canvas closes it, back to the inspector.
        if self.run_session_open() {
            self.run_close_session(cx);
            return true;
        }
        // Escape on a review cancels it, back to the board.
        if self.wf_review_open() {
            self.wf_review_cancel(cx);
            return true;
        }
        // Escape on the workflow board asks what to do with unsaved edits, like Back does.
        if self.wf_board_open() {
            self.wf_board_back(cx);
            return true;
        }
        if self.settings.take().is_none() {
            return false;
        }
        self.save_open_file(cx);
        if let Some(chat) = self.chat() {
            window.focus(&chat.read(cx).input.focus_handle(cx), cx);
        }
        cx.notify();
        true
    }
    pub fn create(&mut self, projects: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.create_typed(projects, self.prefs.mono_new_chat_type, window, cx);
    }
    /// `create` with the Mono's chat type, fixed from now on (V1).
    pub fn create_typed(
        &mut self,
        projects: Vec<String>,
        chat_type: ChatType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.roster.create_with(projects, chat_type).id.clone();
        self.show_new(&id, window, cx);
    }
    /// A Mono just added to the roster: save, open it on its General settings.
    fn show_new(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        self.open(id, window, cx);
        self.settings = Some(SettingsSection::General);
        self.note_settings_model(cx);
        window.focus(&self.settings_focus, cx);
        self.changed(cx);
    }
    fn reload_files(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.active.as_deref() != Some(id) {
            return;
        }
        self.file_load_revision += 1;
        let revision = self.file_load_revision;
        let Some(mono) = self.roster.get(id).cloned() else {
            return;
        };
        let root = self.root.clone();
        let id = id.to_string();
        let work = cx.background_executor().spawn(async move {
            Ok::<_, String>((
                mono::load_files(&root, &mono)?,
                habits::load(&root, &mono.id)?,
            ))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.active.as_deref() == Some(&id) && this.file_load_revision == revision {
                    match result {
                        Ok((files, habits)) => {
                            this.files = Some(files);
                            this.habits = habits;
                            // The app's own workflows.* actions save through here too.
                            if this.workflows_requested() {
                                this.refresh_workflows(cx);
                            }
                        }
                        Err(error) => this.error = Some(error),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub fn rail(&mut self, project: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        self.rail_impl(project, false, false, cx)
    }
    /// Original navigation lists every Mono, before the projects; the inset
    /// layout continues to list only the current project's Monos.
    pub fn project_navigation_rail(&mut self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        self.rail_impl(None, true, compact, cx)
    }
    fn rail_impl(
        &mut self,
        project: Option<String>,
        original: bool,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.prefs.monos {
            return div().into_any_element();
        }
        let roster: Vec<_> = self
            .roster
            .monos
            .iter()
            .filter(|m| !m.hidden && project.as_ref().is_none_or(|p| m.works_on(p)))
            .cloned()
            .collect();
        self.rail_ids = roster.iter().map(|m| m.id.clone()).collect();
        let hidden = self.hidden_group(project.as_ref(), compact, cx);
        for mono in &roster {
            self.rail_bounds.entry(mono.id.clone()).or_default();
        }
        let count = roster.len();
        let has = count > 0;
        // The Chief heads every Monos rail, whether it lists every Mono or only one project's,
        // above its own divider.
        let chief = self.chief_rail_entry(original, compact, cx);
        if original && !has && compact && chief.is_none() {
            return div().into_any_element();
        }
        let add_project = project.clone();
        let heading = if original {
            div()
                .h(px(30.))
                .pl(px(10.))
                .pr_3()
                .pt_1()
                .pb(px(6.))
                .flex()
                .items_center()
                .gap_1()
                .when(compact, |d| d.px(px(14.)))
                .when(!compact, |d| {
                    d.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .px_1()
                            .text_size(px(12.))
                            .line_height(px(20.))
                            .text_color(content(0.5))
                            .child("Monos"),
                    )
                })
        } else {
            section_label("Monos")
        }
        .when(has, |d| {
            d.child(
                icon_button("new-mono", "New mono", "plus")
                    .debug_selector(|| "sidebar-mono-button".into())
                    .size(px(20.))
                    // Centred on the sidebar's trailing column, with the
                    // session filter and the navigation hints and counts.
                    .when(!original, |d| d.mr(px(-3.)))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.create(add_project.clone().into_iter().collect(), w, cx)
                    })),
            )
        });
        div()
            .when(!original, |d| d.px_2().pb_3())
            .when(original && !compact, |d| d.pb_2())
            .when(compact, |d| {
                d.w_full().flex().flex_col().items_center().gap(px(6.))
            })
            .when(!compact, |d| d.child(heading))
            .children(chief)
            .when(!has, |d| {
                d.child(
                    div()
                        .id("new-mono-row")
                        .debug_selector(|| "new-mono".into())
                        .role(Role::Button)
                        .aria_label("New mono")
                        .h(px(32.))
                        .when(original, |d| {
                            d.ml(px(6.)).mr_2().font_weight(gpui::FontWeight::MEDIUM)
                        })
                        .px_2()
                        .rounded_md()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(14.))
                        .text_color(content(0.5))
                        .hover(|s| s.bg(content(0.1)).text_color(content(1.)))
                        .child(icon("plus", 16.))
                        .child("New mono")
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.create(project.clone().into_iter().collect(), w, cx)
                        })),
                )
            })
            .children(roster.into_iter().enumerate().map(|(index, mono)| {
                let active = self.active.as_deref() == Some(&mono.id);
                // One summary for both chat types (V3): a Single Mono's is its permanent
                // thread's, with today's numbers; a Threads Mono's comes from its counts.
                // Like MonoRailSection, an open Single Mono has already been seen. Activity
                // belongs on the mascot, rather than an idle dot at the end of every row.
                let summary = self.mono_summary(&mono, cx);
                let (state, unread) = (summary.state, summary.unread);
                let threads_mono = mono.chat_type == ChatType::Threads;
                let (running, needs_input) = (summary.running, summary.needs_input > 0);
                // One marker by priority waiting > failed > limit > unread (10.5): a thread
                // stopped by a usage limit is not a question.
                let attention = summary.attention;
                let label = rail_label(&mono.label(), state, unread, attention, threads_mono);
                let id = mono.id.clone();
                let options = id.clone();
                let context = id.clone();
                let drag = id.clone();
                let slot = self.rail_bounds[&id].clone();
                div()
                    .id(SharedString::from(format!("mono-rail-{id}")))
                    .debug_selector({
                        let id = id.clone();
                        move || format!("mono-rail-{id}")
                    })
                    .group("mono-rail-row")
                    .role(Role::Button)
                    .aria_label(label)
                    .h(px(32.))
                    .when(original && !compact, |d| d.ml(px(6.)).mr_2())
                    .when(original && !compact && index + 1 < count, |d| d.mb_px())
                    .when(compact, |d| d.w(px(32.)))
                    .px_2()
                    .rounded_md()
                    .relative()
                    .flex()
                    .items_center()
                    .gap_2()
                    .opacity(if active { 1. } else { 0.65 })
                    .when(active, |d| d.bg(content(0.1)))
                    .hover(|s| s.bg(content(0.08)).opacity(1.))
                    .child(
                        div()
                            .size(px(16.))
                            .relative()
                            .flex_shrink_0()
                            .child(avatar::avatar(&mono.mascot, mono.color, state, 16., true))
                            .when(original, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .right(px(-2.))
                                        .top(px(-2.))
                                        .size(px(6.))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(rgb(crate::right_panel::BACKGROUND_BASE))
                                        .bg(if state == "working" {
                                            rgb(mono.color).into()
                                        } else if state == "needs-you" {
                                            accent_color()
                                        } else {
                                            content(0.3)
                                        }),
                                )
                            }),
                    )
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(unread > 0, |d| d.pr(px(24.)))
                                .group_hover("mono-rail-row", |s| s.pr(px(24.)))
                                .text_size(px(14.))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(mono.label()),
                        )
                    })
                    .when(threads_mono && !compact && running > 0, |d| {
                        d.child(
                            div()
                                .debug_selector({
                                    let id = mono.id.clone();
                                    move || format!("mono-rail-running-{id}")
                                })
                                .flex_shrink_0()
                                .text_size(px(11.))
                                .text_color(rgb(mono.color))
                                .child(format!("{running} running")),
                        )
                    })
                    .when(threads_mono && !compact && needs_input, |d| {
                        d.child(
                            div()
                                .debug_selector({
                                    let id = mono.id.clone();
                                    move || format!("mono-rail-needs-input-{id}")
                                })
                                .flex_shrink_0()
                                .size(px(8.))
                                .rounded_full()
                                .bg(accent_color()),
                        )
                    })
                    .when(
                        threads_mono && !compact && (attention == "failed" || attention == "limit"),
                        |d| {
                            d.child(
                                div()
                                    .debug_selector({
                                        let id = mono.id.clone();
                                        move || format!("mono-rail-{attention}-{id}")
                                    })
                                    .flex_shrink_0()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(if attention == "failed" {
                                        danger_color()
                                    } else {
                                        warning_color()
                                    }),
                            )
                        },
                    )
                    .when(
                        unread > 0
                            && !compact
                            && !(threads_mono
                                && matches!(attention, "waiting" | "failed" | "limit")),
                        |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .right_1()
                                    .top(px(4.))
                                    .size(px(24.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .group_hover("mono-rail-row", |s| s.invisible())
                                    .child(
                                        div()
                                            .debug_selector({
                                                let id = mono.id.clone();
                                                move || format!("mono-rail-unread-{id}")
                                            })
                                            .when(!original, |d| d.size(px(6.)))
                                            .when(original, |d| {
                                                d.h(px(16.))
                                                    .min_w(px(16.))
                                                    .px_1()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(10.))
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(rgb(0xffffff))
                                                    .child(if unread > 99 {
                                                        "99+".into()
                                                    } else {
                                                        unread.to_string()
                                                    })
                                            })
                                            .rounded_full()
                                            .bg(accent_color()),
                                    ),
                            )
                        },
                    )
                    .when(!compact, |d| {
                        d.child(
                            div()
                                .absolute()
                                .right_1()
                                .top(px(4.))
                                .invisible()
                                .group_hover("mono-rail-row", |s| s.visible())
                                .child(
                                    icon_button("mono-options", "Mono options", "more-horizontal")
                                        .debug_selector({
                                            let id = mono.id.clone();
                                            move || format!("mono-rail-options-{id}")
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation()
                                        })
                                        .on_click(cx.listener(move |this, _, w, cx| {
                                            cx.stop_propagation();
                                            this.open_options(&options, None, w, cx);
                                        })),
                                ),
                        )
                    })
                    .child(slot.probe())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if std::mem::take(&mut this.skip_click) {
                            return;
                        }
                        this.open(&id, w, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, w, cx| {
                            this.open_options(&context, Some(event.position), w, cx)
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &gpui::MouseDownEvent, _, _| {
                            this.skip_click = false;
                            this.drag = Some((drag.clone(), event.position, None));
                        }),
                    )
            }))
            .children(hidden)
            // MonoRailSection owns its menu and background dialog; the Mono
            // view paints them instead while it is open.
            .when(self.current().is_none(), |d| {
                d.children(self.options_surface(cx))
                    .children(self.background_modal())
                    .children(self.clone_modal(None, cx))
            })
            .into_any_element()
    }
    /// The "Hidden" group under the rail: the way back to a Mono that is hidden from the
    /// sidebar and the dock, so it can be opened and shown again from its settings.
    pub fn hidden_group(
        &mut self,
        project: Option<&String>,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let hidden: Vec<Mono> = self
            .roster
            .monos
            .iter()
            .filter(|m| m.hidden && project.is_none_or(|p| m.works_on(p)))
            .cloned()
            .collect();
        if compact || hidden.is_empty() {
            return None;
        }
        let open = self.hidden_open;
        let row = |id: String, label: String| {
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .role(Role::Button)
                .aria_label(label.clone())
                .h(px(28.))
                .px_2()
                .ml(px(6.))
                .mr_2()
                .rounded_md()
                .flex()
                .items_center()
                .text_size(px(13.))
                .text_color(content(0.5))
                .hover(|s| s.bg(content(0.08)).text_color(content(1.)))
                .child(label)
        };
        Some(
            div()
                .child(
                    row(
                        "mono-hidden-toggle".into(),
                        format!("Hidden ({})", hidden.len()),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hidden_open = !this.hidden_open;
                        cx.notify();
                    })),
                )
                .children(open.then(|| {
                    div().children(hidden.into_iter().map(|mono| {
                        let id = mono.id.clone();
                        row(format!("mono-hidden-{id}"), mono.label())
                            .pl_4()
                            .on_click(cx.listener(move |this, _, w, cx| this.open(&id, w, cx)))
                    }))
                }))
                .into_any_element(),
        )
    }
    pub fn title_tab(&self, id: &str, width: f32, cx: &Context<Self>) -> Option<AnyElement> {
        self.identity_for(id).map(|mono| {
            let id = mono.id.clone();
            let close = id.clone();
            let active = self.active.as_deref() == Some(&id);
            let selector = format!("mono-title-tab-{id}");
            let group: SharedString = selector.clone().into();
            div()
                .id(SharedString::from(format!("mono-title-{id}")))
                .debug_selector(move || selector.clone())
                .role(Role::Tab)
                .aria_label(mono.label())
                .aria_selected(active)
                .h(px(TITLE_BAR_HEIGHT))
                .w(px(width))
                .flex_shrink_0()
                .relative()
                .flex()
                .items_center()
                .group(group.clone())
                .child(
                    title_tab_plate(active, false)
                        .w_full()
                        .min_w_0()
                        .pr_7()
                        .gap(px(crate::tab_tile::TAB_TILE_GAP))
                        .group_hover(group.clone(), move |s| {
                            s.opacity(1.).bg(title_tab_fill(active, true))
                        })
                        .child(crate::tab_tile::mark_tile(
                            &crate::tab_tile::TAB_TILE,
                            crate::tab_tile::Face::Neutral,
                            avatar::avatar(&mono.mascot, mono.color, "idle", 14., true),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(px(20.))
                                .text_size(px(TITLE_TAB_TEXT_SIZE))
                                .text_color(content(if active { 1. } else { 0.5 }))
                                .group_hover(group.clone(), |s| s.text_color(content(1.)))
                                .child(crate::tab_label::tab_label(mono.label())),
                        ),
                )
                .child(
                    div()
                        .id("close-mono-tab")
                        .debug_selector(|| "close-mono-tab-button".into())
                        .role(Role::Button)
                        .aria_label("Close Mono tab")
                        .absolute()
                        .right_1()
                        .top(px(10.))
                        .size(px(20.))
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .opacity(0.)
                        .group_hover(group, |s| s.opacity(1.))
                        .hover(|s| s.bg(content(0.1)))
                        .child(icon("close", 12.))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let owner = this.owner.clone();
                            let close = close.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = owner.close_mono_tab(&close, window, cx);
                            });
                        })),
                )
                .on_mouse_up(
                    MouseButton::Middle,
                    cx.listener({
                        let id = id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            let owner = this.owner.clone();
                            let id = id.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = owner.close_mono_tab(&id, window, cx);
                            });
                        }
                    }),
                )
                .on_click(cx.listener(move |this, _, w, cx| {
                    let owner = this.owner.clone();
                    let id = id.clone();
                    w.defer(cx, move |w, cx| {
                        let _ = owner.click_mono_tab(&id, w, cx);
                    });
                }))
                .into_any_element()
        })
    }
}
impl gpui::Render for Monos {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        self.watch_accounts(cx);
        self.hide_html(cx);
        if self.chief_active() {
            return self.chief_view(cx);
        }
        let Some(mono) = self.current().cloned() else {
            return div().into_any_element();
        };
        self.ensure_changes_summary(&mono, cx);
        if self
            .roster
            .monos
            .iter()
            .any(|m| m.chat_type == ChatType::Threads)
        {
            let this = cx.entity();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| {
                    this.apply_pending_thread_route(cx);
                    this.sync_shown_threads(cx);
                })
            });
        }
        let bg = self
            .backgrounds
            .entry(mono.id.clone())
            .or_insert_with(|| cx.new(|_| crate::project_background::ProjectBackground::default()))
            .clone();
        let empty = self.chat().is_none_or(|v| !v.read(cx).summary.has_messages);
        bg.update(cx, |bg, cx| {
            bg.configure(mono.background.clone(), empty, None, cx)
        });
        div()
            .size_full()
            .min_w_0()
            .flex()
            .relative()
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape"
                    && this.settings.is_some()
                    && this.picker.is_none()
                    && this.menu.is_none()
                {
                    this.save_open_file(cx);
                    this.settings = None;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .capture_any_mouse_down(|_, window, _| {
                #[cfg(target_os = "macos")]
                crate::traffic_lights::focus_content(window);
                #[cfg(not(target_os = "macos"))]
                let _ = window;
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .relative()
                    .child(bg)
                    .children(
                        self.attention_views(&mono.id, cx)
                            .into_iter()
                            .map(|view| view.update(cx, |v, cx| v.mono_attention(window, cx))),
                    )
                    .map(|d| {
                        if mono.chat_type == ChatType::Threads {
                            d.child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .child(self.channel_panel(&mono.id, cx)),
                            )
                        } else if self.floating_shows(&mono.id, cx) {
                            d.child(self.floating_placeholder(&mono, cx))
                        } else if let Some(chat) = self.chat() {
                            d.child(div().flex_1().min_h_0().child(chat))
                        } else {
                            d
                        }
                    })
                    .when(!self.original_chrome, |d| d.child(self.topbar(&mono, cx))),
            )
            .children(self.settings_modal(&mono, window, cx))
            .children(self.reset_modal(window, cx))
            .children(self.clone_modal(Some(window), cx))
            .children(self.emoji_select_popover(cx))
            .children(self.browser_select_popover(cx))
            .children(self.picker_surface(cx))
            .children(self.options_surface(cx))
            .children(self.background_modal())
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, _| {
                if let Some((_, start, over)) = &mut this.drag
                    && (event.position - *start).magnitude() > 5.
                {
                    this.skip_click = true;
                    *over = this.rail_bounds.iter().find_map(|(id, s)| {
                        s.get()
                            .filter(|b| b.contains(&event.position))
                            .map(|_| id.clone())
                    });
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.finish_reorder(cx);
                }),
            )
            .into_any_element()
    }
}

/// A queued report keeps only the status line of a failed turn, never the reply text
/// that `external_outcome` appends after it.
pub fn report_error(status_and_text: &str) -> String {
    status_and_text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod rail_label_tests {
    use super::rail_label;

    #[test]
    fn a_single_monos_label_never_names_a_limit_or_failure() {
        assert_eq!(rail_label("Mira", "idle", 0, "limit", false), "Mira, idle");
        assert_eq!(rail_label("Mira", "idle", 0, "failed", false), "Mira, idle");
        assert_eq!(
            rail_label("Mira", "idle", 2, "failed", false),
            "Mira, idle, 2 new replies"
        );
        assert_eq!(
            rail_label("Mira", "idle", 1, "unread", false),
            "Mira, idle, 1 new reply"
        );
    }

    #[test]
    fn a_threads_monos_label_names_a_limit_or_failure() {
        assert_eq!(
            rail_label("Mira", "idle", 0, "limit", true),
            "Mira, idle, limit"
        );
        assert_eq!(
            rail_label("Mira", "idle", 3, "failed", true),
            "Mira, idle, failed"
        );
        assert_eq!(rail_label("Mira", "idle", 0, "", true), "Mira, idle");
    }
}
