//! A Mono's Browser settings page: switch, Ardia readiness, the Ardia profile, the idle quit,
//! safety rules and the audit log. Design: `docs/superpowers/specs/2026-11-27-ardia-browser.md`.
//!
//! What a Mono keeps is `Mono::browser` in the roster (no secret). Anything that would run or
//! look up Ardia goes through [`BrowserOps`], which tests replace. The Ardia parts of the page
//! are in `browser_ardia.rs`.
use super::panels::{card, heading, switch_setting, switch_track};
use super::*;
use crate::ardia_profiles::ArdiaProfileOps;
use crate::cloud_dialog_ui::alert;
use gpui::{Div, Stateful};
use monocode_core::mono::browser::ProfileRef;
#[cfg(not(any(test, feature = "test-support")))]
use monocode_core::mono::browser::ardia;
use monocode_core::mono::browser::ardia::{ArdiaProfile, Readiness, Report};
use monocode_core::mono::browser::copy;
#[cfg(not(any(test, feature = "test-support")))]
use monocode_core::mono::browser::sites::rules;
use monocode_core::mono::browser::sites::rules::{ToolStatus, YtDlp};
use monocode_core::mono::browser::{self, AuditEntry, BrowserLevel, MonoBrowser, MonoBrowserStore};
use std::sync::Arc;

/// The trust levels a user can choose. `Ask every` and `Autonomous` are gone from the page; a
/// stored legacy level already reads as `Act for me`. `Full auto` is chosen only through the
/// warning below it ([`Monos::browser_set_trust`]).
/// One of a Mono's origin lists on its Browser page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OriginList {
    /// Never opened.
    Blocked,
    /// When any are listed, only these may be used (a restriction, nothing more).
    Allowed,
    /// Fully automatic: no approval card there except a payment (`trusted_sites`).
    Trusted,
}

impl OriginList {
    fn kind(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::Allowed => "allowed",
            Self::Trusted => "trusted",
        }
    }
    fn input_key(self) -> &'static str {
        match self {
            Self::Blocked => "browser-blocked-add",
            Self::Allowed => "browser-allowed-add",
            Self::Trusted => "browser-trusted-add",
        }
    }
    fn add_id(self) -> &'static str {
        match self {
            Self::Blocked => "mono-browser-blocked-add",
            Self::Allowed => "mono-browser-allowed-add",
            Self::Trusted => "mono-browser-trusted-add",
        }
    }
    fn note(self) -> &'static str {
        match self {
            Self::Blocked => {
                "Blocked origins: the Mono never opens these. Banking and payment sites are not blocked by default: zptah asks before a risky step there."
            }
            Self::Allowed => {
                "Allowed origins. When any are listed, only these may be used. This only limits where the Mono may go: it does not stop approval cards (see Trusted sites)."
            }
            Self::Trusted => TRUSTED_NOTE,
        }
    }
    fn of(self, b: &mut MonoBrowser) -> &mut Vec<String> {
        match self {
            Self::Blocked => &mut b.blocked_origins,
            Self::Allowed => &mut b.allowed_origins,
            Self::Trusted => &mut b.trusted_origins,
        }
    }
}

/// The note of a Mono's trusted sites card.
pub const TRUSTED_NOTE: &str = "Trusted sites (fully automatic): this Mono does every browser step on these without an approval card, including deleting, account-security changes, banking sites and steps that text on another site may be steering. A payment still asks you, and so do your own ask rules, the Mono asking you directly, saving a flow and a flow that also acts on a site you did not trust. Sites trusted for all Monos (Settings > Browser > Trusted sites) count too. Add only sites you fully trust.";

pub const CHOICES: [BrowserLevel; 3] = [
    BrowserLevel::ReadOnly,
    BrowserLevel::Act,
    BrowserLevel::FullAuto,
];

/// The label of a trust level, in the app language like the approval cards.
pub fn trust_label(trust: BrowserLevel, lang: copy::Lang) -> &'static str {
    match (trust, lang) {
        (BrowserLevel::ReadOnly, copy::Lang::En) => "Read only",
        (BrowserLevel::ReadOnly, copy::Lang::Vi) => "Chỉ đọc",
        (BrowserLevel::Act, copy::Lang::En) => "Act for me",
        (BrowserLevel::Act, copy::Lang::Vi) => "Làm giúp tôi",
        (BrowserLevel::FullAuto, copy::Lang::En) => "Full auto",
        (BrowserLevel::FullAuto, copy::Lang::Vi) => "Tự động hoàn toàn",
    }
}

/// Drops the Mono's gate (its browser was turned off or changed). It is the app's own state, so
/// this never touches the user's Ardia.
///
/// `end_sessions` also closes the tabs the Mono opened in Ardia: for a browser turned off, a new
/// profile or a removed Mono, never for an edit of the origin lists.
pub(super) fn stop_server(id: &str, end_sessions: bool) {
    let id = id.to_owned();
    std::thread::spawn(move || {
        let servers = browser::server::servers();
        servers.stop(&id);
        if end_sessions {
            servers.end_sessions(&id);
        }
    });
}

/// The selector id of a trust level's row (tests click it).
pub fn trust_selector(trust: BrowserLevel) -> &'static str {
    match trust {
        BrowserLevel::ReadOnly => "mono-browser-trust-read-only",
        BrowserLevel::Act => "mono-browser-trust-act",
        BrowserLevel::FullAuto => "mono-browser-trust-full-auto",
    }
}
const TRUST_SUBTITLE: &str =
    "How far this Mono may act in Ardia. Change it any time; it applies from the next message.";

/// One level of the trust selector: a radio dot, the level's name and what it means.
fn trust_row(trust: BrowserLevel, selected: bool, cx: &mut Context<Monos>) -> AnyElement {
    let selector = trust_selector(trust);
    div()
        .id(selector)
        .debug_selector(move || selector.into())
        .role(Role::RadioButton)
        .aria_label(trust_label(trust, copy::app_language()))
        .aria_selected(selected)
        .flex()
        .items_start()
        .gap_3()
        .px_3()
        .py_2()
        .cursor_pointer()
        .hover(|s| s.bg(content(0.04)))
        .on_click(cx.listener(move |this, _, _, cx| this.browser_set_trust(trust, cx)))
        .child(
            div()
                .mt(px(3.))
                .size(px(14.))
                .flex_shrink_0()
                .rounded_full()
                .border_1()
                .border_color(if selected {
                    accent_color()
                } else {
                    content(0.3)
                })
                .flex()
                .items_center()
                .justify_center()
                .when(selected, |d| {
                    d.child(div().size(px(8.)).rounded_full().bg(accent_color()))
                }),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .text_color(content(0.9))
                        .child(trust_label(trust, copy::app_language())),
                )
                .child(note(format!("{selector}-text"), trust.explanation(), 0.5)),
        )
        .into_any_element()
}

const AUDIT_ROWS: usize = 20;
pub(super) const SUBTITLE: &str = "Let this Mono use Ardia, with the sessions you are signed in to in the chosen Ardia profile. Off by default.";

/// What runs or looks up Ardia. The real one asks the process-wide Ardia controller; every method
/// except the lookups (`ardia_owned`, `ardia_can_launch`, `browser_working`) and `stop_browser` blocks on an `ardia` process, so the
/// page calls them off the UI thread.
pub trait BrowserOps: ArdiaProfileOps {
    /// The readiness of the Mono's profile (see `Controller::report`). Never launches Ardia.
    fn ardia_report(&self, profile: &str) -> Report;
    /// Starts a closed Ardia in the background. `Ok(true)`: zptah started it now.
    fn ardia_start(&self) -> Result<bool, Readiness>;
    /// Closes the session tabs and quits an Ardia that zptah started.
    fn ardia_quit(&self) -> Result<(), String>;
    /// Whether zptah may start and quit Ardia on this platform.
    fn ardia_can_launch(&self) -> bool;
    /// Whether zptah started the Ardia and it answered the last check. A lock lookup, safe on the UI thread.
    fn ardia_owned(&self) -> bool;
    /// The minutes of idleness after which zptah quits an Ardia it started (0 = never).
    fn ardia_set_idle_minutes(&self, minutes: u32);
    /// Whether a browser call of the conversation (the app session id) is running. A lock lookup,
    /// safe on the UI thread.
    fn browser_working(&self, conversation: i64) -> bool;
    /// Whether this system can send files to a page: there is a private folder for the copies of
    /// uploaded files (not Windows, and not Linux without `XDG_RUNTIME_DIR`). A cheap lookup, safe
    /// on the UI thread.
    fn uploads_available(&self) -> bool;
    /// Stop on the "Working in Ardia" row: ends the browser work of the conversation's turn.
    /// Non-blocking, safe on the UI thread.
    fn stop_browser(&self, mono_id: &str, conversation: i64);
    /// Whether `yt-dlp` is installed (runs `yt-dlp --version`: call it off the UI thread).
    fn site_tools(&self) -> ToolStatus {
        ToolStatus {
            ytdlp: YtDlp::Missing,
        }
    }
    /// Runs the check of a bundled site adapter on its public channel and records its health
    /// (a network read: call it off the UI thread).
    fn site_check(&self, _command: &str) -> Result<(), String> {
        Err("Checks are not available here.".into())
    }
}
#[cfg(not(any(test, feature = "test-support")))]
struct RealOps;
#[cfg(not(any(test, feature = "test-support")))]
impl ArdiaProfileOps for RealOps {
    fn ardia_profiles(&self) -> Result<Vec<ArdiaProfile>, Readiness> {
        ardia::controller().profiles()
    }
    fn ardia_create_profile(&self, name: &str) -> Result<ArdiaProfile, String> {
        ardia::controller().create_profile(name)
    }
    fn ardia_open(&self) -> Result<(), String> {
        ardia::platform::open_for_user()
    }
}
#[cfg(not(any(test, feature = "test-support")))]
impl BrowserOps for RealOps {
    fn ardia_report(&self, profile: &str) -> Report {
        ardia::controller().report(profile)
    }
    fn ardia_start(&self) -> Result<bool, Readiness> {
        ardia::controller().start_now()
    }
    fn ardia_quit(&self) -> Result<(), String> {
        ardia::controller().quit_now()
    }
    fn ardia_can_launch(&self) -> bool {
        ardia::controller().platform().can_launch()
    }
    fn ardia_owned(&self) -> bool {
        // Started by zptah and answering: a Quit on an Ardia that is not running does nothing.
        ardia::controller().owned_and_up()
    }
    fn ardia_set_idle_minutes(&self, minutes: u32) {
        ardia::controller().set_idle_minutes(minutes);
    }
    fn browser_working(&self, conversation: i64) -> bool {
        monocode_core::mono::browser::browser_working(conversation)
    }
    fn stop_browser(&self, mono_id: &str, conversation: i64) {
        monocode_core::mono::browser::stop_browser(mono_id, conversation);
    }
    fn uploads_available(&self) -> bool {
        monocode_core::mono::browser::uploads_available()
    }
    fn site_tools(&self) -> ToolStatus {
        rules::local_tool_status()
    }
    fn site_check(&self, command: &str) -> Result<(), String> {
        rules::check_bundled(command).map(|_| ())
    }
}

/// What tests get until they install their own: Ardia closed, nothing to start or quit, and never
/// a look at the real app.
#[cfg(any(test, feature = "test-support"))]
struct InertOps;
#[cfg(any(test, feature = "test-support"))]
impl ArdiaProfileOps for InertOps {
    fn ardia_profiles(&self) -> Result<Vec<ArdiaProfile>, Readiness> {
        Err(Readiness::NotRunning)
    }
    fn ardia_create_profile(&self, _name: &str) -> Result<ArdiaProfile, String> {
        Err(Readiness::NotRunning.message())
    }
    fn ardia_open(&self) -> Result<(), String> {
        Err(Readiness::NotRunning.message())
    }
}
#[cfg(any(test, feature = "test-support"))]
impl BrowserOps for InertOps {
    fn ardia_report(&self, _profile: &str) -> Report {
        Report {
            failure: None,
            running: false,
            cached: None,
            owner: monocode_core::mono::browser::ardia::Owner::Nobody,
        }
    }
    fn ardia_start(&self) -> Result<bool, Readiness> {
        Err(Readiness::NotRunning)
    }
    fn ardia_quit(&self) -> Result<(), String> {
        Ok(())
    }
    fn ardia_can_launch(&self) -> bool {
        false
    }
    fn ardia_owned(&self) -> bool {
        false
    }
    fn ardia_set_idle_minutes(&self, _minutes: u32) {}
    fn browser_working(&self, _conversation: i64) -> bool {
        false
    }
    fn stop_browser(&self, _mono_id: &str, _conversation: i64) {}
    fn uploads_available(&self) -> bool {
        true
    }
}

#[cfg(any(test, feature = "test-support"))]
fn default_ops() -> Arc<dyn BrowserOps> {
    Arc::new(InertOps)
}
#[cfg(not(any(test, feature = "test-support")))]
fn default_ops() -> Arc<dyn BrowserOps> {
    Arc::new(RealOps)
}

/// The page's own state; the setting itself is on the Mono.
pub struct BrowserUi {
    pub(super) ops: Arc<dyn BrowserOps>,
    pub ardia: super::browser_ardia::ArdiaUi,
    pub sites: super::browser_sites::SitesUi,
    pub(super) audit: Vec<AuditEntry>,
    pub(super) error: Option<String>,
    pub(super) approval: super::browser_approval::ApprovalUi,
    /// The user picked Full auto and the warning waits for "Turn on Full auto" or "Cancel".
    pub(super) confirm_full_auto: bool,
    /// The profiles Ardia listed when a web device last read the browser settings.
    pub(super) remote_profiles: Vec<ArdiaProfile>,
    /// The error of the Trusted sites page for all Monos (an origin that could not be read).
    pub(super) trusted_error: Option<String>,
}
impl BrowserUi {
    /// The list and the creation of Ardia's profiles, for pages outside this crate.
    pub fn profile_ops(&self) -> Arc<dyn ArdiaProfileOps> {
        self.ops.clone()
    }
    pub(super) fn new() -> Self {
        Self {
            ops: default_ops(),
            ardia: Default::default(),
            sites: Default::default(),
            audit: Vec::new(),
            error: None,
            approval: super::browser_approval::ApprovalUi::new(),
            confirm_full_auto: false,
            remote_profiles: Vec::new(),
            trusted_error: None,
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn use_fakes(&mut self, ops: Arc<dyn BrowserOps>) {
        self.ops = ops;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

pub(super) fn action(id: &'static str, label: impl Into<SharedString>) -> Stateful<Div> {
    crate::modal::ghost_button(id, label)
        .debug_selector(move || id.into())
        .border_1()
        .border_color(content(0.1))
        .cursor_pointer()
}
pub(super) fn note(
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    alpha: f32,
) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .debug_selector(move || id.to_string())
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(content(alpha))
        .child(text.into())
}
pub(super) fn ago(ts_ms: u64) -> String {
    let seconds = monocode_core::time::now_ms().saturating_sub(ts_ms) / 1000;
    match seconds {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}

impl Monos {
    pub fn browser_store(&self) -> Result<MonoBrowserStore, String> {
        let store = locked(&self.store)?;
        MonoBrowserStore::for_store(&store)
    }

    /// Reads what the page shows: the audit log and the idle setting, then asks Ardia for its
    /// readiness and profiles on a worker.
    pub fn browser_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active.clone() else {
            return;
        };
        self.browser_approval_page_refresh(cx);
        self.browser_ui.ardia.created = None;
        let store = self.browser_store().ok();
        let ui = &mut self.browser_ui;
        ui.audit = store
            .as_ref()
            .map(|s| s.recent(&id, AUDIT_ROWS))
            .unwrap_or_default();
        self.browser_ardia_load_idle(cx);
        self.browser_ardia_refresh(cx);
        self.browser_sites_load();
        self.browser_sites_refresh(cx);
        cx.notify();
    }

    pub fn browser_edit(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut MonoBrowser)) {
        let Some(id) = self.active.clone() else {
            return;
        };
        self.browser_edit_mono(&id, cx, change);
    }

    /// [`Self::browser_edit`] for the Mono `id`, open or not (a remote device's change).
    pub(super) fn browser_edit_mono(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut MonoBrowser),
    ) {
        let id = id.to_owned();
        let Some(mono) = self.roster.get_mut(&id) else {
            return;
        };
        let setting = mono.browser.get_or_insert_with(MonoBrowser::default);
        let before = setting.clone();
        change(setting);
        setting.normalize();
        // The gate starts again with the new setting on the next run. A change that does not
        // shape it (the trust level) keeps it; the running gate takes the new level at once.
        let ends = before.ends_sessions_when(setting);
        if before.server_key() != setting.server_key() || ends {
            stop_server(&id, ends);
        }
        let removed = before.removed_profiles(setting);
        let profiles_changed = before.profiles_key() != setting.profiles_key();
        let profiles = (setting.ardia_profile.clone(), setting.allowed_profiles());
        browser::note_profiles(&id, setting);
        browser::server::servers().update_policy(&id, setting.policy());
        // A running turn may use what is allowed now, and no more: applied at once.
        if profiles_changed && !ends {
            browser::server::servers().set_profiles(&id, &profiles.0, &profiles.1, &removed);
        }
        // "Allow in this conversation" was given for the accounts of then.
        if !removed.is_empty()
            && let Ok(store) = self.browser_store()
        {
            let _ = store.revoke_grants(&id, None, None);
        }
        self.save(cx);
        self.configure_chat_with(&id, false, cx);
        self.browser_ui.error = None;
        cx.notify();
    }

    /// A level row was chosen.
    /// Picking a level. Full auto is not set by the pick: it opens the warning, and only its
    /// "Turn on Full auto" ([`Self::browser_confirm_full_auto`]) sets it.
    pub fn browser_set_trust(&mut self, trust: BrowserLevel, cx: &mut Context<Self>) {
        if trust == BrowserLevel::FullAuto && self.browser_setting().trust != trust {
            self.browser_ui.confirm_full_auto = true;
            cx.notify();
            return;
        }
        self.browser_ui.confirm_full_auto = false;
        self.browser_edit(cx, |b| b.trust = trust);
    }

    /// The warning's "Turn on Full auto" (`confirm`) or "Cancel".
    pub fn browser_confirm_full_auto(&mut self, confirm: bool, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.browser_ui.confirm_full_auto) {
            return;
        }
        if confirm {
            self.browser_edit(cx, |b| b.trust = BrowserLevel::FullAuto);
        } else {
            cx.notify();
        }
    }

    fn browser_toggle(&mut self, cx: &mut Context<Self>) {
        self.browser_edit(cx, |b| b.enabled = !b.enabled);
        self.browser_refresh(cx);
    }

    pub(super) fn browser_setting(&self) -> MonoBrowser {
        self.current()
            .and_then(|m| m.browser.clone())
            .unwrap_or_default()
    }

    /// A profile by id: a listed one, else a saved one, else any valid id. So a choice takes
    /// effect also when Ardia's profile list cannot be read.
    fn browser_profile_ref(&self, id: &str) -> Option<ProfileRef> {
        let listed = self
            .browser_ui
            .ardia
            .listed()
            .iter()
            .find(|p| p.id == id)
            .map(|p| ProfileRef {
                id: p.id.clone(),
                name: p.name.clone(),
            });
        listed
            .or_else(|| {
                self.browser_setting()
                    .allowed_profiles()
                    .into_iter()
                    .find(|p| p.id == id && !p.name.is_empty())
            })
            .or_else(|| {
                browser::valid_ardia_profile(id).then(|| ProfileRef {
                    id: id.to_owned(),
                    name: id.to_owned(),
                })
            })
    }

    /// Makes `id` the default profile (and allows it). The other allowed ones stay.
    pub fn browser_choose_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(profile) = self.browser_profile_ref(id) else {
            return;
        };
        self.browser_edit(cx, |b| b.set_default_profile(&profile.id, &profile.name));
        self.browser_refresh(cx);
    }

    /// Ticks or unticks a profile. The last one stays while the browser is on.
    pub fn browser_toggle_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        let setting = self.browser_setting();
        if setting.allows_profile(id) {
            if setting.enabled && setting.allowed_profiles().len() == 1 {
                return;
            }
            self.browser_edit(cx, |b| b.disallow_profile(id));
        } else {
            let Some(profile) = self.browser_profile_ref(id) else {
                return;
            };
            self.browser_edit(cx, |b| b.allow_profile(&profile.id, &profile.name));
        }
        self.browser_refresh(cx);
    }

    pub fn browser_add_origin(&mut self, list: OriginList, cx: &mut Context<Self>) {
        let key = list.input_key();
        let text = self.value(key, cx);
        if text.trim().is_empty() {
            return;
        }
        match browser::normalize_origin(&text) {
            Ok(origin) => {
                self.browser_edit(cx, |b| list.of(b).push(origin));
                if let Some(input) = self.fields.get(key).cloned() {
                    input.update(cx, |f, cx| f.set_text(String::new(), cx));
                }
            }
            Err(error) => {
                self.browser_ui.error = Some(error);
                cx.notify();
            }
        }
    }

    pub fn browser_remove_origin(
        &mut self,
        list: OriginList,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.browser_edit(cx, |b| {
            let list = list.of(b);
            if index < list.len() {
                list.remove(index);
            }
        });
    }

    fn browser_origin_card(
        &mut self,
        list: OriginList,
        origins: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind = list.kind();
        let key = list.input_key();
        let input = self.field(
            key,
            "Add an origin, for example https://example.com",
            String::new(),
            false,
            cx,
        );
        if self.field_blurs.insert(input.entity_id()) {
            self.observations.push(
                cx.subscribe(&input, move |this, _, _: &input::Submitted, cx| {
                    this.browser_add_origin(list, cx)
                }),
            );
        }
        let _ = window;
        let rows = origins.iter().enumerate().map(|(ix, origin)| {
            let row = format!("mono-browser-{kind}-{ix}");
            let remove = format!("mono-browser-{kind}-remove-{ix}");
            div()
                .id(SharedString::from(row.clone()))
                .debug_selector(move || row.clone())
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .h(px(28.))
                .text_size(px(12.))
                .text_color(content(0.8))
                .child(div().flex_1().min_w_0().truncate().child(origin.clone()))
                .child(
                    crate::modal::ghost_button(SharedString::from(remove.clone()), "Remove")
                        .debug_selector(move || remove.clone())
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.browser_remove_origin(list, ix, cx)
                        })),
                )
        });
        let footer = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .child(
                div()
                    .id(SharedString::from(format!("mono-browser-{kind}-input")))
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .px_2()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .border_1()
                    .border_color(content(0.1))
                    .child(input),
            )
            .child(
                action(list.add_id(), "Add")
                    .on_click(cx.listener(move |this, _, _, cx| this.browser_add_origin(list, cx))),
            );
        card()
            .child(
                div()
                    .px_3()
                    .pt_2()
                    .text_size(px(12.))
                    .text_color(content(0.45))
                    .child(list.note()),
            )
            .children(rows)
            .child(footer)
            .into_any_element()
    }

    pub(super) fn browser_page(
        &mut self,
        mono: &Mono,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let setting = mono.browser.clone().unwrap_or_default();
        let mut sections: Vec<AnyElement> =
            vec![note("mono-browser-subtitle", SUBTITLE, 0.55).into_any_element()];
        if let Some(error) = self.browser_ui.error.clone() {
            sections.push(alert("mono-browser-error", error).into_any_element());
        }
        if let Some(reason) = browser::server::servers()
            .attach_error(&mono.id)
            .filter(|_| setting.enabled)
        {
            sections.push(
                alert(
                    "mono-browser-attach-error",
                    format!("The browser could not be attached to the last run: {reason}."),
                )
                .into_any_element(),
            );
        }
        let toggle = switch_track("mono-browser-enabled", "Use the browser", setting.enabled)
            .debug_selector(|| "mono-browser-enabled".into())
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.browser_toggle(cx)));
        sections.push(
            card()
                .child(switch_setting(
                    "Use the browser",
                    "Off by default. The Mono drives the Ardia profile you choose.",
                    false,
                    toggle.into_any_element(),
                ))
                .into_any_element(),
        );
        if setting.enabled {
            sections.extend(self.browser_ardia_cards(mono, cx));
            sections.push(self.browser_safety_card(&setting, window, cx));
            sections.extend(self.browser_approval_cards(mono, &setting, cx));
            sections.push(self.browser_audit_card());
        }
        // Last, so the settings above stay in view: the list is read only.
        sections.push(hard_rules_card());
        div()
            .id("mono-browser-page")
            .debug_selector(|| "mono-browser-page".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(Self::settings_page_header_beta("Browser"))
            .child(
                div()
                    .id("mono-browser-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(
                        sections
                            .into_iter()
                            .map(|section| div().flex_shrink_0().child(section)),
                    ),
            )
            .into_any_element()
    }

    fn browser_safety_card(
        &mut self,
        setting_: &MonoBrowser,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows: Vec<AnyElement> = CHOICES
            .into_iter()
            .map(|trust| trust_row(trust, setting_.trust == trust, cx))
            .collect();
        let blocked =
            self.browser_origin_card(OriginList::Blocked, &setting_.blocked_origins, window, cx);
        let allowed =
            self.browser_origin_card(OriginList::Allowed, &setting_.allowed_origins, window, cx);
        let trusted =
            self.browser_origin_card(OriginList::Trusted, &setting_.trusted_origins, window, cx);
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading("Trust level", Some(TRUST_SUBTITLE)))
            .child(card().children(rows))
            .when(self.browser_ui.confirm_full_auto, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(alert(
                            "mono-browser-full-auto-warning",
                            BrowserLevel::FULL_AUTO_WARNING,
                        ))
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    action("mono-browser-full-auto-confirm", "Turn on Full auto")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.browser_confirm_full_auto(true, cx)
                                        })),
                                )
                                .child(action("mono-browser-full-auto-cancel", "Cancel").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.browser_confirm_full_auto(false, cx)
                                    }),
                                )),
                        ),
                )
            })
            .when(
                !self.browser_ui.confirm_full_auto && setting_.trust == BrowserLevel::FullAuto,
                |d| {
                    d.child(note(
                        "mono-browser-full-auto-note",
                        BrowserLevel::FULL_AUTO_WARNING,
                        0.6,
                    ))
                },
            )
            .child(
                note(
                    "mono-browser-trust-note",
                    BrowserLevel::ENFORCEMENT_NOTE,
                    0.5,
                )
                .px_1()
                .pb_2(),
            )
            .child(blocked)
            .child(allowed)
            .child(trusted)
            .into_any_element()
    }

    fn browser_audit_card(&self) -> AnyElement {
        let rows: Vec<AnyElement> = self
            .browser_ui
            .audit
            .iter()
            .enumerate()
            .map(|(ix, e)| {
                let line = [e.summary.as_str(), e.url.as_str()]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join("  ");
                div()
                    .flex()
                    .gap_3()
                    .px_3()
                    .py_1()
                    .child(
                        note(format!("mono-browser-audit-time-{ix}"), ago(e.ts_ms), 0.4).w(px(64.)),
                    )
                    .child(
                        note(
                            format!("mono-browser-audit-{ix}"),
                            format!("{}  {line}", e.tool),
                            0.8,
                        )
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                    )
                    .into_any_element()
            })
            .collect();
        let empty = rows.is_empty();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading("Activity", Some("Pages and actions of this Mono's browser, newest first. Typed values are never kept.")))
            .child(card().children(rows).when(empty, |c| {
                c.child(div().px_3().py_3().child(note("mono-browser-audit-empty", "Nothing yet", 0.45)))
            }))
            .into_any_element()
    }

    /// A deleted Mono leaves no token and no audit rows (its browser was stopped before).
    pub(super) fn browser_forget(&mut self, id: &str) {
        if let Ok(store) = self.browser_store() {
            let _ = store.delete_mono(id);
        }
    }
}

/// The hard rules every Mono keeps (`mono::autonomy::HARD_RULES`), as text: no setting changes them.
/// Saved passwords and codes are in Settings > Vault.
fn hard_rules_card() -> AnyElement {
    let rules = monocode_core::mono::autonomy::HARD_RULES
        .iter()
        .map(|rule| {
            let id = rule.id;
            div()
                .debug_selector(move || format!("mono-hard-rule-{id}"))
                .px_3()
                .py_1()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(content(0.85))
                        .child(rule.title),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(content(0.5))
                        .child(rule.enforced),
                )
        });
    div()
        .id("mono-hard-rules")
        .debug_selector(|| "mono-hard-rules".into())
        .flex()
        .flex_col()
        .gap_2()
        .child(heading(
            "Hard rules",
            Some("Every Mono keeps these, at every browser level."),
        ))
        .child(card().py_1().children(rules))
        .into_any_element()
}
