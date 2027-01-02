//! Mono workspaces: one runtime per identity, shared by the rail, title tabs,
//! overview, settings and floating windows.
pub mod ask_sweep;
pub use zptah_base::avatar;
pub mod ardia_profiles_page;
pub mod browser_approval;
pub mod browser_ardia;
pub mod browser_sites;
pub mod browser_trusted;
pub mod browser_ui;
pub mod cards;
mod changes;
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
mod action_log_ui;
mod board_ui;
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
mod playbook_ui;
mod profile_access;
mod quick_actions_ui;
pub mod reset;
pub mod scheduler;
mod search;
pub mod settings_pages;
pub mod shell_access;
#[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
mod status;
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
    mobile::queue,
    mono::{
        self, Message, Mono, Roster,
        files::AgentFiles,
        habits::{self, Habit},
    },
    provider::Kind,
    slack,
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
pub use host::{CLOUD_ACCOUNT_NEEDS_TOKEN, workflow_account_check};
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
    counts: (usize, usize, usize, usize, usize),
}
pub struct RunningHabit {
    pub mono: String,
    pub habit: String,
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
    pub chats: HashMap<String, Entity<Conversation>>,
    bridge: Option<mono::bridge::Server>,
    observations: Vec<Subscription>,
    _bridge_task: Option<gpui::Task<()>>,
    _clock: Option<gpui::Task<()>>,
    writes: Option<gpui::Task<()>>,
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
    /// The Dot section each open chat was configured with.
    dot_rules_applied: HashMap<String, Option<String>>,
    slack: std::cell::OnceCell<slack::watch::Shared>,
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
    pub settings: Option<SettingsSection>,
    settings_focus: gpui::FocusHandle,
    pub fields: HashMap<String, Entity<Input>>,
    memory_edit: Option<String>,
    pub memory_adding: bool,
    memory_pending: HashSet<String>,
    /// How often each fact of the open Mono's memory was recalled (`memory::facts`).
    pub memory_uses: mono::memory::facts::Uses,
    board: board_ui::BoardUi,
    action_log: action_log_ui::ActionLogUi,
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
    dot_anchor: AnchorSlot,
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
    completion_work: HashSet<(String, host::Batch)>,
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
    pub inflight: HashMap<String, Message>,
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
    pub routes: HashMap<String, crate::conversation::MonoRoute>,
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
    /// The audit row of each running call that changes something, written when it finishes
    /// (`mono::action_log`).
    audit_drafts: HashMap<(i64, String), monocode_core::mono::action_log::Entry>,
    quick_error: Option<String>,
    /// Settings > Actions: the action being edited (`None`: a new one).
    quick_editing: Option<String>,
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
            dot_rules_applied: HashMap::new(),
            slack: std::cell::OnceCell::new(),
            chief_card_errors: HashMap::new(),
            chief_editors: HashMap::new(),
            chief_notified: HashSet::new(),
            chief_starting: HashSet::new(),
            work: work::Cache::default(),
            roster_failed: roster_error.is_some(),
            error: roster_error,
            reset: None,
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
            settings: None,
            settings_focus: cx.focus_handle(),
            fields: HashMap::new(),
            memory_edit: None,
            memory_adding: false,
            memory_pending: HashSet::new(),
            memory_uses: Default::default(),
            board: board_ui::BoardUi::default(),
            action_log: action_log_ui::ActionLogUi::default(),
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
            dot_anchor: AnchorSlot::default(),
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
            audit_drafts: HashMap::new(),
            quick_editing: None,
            quick_error: None,
            workflow_signals: signals.clone(),
            workflows: crate::workflows::WorkflowRunner::new(signals),
            workflows_entity: None,
            last_active: active.clone(),
            workflow_dir,
            wf: Default::default(),
            today: Default::default(),
        };
        this.watch_emoji_library(cx);
        this.sweep_asks(cx);
        this.browser_sites_load();
        this.browser_trusted_load();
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
            || self.roster.of_session(id).is_some()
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
    /// Every session a Mono started or was given to follow, with the Monos that list it: those
    /// that have not dismissed it first, then the roster's order.
    pub fn started_sessions(&self) -> HashMap<i64, Vec<&str>> {
        let mut started: HashMap<i64, Vec<&str>> = HashMap::new();
        for dismissed in [false, true] {
            for mono in &self.roster.monos {
                for launch in mono.launches.iter().filter(|l| l.dismissed == dismissed) {
                    let owners = started.entry(launch.session_id).or_default();
                    if !owners.contains(&mono.id.as_str()) {
                        owners.push(&mono.id);
                    }
                }
            }
        }
        started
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
        let counts = self.current().map_or((0, 0, 0, 0, 0), |mono| {
            (
                self.board.open_count(&mono.id),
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
        self.chats.get(id).cloned()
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
        self.chats.get(id).cloned()
    }
    /// A phone's message to a Mono, queued as one typed in its chat.
    pub fn mobile_send(
        &mut self,
        id: &str,
        text: String,
        attachments: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.send_as_user(id, text, attachments, cx).map(|_| ())
    }
    /// Mono `id`'s outbox as a paired device sees it. As in the desktop's chat, the app's own
    /// messages show only once they failed, and Retry (send) and Discard (remove) are
    /// offered only on a failed message.
    pub fn mobile_queue(&self, id: &str, cx: &gpui::App) -> queue::Queue {
        let Some(mono) = self.roster.get(id) else {
            return queue::Queue::default();
        };
        let delivered = self.chats.get(id).map(|v| v.read(cx).mono_delivered());
        let inflight = self.inflight.get(id).map(|m| m.id.as_str());
        let items = mono
            .outbox
            .iter()
            .filter(|m| !delivered.is_some_and(|d| d.contains(&m.id)))
            .filter(|m| !m.internal || m.error.is_some())
            .map(|message| {
                let text = if message.internal {
                    "Completion update".to_owned()
                } else {
                    message.text.clone()
                };
                let sending = inflight == Some(message.id.as_str());
                let failed = message.error.is_some();
                queue::Item {
                    id: message.id.clone(),
                    version: queue::version(&text, &message.attachments, None),
                    text,
                    attachments: message.attachments.iter().map(queue::attachment).collect(),
                    mode: None,
                    internal: message.internal,
                    failed,
                    sending,
                    can_edit: false,
                    can_remove: failed && !sending,
                    can_send: failed && !sending,
                }
            })
            .collect();
        queue::Queue {
            paused: false,
            items,
        }
    }
    /// A paired device's Retry or Discard of `message`, which it saw as `version`.
    pub fn mobile_queue_action(
        &mut self,
        id: &str,
        message: &str,
        version: &str,
        action: queue::Action,
        cx: &mut Context<Self>,
    ) -> queue::Outcome {
        // A turn that just failed reaches the outbox here before the judging reads it.
        if self.apply_failures(id, cx) {
            self.save(cx);
            self.configure_chat(id, cx);
        }
        let delivered = self.inflight.get(id).is_some_and(|m| m.id == message)
            || self
                .chats
                .get(id)
                .is_some_and(|v| v.read(cx).mono_delivered().contains(message))
            || self
                .roster
                .get(id)
                .and_then(|m| m.session_id)
                .is_some_and(|session| {
                    locked(&self.store).is_ok_and(|store| {
                        store
                            .setting(&format!("mono-delivered:{session}:{message}"))
                            .is_ok_and(|marker| marker.is_some())
                    })
                });
        if delivered {
            return queue::Outcome::AlreadySent;
        }
        let items = self.mobile_queue(id, cx).items;
        let outcome = queue::judge(items.iter().find(|i| i.id == message), version, &action);
        if outcome == queue::Outcome::Done {
            // An open chat is what takes a retried message.
            self.ensure_chat(id, cx);
            self.queue_changed(id, message, action == queue::Action::Remove, cx);
        }
        outcome
    }
    /// A message from outside the app (a Slack reply in a thread the Mono watches), queued in
    /// Mono `id`'s chat as an app message. The outbox is saved, so it survives a restart.
    pub fn deliver_external(
        &mut self,
        id: &str,
        text: String,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.enqueue(id, text, Vec::new(), true, cx)
            .map(drop)
            .ok_or_else(|| "Mono is no longer available".to_owned())
    }
    /// Queues `text` in Mono `id`'s chat as the user's message; the id of the message.
    pub(crate) fn send_as_user(
        &mut self,
        id: &str,
        text: String,
        attachments: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        // A paired device sends a clicked choice as plain text. While the chat is not loaded it
        // can not be told, so the text does not count as typed.
        let offered = self.chats.get(id).is_none_or(|chat| {
            let chat = chat.read(cx);
            !chat.history_ready() || mono::cards::was_offered(chat.mono_rows(cx), &text)
        });
        let prefix = if offered { mono::CHOICE_ID } else { "" };
        let message_id = format!("{prefix}{}", mono::new_id());
        self.send_as_user_with(id, message_id, text, attachments, cx)
    }
    /// [`Self::send_as_user`] under a message id the caller chose.
    pub(crate) fn send_as_user_with(
        &mut self,
        id: &str,
        message_id: String,
        text: String,
        attachments: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        if self.roster.get(id).is_none() {
            return Err("Mono is no longer available".into());
        }
        // The phone has no Retry button: a message it sends behind one that failed is the
        // user going on, so the failed ones are tried again first, in order. Left failed, they
        // would hold this one back with nothing on the phone saying so.
        if self.apply_failures(id, cx) {
            self.save(cx);
        }
        self.retry_held(id);
        self.ensure_chat(id, cx);
        self.enqueue_with(id, message_id, text, attachments, false, cx)
            .ok_or_else(|| "Mono is no longer available".into())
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
        // A chat still loading has not applied its saved model and account: that is no route to
        // compare against, and the load itself must not look like a change.
        let Some(route) = self.chats.get(id).and_then(|v| v.read(cx).mono_route()) else {
            return;
        };
        // A turn that just failed reaches the outbox only here or in `dispatch`: read it first,
        // so a message that failed on the old route is retried on the new one.
        let failed = self.apply_failures(id, cx);
        let changed = self
            .routes
            .insert(id.to_owned(), route.clone())
            .is_some_and(|before| before != route);
        if (changed && self.retry_held(id)) || failed {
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
        let previous = self.writes.take();
        self.writes = Some(cx.spawn(async move |this, cx| {
            if let Some(previous) = previous {
                previous.await;
            }
            let work = cx.background_executor().spawn(async move {
                let db = locked(&store)?;
                roster.save(&db)
            });
            let result = work.await;
            let _ = written.send(result.clone()).await;
            let _ = this.update(cx, |this, cx| match result {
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
            });
        }));
        self.changed(cx);
        outcome
    }
    pub fn ensure_chat(&mut self, id: &str, cx: &mut Context<Self>) {
        // A reset is deleting the conversation this would open; it makes the
        // fresh chat itself, and a failed one opens the kept chat again.
        if self.resetting(id)
            || self.chats.contains_key(id)
            || !self.loading_chats.insert(id.into())
        {
            return;
        }
        let Some(mono) = self.roster.get(id).cloned() else {
            return;
        };
        let store = self.store.clone();
        let prefs = self.prefs.clone();
        let id = id.to_string();
        let expected = mono.session_id;
        let work = cx.background_executor().spawn(async move {
            let db = locked(&store)?;
            if let Some(missing) = &mono.unavailable_session {
                return Err(format!("This Mono's saved conversation ({missing}) is unavailable. Its identity and history have been preserved."));
            }
            if let Some(session) = mono.session_id {
                let summary = db.mono_session(session)?
                    .ok_or("This Mono's saved conversation is unavailable. Reset its conversation explicitly to start a new one.")?;
                let delivered = mono
                    .outbox
                    .iter()
                    .filter(|q| {
                        db.setting(&format!("mono-delivered:{}:{}", summary.id, q.id))
                            .ok()
                            .flatten()
                            .is_some()
                    })
                    .map(|q| q.id.clone())
                    .collect::<Vec<_>>();
                return Ok::<_, String>((summary, None, delivered));
            }
            let home = std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .unwrap_or_else(|_| ".".into());
            let provider = prefs
                .default_provider
                .as_deref()
                .and_then(Kind::parse)
                .unwrap_or(Kind::Codex);
            // Always a chat: the app drives this session, whatever the surface preference.
            let mut summary = db.create(provider.id(), &home)?;
            summary.title = mono.label();
            db.title(summary.id, &summary.title)?;
            // A Mono's chat is conversation: it answers quickly at low effort
            // and hands heavy work to background sessions. Only new chats get
            // this; existing Monos keep whatever effort they already have.
            let settings = Settings {
                access: AccessMode::Auto,
                model: prefs.default_models.get(provider.id()).cloned(),
                effort: Some("low".into()),
                ..Default::default()
            };
            db.configure_agent(summary.id, provider.id(), &settings)?;
            Ok((summary, Some(settings), Vec::new()))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                this.loading_chats.remove(&id);
                // A reset started while this read the conversation it is
                // deleting: that one is not opened. Whoever resets opens the
                // fresh one, or the kept one if the reset fails.
                if expected.is_some()
                    && (this.resetting(&id)
                        || this.roster.get(&id).map(|m| m.session_id) != Some(expected))
                {
                    this.ensure_chat(&id, cx);
                    return;
                }
                let (summary, settings, delivered) = match result {
                    Ok(value) => value,
                    Err(e) => {
                        this.error = Some(e);
                        this.changed(cx);
                        return;
                    }
                };
                if !this.roster.hidden_sessions.contains(&summary.id) {
                    this.roster.hidden_sessions.push(summary.id);
                }
                let Some(mono) = this.roster.get_mut(&id) else {
                    return;
                };
                mono.session_id = Some(summary.id);
                mono.outbox.retain(|q| !delivered.contains(&q.id));
                let mut mono = mono.clone();
                this.dress(&mut mono);
                let view = cx.new(|cx| Conversation::new(summary, this.store.clone(), cx));
                let root = this.root.clone();
                let env = this
                    .bridge
                    .as_ref()
                    .map(|b| b.environment(view.read(cx).summary.id))
                    .unwrap_or_default();
                view.update(cx, |view, cx| {
                    view.configure_mono(mono, root, env, cx);
                    if let Some(mut settings) = settings {
                        // A new chat was saved without an account. Keep the one
                        // Conversation::new chose (the project's choice, else the
                        // provider's default account): install_transfer marks the
                        // chat loaded, so load() would never apply it.
                        if settings.account.id == monocode_core::accounts::DEFAULT {
                            settings.account = view.settings.account.clone();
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
                this.push_emoji(&id, &view, cx);
                let source = id.clone();
                this.observations.push(cx.subscribe(
                    &view,
                    move |this, _, _: &crate::conversation::CompactRequested, cx| {
                        let _ = this.request_compact(&source, cx);
                    },
                ));
                this.observations.push(cx.subscribe(
                    &view,
                    |_, _, transfer: &zptah_base::response_actions::Transfer, cx| {
                        cx.emit(TransferRequested(transfer.clone()));
                    },
                ));
                let source = id.clone();
                this.observations.push(cx.subscribe(
                    &view,
                    move |this, _, event: &MonoSubmitted, cx| {
                        this.enqueue(
                            &source,
                            event.text.clone(),
                            event
                                .attachments
                                .iter()
                                .map(|p| p.to_string_lossy().to_string())
                                .collect(),
                            false,
                            cx,
                        );
                    },
                ));
                let source = id.clone();
                this.observations.push(cx.subscribe(
                    &view,
                    move |this, _, _: &SessionChanged, cx| {
                        this.chat_changed(&source, cx);
                    },
                ));
                let source = id.clone();
                this.observations.push(cx.subscribe(
                    &view,
                    move |this, _, resumed: &crate::conversation::UsageResumed, cx| {
                        let automatic = resumed.automatic;
                        let empty = this.roster.get(&source).is_none_or(|m| m.outbox.is_empty());
                        if empty {
                            this.enqueue(
                                &source,
                                "Continue from where you left off.".into(),
                                Vec::new(),
                                // Resumed by the app at the reset: not words the user wrote.
                                automatic,
                                cx,
                            );
                        } else {
                            if let Some(mono) = this.roster.get_mut(&source) {
                                for message in &mut mono.outbox {
                                    message.error = None;
                                }
                            }
                            this.save(cx);
                            this.configure_chat(&source, cx);
                        }
                    },
                ));
                let source = id.clone();
                this.observations
                    .push(cx.observe(&view, move |this, _, cx| {
                        if this.active.as_ref() == Some(&source) {
                            cx.notify();
                        }
                        this.route_observed(&source, cx);
                        this.dispatch(&source, cx);
                    }));
                let source = id.clone();
                this.observations.push(cx.subscribe(
                    &view,
                    move |this, _, event: &crate::conversation::MonoQueueChanged, cx| {
                        this.queue_changed(&source, &event.id, event.remove, cx)
                    },
                ));
                let transcript = view.read(cx).transcript.clone();
                let source = id.clone();
                this.observations.push(cx.subscribe(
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
                    },
                ));
                let source = id.clone();
                this.observations.push(cx.subscribe(
                    &transcript,
                    move |this, _, event: &cards::CardAction, cx| {
                        this.card_action(&source, &event.0, cx)
                    },
                ));
                this.browser_approval_attach(&id, &view, cx);
                this.chats.insert(id.clone(), view);
                this.browser_approval_refresh(&id, true, cx);
                // Settings may have opened before this chat existed: remember its model now.
                if this.settings.is_some() && this.active.as_deref() == Some(&id) {
                    this.note_settings_model(cx);
                }
                cx.emit(ChatOpened);
                this.chief_sync_cards(cx);
                if let Some(handle) = this.parent_window {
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
                this.save(cx);
                this.dispatch(&id, cx);
            });
        })
        .detach();
    }
    /// Retry clears a queued message's error; discard drops it.
    pub fn queue_changed(&mut self, source: &str, id: &str, remove: bool, cx: &mut Context<Self>) {
        if let Some(mono) = self.roster.get_mut(source) {
            if remove {
                mono.outbox.retain(|m| m.id != id);
                let inflight = self.inflight.get(source).map(|m| m.id.as_str());
                mono::peers::forget_discarded(mono, inflight);
            } else if let Some(message) = mono.outbox.iter_mut().find(|m| m.id == id) {
                message.error = None;
            }
        }
        if remove {
            self.chief_outbox_lost(id, "The message was discarded from the Mono's queue", cx);
        }
        self.save(cx);
        self.configure_chat(source, cx);
    }
    /// Adds to the copy a chat is configured with what its rules need and no Mono saves.
    fn dress(&self, mono: &mut Mono) {
        mono.chief_rules = self.chief_enabled();
        mono.dot_rules = self
            .with_slack(|state| slack::dot_guide::rules(state, mono.dot.as_deref()))
            .flatten();
    }
    /// Looks at the saved Slack state. The store is asked for its place only once.
    fn with_slack<T>(&self, look: impl FnOnce(&slack::watch::State) -> T) -> Option<T> {
        if self.slack.get().is_none() {
            let store = locked(&self.store).ok()?;
            let shared = slack::watch::Shared::for_store(&store).ok()?;
            let _ = self.slack.set(shared);
        }
        self.slack.get()?.read(look).ok()
    }
    /// The default Dot's name and every Dot's (id, name). `None` while there is none.
    fn dot_choices(&self) -> Option<(String, Vec<(String, String)>)> {
        self.with_slack(|state| {
            let default = state.default_dot()?.name.clone();
            let all = state.dots.iter().map(|d| (d.id.clone(), d.name.clone()));
            Some((default, all.collect()))
        })
        .flatten()
    }
    /// The owner changed a Dot in Settings: open chats whose rules name it follow. Cheap when
    /// nothing changed, so the app asks now and then.
    pub fn refresh_dot_rules(&mut self, cx: &mut Context<Self>) {
        let open: Vec<String> = self.chats.keys().cloned().collect();
        for id in open {
            let Some(dot) = self.roster.get(&id).map(|mono| mono.dot.clone()) else {
                continue;
            };
            let Some(now) = self.with_slack(|s| slack::dot_guide::rules(s, dot.as_deref())) else {
                return;
            };
            if self.dot_rules_applied.get(&id) != Some(&now) {
                self.dot_rules_applied.insert(id.clone(), now);
                self.configure_chat_with(&id, false, cx);
            }
        }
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
        if let (Some(mut mono), Some(view)) =
            (self.roster.get(id).cloned(), self.chats.get(id).cloned())
        {
            self.dress(&mut mono);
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
        // Most turns were not started by a peer message: nothing to route, nothing to compute.
        let is_peer = self
            .roster
            .get(id)
            .is_some_and(|m| m.peer_inbox.iter().any(|p| p.message_id == sent));
        if !is_peer {
            return;
        }
        let reply = self
            .chats
            .get(id)
            .map(|v| monocode_core::response::final_reply(v.read(cx).mono_rows(cx)))
            .unwrap_or_default();
        let routed =
            mono::peers::turn_finished(&mut self.roster, id, sent, requeued, &reply, outcome);
        if let Some((to, text, depth)) = routed {
            self.enqueue_peer(id, &to, text, depth, false, cx);
        } else {
            self.save(cx);
        }
    }
    /// Queues a message from another Mono in `to`'s chat and remembers it for the reply.
    pub(super) fn enqueue_peer(
        &mut self,
        from: &str,
        to: &str,
        text: String,
        depth: u8,
        notify_on_reply: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let mono = self.roster.get_mut(to)?;
        let message_id = mono::new_id();
        mono.peer_inbox.push(mono::peers::PeerMessage {
            message_id: message_id.clone(),
            from: from.to_owned(),
            depth,
            notify_on_reply,
        });
        mono.outbox.push(Message {
            id: message_id.clone(),
            text,
            sent_at: Some(monocode_core::time::now_ms()),
            internal: true,
            error: None,
            attachments: Vec::new(),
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
        if let Some(mono) = self.roster.get_mut(id) {
            mono.outbox.push(Message {
                id: message_id.clone(),
                text,
                sent_at: Some(monocode_core::time::now_ms()),
                internal,
                error: None,
                attachments,
            });
            self.save(cx);
            self.configure_chat(id, cx);
            self.dispatch(id, cx);
            return Some(message_id);
        }
        None
    }
    /// Moves the failures the chat has recorded into the outbox (each failed message keeps its
    /// error and holds the later ones back). They are taken from the chat, so applying them
    /// here and again in `dispatch` never doubles them. Whether the outbox changed; the caller
    /// saves.
    fn apply_failures(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let failures = self
            .chats
            .get(id)
            .cloned()
            .map(|view| view.update(cx, |view, _| view.mono_take_failures()))
            .unwrap_or_default();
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
    pub fn dispatch(&mut self, id: &str, cx: &mut Context<Self>) {
        let delivered = self
            .chats
            .get(id)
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

        if let Some(view) = self
            .chats
            .get(id)
            .cloned()
            .filter(|v| !self.failed_reports.contains(id) && v.read(cx).ready_for_external(cx))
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
                    if self.failed_reports.contains(id) {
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
                        self.report_failed(id);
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
        let Some(view) = self.chats.get(id).cloned() else {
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
        let Some(message) = self.next_message(id, busy) else {
            return;
        };
        if view.update(cx, |v, cx| v.mono_dispatch(&message, cx)) && !busy {
            self.inflight.insert(id.into(), message);
        }
    }
    /// The message `dispatch` sends next.
    pub fn next_message(&self, id: &str, busy: bool) -> Option<Message> {
        self.roster
            .get(id)
            .and_then(|m| {
                // A failed report waits for Retry or Discard without holding
                // back the user's messages; a failed user message still does.
                m.outbox.iter().find(|message| {
                    (!busy || !message.internal) && !(message.internal && message.error.is_some())
                })
            })
            .cloned()
            .filter(|m| m.error.is_none() && self.persisted_messages.contains(&m.id))
    }
    pub fn chat_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(view) = self.chats.get(id) else {
            return;
        };
        // The Mono's turn on a command the owner confirmed in the Chief is not the owner's own
        // turn: nothing notifies about it.
        let relay = self.chief_relay_of(id);
        let view = view.read(cx);
        let row_count = view.mono_rows(cx).len();
        let finished = !view.busy;
        let completion =
            (finished && self.inflight.contains_key(id) && relay.is_none()).then(|| {
                NotificationFinished {
                    summary: view.summary.clone(),
                    body: view.notification_reply_text(cx),
                    habit: false,
                    was_cancelled: view.notification_was_cancelled(),
                }
            });
        cx.emit(NotificationChanged);
        if let Some(completion) = completion {
            cx.emit(completion);
        }
        if self.active.as_deref() == Some(id)
            && let Some(mono) = self.roster.get_mut(id)
        {
            mono.seen_rows = row_count;
        }
        if finished {
            if let Some(mut sent) = self.inflight.remove(id) {
                let (ok, status) = self.chats[id].read(cx).external_outcome(cx);
                let sent_id = sent.id.clone();
                let stopped = status.starts_with("Stopped");
                let mut requeued = None;
                if let Some(proposal) = &relay {
                    let reply = self.chats[id].read(cx).chief_final_reply(cx);
                    self.chief_relay_ended(proposal, ok, &status, &reply, cx);
                }
                if !ok && !stopped {
                    if let Some(mono) = self.roster.get_mut(id) {
                        if let Some(queued) = mono.outbox.iter_mut().find(|m| m.id == sent.id) {
                            queued.error = Some(report_error(&status));
                            requeued = Some(queued.id.clone());
                        } else {
                            // A new id, still told apart when a reset drops such answers.
                            sent.id = profile_access::retry_id(&sent.id, mono::new_id());
                            sent.error = Some(report_error(&status));
                            requeued = Some(sent.id.clone());
                            mono.outbox.insert(0, sent);
                        }
                    }
                    self.save(cx);
                    self.configure_chat(id, cx);
                }
                let outcome = match (ok, stopped) {
                    (true, _) => mono::peers::Outcome::Replied,
                    (false, true) => mono::peers::Outcome::Stopped,
                    (false, false) => mono::peers::Outcome::Failed,
                };
                self.peer_turn_finished(id, &sent_id, requeued.as_deref(), outcome, cx);
            }
            self.check_completions(cx);
            self.reload_files(id, cx);
            self.ask_for_checkpoint(id, cx);
        }
        self.dispatch(id, cx);
        if finished {
            // After `dispatch`, which drops the delivered checkpoint request from the outbox.
            self.compact_finished(id, cx);
            self.run_pending_compact(id, false, cx);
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
            self.details.update(cx, |details, cx| details.reset(cx));
            self.fields.retain(|k, _| k.starts_with("file:"));
            // The Actions form and its error belong to the Mono they were opened for.
            self.quick_editing = None;
            self.quick_error = None;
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
        if let Some(view) = self.chats.get(id) {
            let count = view.read(cx).mono_rows(cx).len();
            if let Some(mono) = self.roster.get_mut(id) {
                mono.seen_rows = count;
            }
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
        let id = self.roster.create(projects).id.clone();
        self.save(cx);
        self.open(&id, window, cx);
        self.settings = Some(SettingsSection::General);
        self.note_settings_model(cx);
        window.focus(&self.settings_focus, cx);
        self.changed(cx);
    }
    pub fn reload_files(&mut self, id: &str, cx: &mut Context<Self>) {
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
                mono::memory::facts::track(&root, &mono.id, &mono::memory::date()),
            ))
        });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                if this.active.as_deref() == Some(&id) && this.file_load_revision == revision {
                    match result {
                        Ok((files, habits, uses)) => {
                            this.files = Some(files);
                            this.memory_uses = uses;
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
            .filter(|m| !m.hidden && project.as_ref().is_none_or(|p| m.listed_under(p)))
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
                let state = self
                    .chats
                    .get(&mono.id)
                    .map(|v| v.read(cx).mono_status())
                    .unwrap_or("idle");
                let unread = self
                    .chats
                    .get(&mono.id)
                    .map(|v| {
                        v.read(cx)
                            .mono_rows(cx)
                            .iter()
                            .skip(mono.seen_rows)
                            .filter(|r| {
                                r.role == "assistant" && r.first && !r.text.trim().is_empty()
                            })
                            .count()
                    })
                    .unwrap_or(0);
                // Like MonoRailSection, an open Mono has already been seen.
                // Activity belongs on the mascot, rather than an idle dot at
                // the end of every row.
                let unread = if active { 0 } else { unread };
                let label = if unread == 0 {
                    format!("{}, {state}", mono.label())
                } else {
                    format!(
                        "{}, {state}, {unread} new {}",
                        mono.label(),
                        if unread == 1 { "reply" } else { "replies" }
                    )
                };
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
                    .when(unread > 0 && !compact, |d| {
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
                    })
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
            .filter(|m| m.hidden && project.is_none_or(|p| m.listed_under(p)))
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
                        if self.floating_shows(&mono.id, cx) {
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
            .children(self.browser_new_profile_modal())
            .children(self.emoji_select_popover(cx))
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
