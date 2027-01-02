//! The Browser page of a Mono's settings: its states, the Ardia readiness, profile and idle quit,
//! and the safety rules. Nothing here runs or looks up Ardia; `Fake` stands in for it.
use super::ardia_profiles_page::ArdiaProfilesSettings;
use super::browser_sites::{SiteAdaptersSettings, SiteScope};
use super::browser_ui::BrowserOps;
use super::workflows_ui::tests::click;
use super::*;
use crate::ardia_profiles::ArdiaProfileOps;
use crate::monos::tests::{Setup, setup};
use crate::settings::{Section, SettingsView};
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::browser::ardia::controller::{IDLE_SETTING_KEY, LiveInfo};
use monocode_core::mono::browser::ardia::{ArdiaProfile, Owner, Readiness, Report};
use monocode_core::mono::browser::sites::rules::{self, HealthState, ToolStatus, YtDlp};
use monocode_core::mono::browser::sites::{Registry, SiteRules};
use monocode_core::mono::browser::{self, BrowserLevel, MonoBrowser, MonoBrowserStore};
use monocode_core::slack::{dots::Dot, watch};
use std::sync::{Arc, Mutex as StdMutex};

/// Scrolls the Browser page until `selector` is well inside it, then clicks it: the cards below
/// the Ardia ones are far below the fold of the test window, and a click only lands on what is
/// visible. A selector outside the page (the conversation's) is clicked where it is.
pub(super) fn tap(visual: &mut VisualTestContext, selector: &'static str) {
    tap_in(visual, selector, "mono-browser-page");
}

/// [`tap`] on a page other than the Browser one.
pub(super) fn tap_in(
    visual: &mut VisualTestContext,
    selector: &'static str,
    page_selector: &'static str,
) {
    use gpui::{ScrollDelta, ScrollWheelEvent, point, px};
    for _ in 0..60 {
        visual.refresh().unwrap();
        let (Some(target), Some(page)) = (
            visual.debug_bounds(selector),
            visual.debug_bounds(page_selector),
        ) else {
            break;
        };
        let y = target.center().y;
        if y > page.top() + px(120.) && y < page.bottom() - px(60.) {
            break;
        }
        let dy = if y > page.center().y { -240. } else { 240. };
        visual.simulate_event(ScrollWheelEvent {
            position: page.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            ..Default::default()
        });
        visual.run_until_parked();
    }
    click(visual, selector);
}

/// A fake Ardia: what it answers is set by the test, what was asked is recorded.
pub(super) struct Fake {
    pub(super) report: StdMutex<Report>,
    pub(super) profiles: StdMutex<Result<Vec<ArdiaProfile>, Readiness>>,
    pub(super) can_launch: StdMutex<bool>,
    pub(super) start: StdMutex<Result<bool, Readiness>>,
    pub(super) quit: StdMutex<Result<(), String>>,
    /// What creating a profile answers, and every name it was asked for.
    pub(super) create: StdMutex<Result<(), String>>,
    pub(super) creates: StdMutex<Vec<String>>,
    /// How often the profiles were asked for.
    pub(super) listings: StdMutex<usize>,
    /// How often Ardia was opened for the user.
    pub(super) opened: StdMutex<usize>,
    pub(super) started: StdMutex<u32>,
    pub(super) quit_calls: StdMutex<u32>,
    pub(super) idle: StdMutex<Vec<u32>>,
    pub(super) reports_for: StdMutex<Vec<String>>,
    pub(super) working: StdMutex<bool>,
    pub(super) stops: StdMutex<Vec<(String, i64)>>,
    pub(super) uploads: StdMutex<bool>,
    pub(super) tools: StdMutex<ToolStatus>,
    pub(super) checked: StdMutex<Vec<String>>,
}
impl Default for Fake {
    fn default() -> Self {
        Self {
            report: StdMutex::new(closed()),
            profiles: StdMutex::new(Ok(listed())),
            can_launch: StdMutex::new(true),
            start: StdMutex::new(Ok(true)),
            quit: StdMutex::new(Ok(())),
            create: StdMutex::new(Ok(())),
            creates: StdMutex::new(Vec::new()),
            listings: StdMutex::new(0),
            opened: StdMutex::new(0),
            started: StdMutex::new(0),
            quit_calls: StdMutex::new(0),
            idle: StdMutex::new(Vec::new()),
            reports_for: StdMutex::new(Vec::new()),
            working: StdMutex::new(false),
            stops: StdMutex::new(Vec::new()),
            uploads: StdMutex::new(true),
            tools: StdMutex::new(ToolStatus {
                ytdlp: YtDlp::Missing,
            }),
            checked: StdMutex::new(Vec::new()),
        }
    }
}
impl Fake {
    pub(super) fn set_report(&self, report: Report) {
        *self.report.lock().unwrap() = report;
    }
}
impl ArdiaProfileOps for Fake {
    fn ardia_profiles(&self) -> Result<Vec<ArdiaProfile>, Readiness> {
        *self.listings.lock().unwrap() += 1;
        self.profiles.lock().unwrap().clone()
    }
    fn ardia_create_profile(&self, name: &str) -> Result<ArdiaProfile, String> {
        self.creates.lock().unwrap().push(name.to_owned());
        self.create.lock().unwrap().clone()?;
        let made = ArdiaProfile {
            id: "p-new-1".into(),
            name: name.trim().to_owned(),
        };
        if let Ok(list) = self.profiles.lock().unwrap().as_mut() {
            list.push(made.clone());
        }
        Ok(made)
    }
    fn ardia_open(&self) -> Result<(), String> {
        *self.opened.lock().unwrap() += 1;
        Ok(())
    }
}
impl BrowserOps for Fake {
    fn ardia_report(&self, profile: &str) -> Report {
        self.reports_for.lock().unwrap().push(profile.to_owned());
        self.report.lock().unwrap().clone()
    }
    fn ardia_start(&self) -> Result<bool, Readiness> {
        *self.started.lock().unwrap() += 1;
        let result = self.start.lock().unwrap().clone();
        if result.is_ok() {
            // Ardia is up now: it lists its profiles.
            *self.profiles.lock().unwrap() = Ok(listed());
            let mut report = self.report.lock().unwrap();
            report.running = true;
            report.owner = Owner::Zptah;
        }
        result
    }
    fn ardia_quit(&self) -> Result<(), String> {
        *self.quit_calls.lock().unwrap() += 1;
        let result = self.quit.lock().unwrap().clone();
        if result.is_ok() {
            *self.report.lock().unwrap() = closed();
            *self.profiles.lock().unwrap() = Err(Readiness::NotRunning);
        }
        result
    }
    fn ardia_can_launch(&self) -> bool {
        *self.can_launch.lock().unwrap()
    }
    fn ardia_owned(&self) -> bool {
        self.report.lock().unwrap().owner == Owner::Zptah
    }
    fn ardia_set_idle_minutes(&self, minutes: u32) {
        self.idle.lock().unwrap().push(minutes);
    }
    fn browser_working(&self, _conversation: i64) -> bool {
        *self.working.lock().unwrap()
    }
    fn uploads_available(&self) -> bool {
        *self.uploads.lock().unwrap()
    }
    fn site_tools(&self) -> ToolStatus {
        self.tools.lock().unwrap().clone()
    }
    fn site_check(&self, command: &str) -> Result<(), String> {
        self.checked.lock().unwrap().push(command.to_owned());
        if command == "hn.search" {
            rules::record_health(command, HealthState::Changed, "the reply lost its shape");
            return Ok(());
        }
        rules::record_health(command, HealthState::Ok, "");
        Ok(())
    }
    fn stop_browser(&self, mono_id: &str, conversation: i64) {
        self.stops
            .lock()
            .unwrap()
            .push((mono_id.to_owned(), conversation));
        // Stop ends the call in flight.
        *self.working.lock().unwrap() = false;
    }
}

/// Ardia is closed and nothing failed.
pub(super) fn closed() -> Report {
    Report {
        failure: None,
        running: false,
        cached: Some(LiveInfo {
            version: "0.2.49".into(),
            protocol: 4,
        }),
        owner: Owner::Nobody,
    }
}
/// Ardia is up; `owner` says who started it.
pub(super) fn running(owner: Owner) -> Report {
    Report {
        running: true,
        owner,
        ..closed()
    }
}
fn failing(why: Readiness) -> Report {
    Report {
        failure: Some(why),
        ..closed()
    }
}
fn listed() -> Vec<ArdiaProfile> {
    vec![
        ArdiaProfile {
            id: "default".into(),
            name: "Personal".into(),
        },
        ArdiaProfile {
            id: "p-work-1".into(),
            name: "Work".into(),
        },
    ]
}

struct Page {
    s: Setup,
    visual: VisualTestContext,
    ops: Arc<Fake>,
}
fn open_with(cx: &mut TestAppContext, ops: Fake) -> Page {
    let s = setup(cx);
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        crate::input::bind(cx);
        crate::popover::bind(cx);
    });
    let ops = Arc::new(ops);
    let o = ops.clone();
    s.manager.update(cx, |m, _| m.browser_ui.use_fakes(o));
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    click(&mut visual, "mono-settings-Browser");
    visual.refresh().unwrap();
    Page { s, visual, ops }
}
fn open(cx: &mut TestAppContext) -> Page {
    open_with(cx, Fake::default())
}

impl Page {
    fn setting(&self) -> Option<MonoBrowser> {
        self.s.manager.read_with(&self.visual, |m, _| {
            m.roster.get(&self.s.id).and_then(|m| m.browser.clone())
        })
    }
    fn on(&mut self, selector: &'static str) -> bool {
        self.visual.debug_bounds(selector).is_some()
    }
    fn top(&mut self, selector: &'static str) -> f32 {
        self.visual
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not on screen"))
            .top()
            .as_f32()
    }
    /// Lets the worker answers reach the page.
    fn settle(&mut self) {
        self.visual.run_until_parked();
        self.visual.refresh().unwrap();
    }
    fn click(&mut self, selector: &'static str) {
        tap(&mut self.visual, selector);
        self.settle();
    }
    fn manager<R>(&mut self, f: impl FnOnce(&mut Monos, &mut Context<Monos>) -> R) -> R {
        let r = self.s.manager.update(&mut self.visual, f);
        self.settle();
        r
    }
    fn type_into(&mut self, key: &str, text: &str) {
        let field = self
            .s
            .manager
            .read_with(&self.visual, |m, _| m.fields.get(key).cloned())
            .unwrap_or_else(|| panic!("no field {key}"));
        field.update(&mut self.visual, |f, cx| f.set_text(text.to_owned(), cx));
        self.settle();
    }
    fn type_new_profile(&mut self, name: &str) {
        let field = self.s.manager.read_with(&self.visual, |m, cx| {
            m.browser_new_profile_name(cx).expect("the dialog is open")
        });
        field.update(&mut self.visual, |f, cx| f.set_text(name.to_owned(), cx));
        self.settle();
    }
    fn secrets(&self) -> MonoBrowserStore {
        MonoBrowserStore::for_store(&locked(&self.s.store).unwrap()).unwrap()
    }
    fn enable(&mut self) {
        self.click("mono-browser-enabled");
    }
    fn choose(&mut self, id: &str) {
        let id = id.to_owned();
        self.manager(|m, cx| m.browser_choose_profile(&id, cx));
    }
    fn ui<R>(&self, f: impl FnOnce(&browser_ui::BrowserUi) -> R) -> R {
        self.s
            .manager
            .read_with(&self.visual, |m, _| f(&m.browser_ui))
    }
    fn saved_idle(&self) -> Option<String> {
        locked(&self.s.store)
            .unwrap()
            .setting(IDLE_SETTING_KEY)
            .unwrap()
    }
}

#[gpui::test]
fn the_browser_tab_and_page_title_carry_the_beta_badge(cx: &mut TestAppContext) {
    let mut page = open(cx);
    let tab = page.visual.debug_bounds("mono-settings-Browser").unwrap();
    let badge = page.visual.debug_bounds("beta-badge-browser-tab").unwrap();
    assert!(tab.contains(&badge.center()), "the badge is on the tab row");
    let page_bounds = page.visual.debug_bounds("mono-browser-page").unwrap();
    let title = page.visual.debug_bounds("beta-badge-page-title").unwrap();
    assert!(
        page_bounds.contains(&title.center()) && title.top() < page_bounds.top() + gpui::px(40.),
        "the badge is in the page header"
    );
    // The other settings tabs have none.
    assert!(
        page.visual
            .debug_bounds("mono-settings-Memory")
            .is_some_and(|row| !row.contains(&badge.center()))
    );
}

#[gpui::test]
fn the_browser_tab_starts_off_and_shows_only_the_switch(cx: &mut TestAppContext) {
    let mut page = open(cx);
    assert!(page.on("mono-browser-page"));
    assert!(page.on("mono-browser-enabled"));
    for hidden in [
        "mono-browser-readiness-closed",
        "mono-browser-profile",
        "mono-browser-idle-save",
        "mono-browser-control-note",
    ] {
        assert!(!page.on(hidden), "{hidden}");
    }
    assert!(
        page.setting().is_none(),
        "nothing is saved until the user turns it on"
    );
    assert!(
        page.ops.reports_for.lock().unwrap().is_empty(),
        "an Ardia that is not used is never asked"
    );
}

#[gpui::test]
fn turning_it_on_shows_the_ardia_cards_in_order_and_none_of_the_chrome_ones(
    cx: &mut TestAppContext,
) {
    let mut page = open(cx);
    page.enable();
    let setting = page.setting().unwrap();
    assert!(setting.enabled);
    assert_eq!(
        setting.trust,
        BrowserLevel::Act,
        "new Monos act and ask before risky steps"
    );
    // New Monos block nothing: the sensitive-site rule asks on banking and payment sites.
    assert!(setting.blocked_origins.is_empty());
    let order = [
        "mono-browser-readiness-closed",
        "mono-browser-profile",
        "mono-browser-idle-save",
        "mono-browser-control-note",
        browser_ui::trust_selector(BrowserLevel::Act),
    ];
    let tops: Vec<f32> = order.iter().map(|id| page.top(id)).collect();
    assert!(
        tops.windows(2).all(|w| w[0] < w[1]),
        "readiness, profile, idle quit, Control note, then the level: {tops:?}"
    );
    assert!(page.on("mono-browser-ardia-retry"));
    assert!(!page.on("mono-browser-ardia-running"), "Ardia is closed");
    assert!(!page.on("mono-browser-blocked-0"));
    for gone in [
        "mono-browser-prereq-chrome",
        "mono-browser-prereq-fda",
        "mono-browser-fda-fix",
        "mono-connect-status",
        "mono-connect-start",
        "mono-browser-reconnect",
        "mono-browser-notice-dismiss",
        "mono-browser-show-actions",
        "mono-recipes-empty",
        "mono-recipes-import",
        "mono-browser-defaults-switch",
    ] {
        assert!(!page.on(gone), "{gone}");
    }
    // Turning it off again keeps the choices but removes the controls.
    page.enable();
    assert!(!page.setting().unwrap().enabled);
    assert!(!page.on("mono-browser-readiness-closed") && !page.on("mono-browser-profile"));
}

#[gpui::test]
fn the_readiness_row_shows_the_first_failing_check_with_its_fix_and_try_again_rereads_it(
    cx: &mut TestAppContext,
) {
    let mut page = open(cx);
    page.ops.set_report(failing(Readiness::ControlOff));
    page.enable();
    for id in [
        "mono-browser-readiness-check",
        "mono-browser-readiness-problem",
        "mono-browser-readiness-fix",
    ] {
        assert!(page.on(id), "{id}");
    }
    assert!(!page.on("mono-browser-readiness-ok") && !page.on("mono-browser-readiness-closed"));
    let failure = page.ui(|u| u.ardia.report.as_ref().and_then(|r| r.failure.clone()));
    assert_eq!(failure, Some(Readiness::ControlOff));
    assert_eq!(failure.unwrap().check(), "Control on");

    // The user fixes it in Ardia and presses Try again.
    page.ops.set_report(running(Owner::User));
    page.click("mono-browser-ardia-retry");
    assert!(page.on("mono-browser-readiness-ok"));
    assert!(!page.on("mono-browser-readiness-fix"));
    page.ops.set_report(failing(Readiness::NotInstalled));
    page.click("mono-browser-ardia-retry");
    assert!(page.on("mono-browser-readiness-fix") && !page.on("mono-browser-readiness-ok"));
}

#[gpui::test]
fn a_mono_without_a_profile_asks_for_one_and_the_report_is_for_the_saved_profile(
    cx: &mut TestAppContext,
) {
    let mut page = open(cx);
    page.ops.set_report(failing(Readiness::NoProfile));
    page.enable();
    assert_eq!(
        page.ui(|u| u.ardia.report.as_ref().and_then(|r| r.failure.clone())),
        Some(Readiness::NoProfile)
    );
    page.choose("p-work-1");
    assert_eq!(
        page.ops
            .reports_for
            .lock()
            .unwrap()
            .last()
            .map(String::as_str),
        Some("p-work-1"),
        "choosing a profile reads the readiness of that profile"
    );
}

#[gpui::test]
fn a_closed_ardia_shows_what_was_last_seen_and_a_running_one_its_version(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    assert!(page.on("mono-browser-readiness-closed") && page.on("mono-browser-readiness-last"));
    page.ops.set_report(running(Owner::User));
    page.click("mono-browser-ardia-retry");
    assert!(page.on("mono-browser-readiness-ok"));
    assert!(!page.on("mono-browser-readiness-closed"));
}

#[gpui::test]
fn the_running_row_and_quit_show_only_for_an_ardia_zptah_started(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    for (report, shown) in [
        (running(Owner::Zptah), true),
        (running(Owner::User), false),
        (running(Owner::Nobody), false),
        (
            Report {
                running: false,
                owner: Owner::Zptah,
                ..closed()
            },
            false,
        ),
    ] {
        assert_eq!(report.quittable(), shown);
        page.ops.set_report(report);
        page.click("mono-browser-ardia-retry");
        assert_eq!(page.on("mono-browser-ardia-running"), shown);
        assert_eq!(page.on("mono-browser-ardia-quit"), shown);
    }
}

#[gpui::test]
fn quit_asks_ardia_to_quit_once_and_the_row_goes_away(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.ops.set_report(running(Owner::Zptah));
    page.enable();
    assert!(page.on("mono-browser-ardia-quit"));
    page.click("mono-browser-ardia-quit");
    assert_eq!(*page.ops.quit_calls.lock().unwrap(), 1);
    assert!(!page.on("mono-browser-ardia-running"));
    assert!(page.on("mono-browser-readiness-closed"));
    assert!(!page.on("mono-browser-ardia-error"));
}

#[gpui::test]
fn a_failed_quit_is_shown_and_the_row_stays(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.ops.set_report(running(Owner::Zptah));
    *page.ops.quit.lock().unwrap() = Err("Ardia would not quit".into());
    page.enable();
    page.click("mono-browser-ardia-quit");
    assert_eq!(*page.ops.quit_calls.lock().unwrap(), 1);
    assert!(page.on("mono-browser-ardia-error"));
    assert!(page.on("mono-browser-ardia-running"));
}

#[gpui::test]
fn the_picker_lists_ardias_profiles_and_choosing_one_saves_its_id_and_name(
    cx: &mut TestAppContext,
) {
    let mut page = open(cx);
    page.enable();
    let ids = page.ui(|u| {
        u.ardia
            .listed()
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        ids,
        [
            ("default".to_owned(), "Personal".to_owned()),
            ("p-work-1".to_owned(), "Work".to_owned())
        ]
    );
    assert!(!page.on("mono-browser-ardia-start") && !page.on("mono-browser-ardia-open"));
    assert!(page.on("mono-browser-profile-0") && page.on("mono-browser-profile-1"));
    // A box is drawn for each, ticked or not.
    assert!(page.on("mono-browser-profile-box-0") && page.on("mono-browser-profile-box-1"));

    // The first profile ticked becomes the default, and the last one stays ticked.
    page.click("mono-browser-profile-1");
    let setting = page.setting().unwrap();
    assert_eq!(
        (
            setting.ardia_profile.as_str(),
            setting.ardia_profile_name.as_str()
        ),
        ("p-work-1", "Work")
    );
    assert!(setting.active());
    assert!(page.on("mono-browser-profile-is-default-1"));
    page.click("mono-browser-profile-1");
    assert!(page.setting().unwrap().allows_profile("p-work-1"));

    // A second one is allowed beside it; the default stays until it is moved.
    page.click("mono-browser-profile-0");
    let setting = page.setting().unwrap();
    assert_eq!(setting.allowed_profiles().len(), 2);
    assert_eq!(setting.ardia_profile, "p-work-1");
    page.click("mono-browser-profile-default-0");
    assert_eq!(page.setting().unwrap().ardia_profile, "default");
    assert_eq!(page.setting().unwrap().allowed_profiles().len(), 2);

    // Unticking takes that one off and leaves the other.
    page.click("mono-browser-profile-1");
    let setting = page.setting().unwrap();
    assert!(setting.allows_profile("default") && !setting.allows_profile("p-work-1"));
}

#[gpui::test]
fn new_ardia_profile_makes_one_lists_it_and_keeps_the_monos_profile(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    page.choose("p-work-1");
    assert!(!page.on("ardia-new-profile-dialog"));
    page.click("mono-browser-new-profile");
    assert!(page.on("ardia-new-profile-dialog") && page.on("ardia-new-profile-dialog"));
    page.type_new_profile("Second account");
    page.click("ardia-new-profile-create");

    assert_eq!(*page.ops.creates.lock().unwrap(), ["Second account"]);
    assert!(!page.on("ardia-new-profile-dialog"));
    assert!(page.on("mono-browser-new-profile-created"));
    assert_eq!(page.ui(|u| u.ardia.listed().len()), 3);
    let setting = page.setting().unwrap();
    assert_eq!(
        (
            setting.ardia_profile.as_str(),
            setting.ardia_profile_name.as_str()
        ),
        ("p-work-1", "Work"),
        "the new profile is not selected"
    );
}

#[gpui::test]
fn a_refused_new_profile_keeps_the_dialog_with_the_reason(cx: &mut TestAppContext) {
    let mut page = open(cx);
    *page.ops.create.lock().unwrap() = Err("An Ardia profile called 'Work' already exists.".into());
    page.enable();
    page.click("mono-browser-new-profile");
    page.type_new_profile("Work");
    page.click("ardia-new-profile-create");
    assert!(page.on("ardia-new-profile-dialog") && page.on("ardia-new-profile-error"));
    assert!(!page.on("mono-browser-new-profile-created"));
    page.click("ardia-new-profile-cancel");
    assert!(!page.on("ardia-new-profile-dialog"));
}

#[gpui::test]
fn new_ardia_profile_is_disabled_while_ardia_is_closed(cx: &mut TestAppContext) {
    let mut page = open(cx);
    *page.ops.profiles.lock().unwrap() = Err(Readiness::NotRunning);
    page.enable();
    assert!(page.on("mono-browser-new-profile"), "shown, but disabled");
    page.click("mono-browser-new-profile");
    assert!(!page.on("ardia-new-profile-dialog"));
    assert!(page.ops.creates.lock().unwrap().is_empty());
}

#[gpui::test]
fn a_closed_ardia_offers_start_ardia_where_zptah_can_launch_it(cx: &mut TestAppContext) {
    let mut page = open(cx);
    *page.ops.profiles.lock().unwrap() = Err(Readiness::NotRunning);
    page.enable();
    assert!(page.on("mono-browser-ardia-start"));
    assert!(!page.on("mono-browser-ardia-open"));
    page.click("mono-browser-ardia-start");
    assert_eq!(*page.ops.started.lock().unwrap(), 1);
    // It started, so its profiles are listed now and the button is gone.
    assert_eq!(page.ui(|u| u.ardia.listed().len()), 2);
    assert!(!page.on("mono-browser-ardia-start"));
    assert!(
        page.on("mono-browser-ardia-running"),
        "zptah started it, so it can quit it"
    );
}

#[gpui::test]
fn a_failed_start_shows_why_and_keeps_the_button(cx: &mut TestAppContext) {
    let mut page = open(cx);
    *page.ops.profiles.lock().unwrap() = Err(Readiness::NotRunning);
    *page.ops.start.lock().unwrap() = Err(Readiness::DidntStart);
    page.enable();
    page.click("mono-browser-ardia-start");
    assert!(page.on("mono-browser-ardia-error"));
    assert!(page.on("mono-browser-ardia-start"));
}

#[gpui::test]
fn a_closed_ardia_says_open_ardia_where_zptah_cannot_launch_it(cx: &mut TestAppContext) {
    let mut page = open(cx);
    *page.ops.profiles.lock().unwrap() = Err(Readiness::NotRunning);
    *page.ops.can_launch.lock().unwrap() = false;
    page.enable();
    assert!(page.on("mono-browser-ardia-open"));
    assert!(!page.on("mono-browser-ardia-start"));
    assert_eq!(*page.ops.started.lock().unwrap(), 0);
}

#[gpui::test]
fn the_saved_profile_is_the_current_choice_even_when_the_list_cannot_be_read(
    cx: &mut TestAppContext,
) {
    let mut page = open(cx);
    page.enable();
    page.choose("p-work-1");
    *page.ops.profiles.lock().unwrap() = Err(Readiness::NotRunning);
    page.click("mono-browser-ardia-retry");
    assert!(page.ui(|u| u.ardia.listed().is_empty()));
    let choices = page.s.manager.read_with(&page.visual, |m, _| {
        m.browser_ardia_choices()
            .into_iter()
            .map(|c| (c.value, c.label.to_string(), c.checked))
            .collect::<Vec<_>>()
    });
    assert_eq!(choices, [("p-work-1".to_owned(), "Work".to_owned(), true)]);
    // The saved one is still listed, and a valid id always takes effect.
    assert!(page.on("mono-browser-profile-0"));
    page.choose("default");
    assert_eq!(page.setting().unwrap().ardia_profile, "default");
    page.choose("../etc");
    assert_eq!(page.setting().unwrap().ardia_profile, "default");
}

#[gpui::test]
fn another_mono_on_the_same_profile_gets_a_warning(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    page.choose("p-work-1");
    assert!(!page.on("mono-browser-shared-warning"));
    page.manager(|m, cx| {
        let other = m.roster.create(Vec::new()).id.clone();
        let mono = m.roster.get_mut(&other).unwrap();
        mono.name = "Other".into();
        mono.browser = Some(MonoBrowser {
            enabled: true,
            ardia_profile: "p-work-1".into(),
            ..Default::default()
        });
        cx.notify();
    });
    assert!(page.on("mono-browser-shared-warning"));
}

#[gpui::test]
fn choosing_a_profile_alone_makes_the_browser_active(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    assert!(!page.setting().unwrap().active(), "no profile yet");
    page.choose("p-work-1");
    let setting = page.setting().unwrap();
    assert!(
        setting.active(),
        "the profile alone makes it active; Ardia's readiness is checked live"
    );
    // The Mono's rules now carry the browser paragraph for the chosen profile.
    let rules = page.s.manager.read_with(&page.visual, |m, _| {
        monocode_core::mono::instructions(
            m.roster.get(&page.s.id).unwrap(),
            std::path::Path::new("/bin/app"),
        )
    });
    assert!(rules.contains("## Browser") && rules.contains("(\"Work\")"));
    assert!(!rules.to_lowercase().contains("playwright"));
}

#[gpui::test]
fn the_idle_quit_defaults_to_ten_minutes_and_is_applied_when_the_page_opens(
    cx: &mut TestAppContext,
) {
    let mut page = open(cx);
    page.enable();
    assert_eq!(page.ui(|u| u.ardia.idle_minutes), 10);
    assert_eq!(page.ops.idle.lock().unwrap().last(), Some(&10));
    assert_eq!(page.saved_idle(), None, "the default is not written");
}

#[gpui::test]
fn a_saved_idle_quit_is_read_back_and_applied_when_the_page_opens(cx: &mut TestAppContext) {
    let mut page = open(cx);
    locked(&page.s.store)
        .unwrap()
        .save_setting(IDLE_SETTING_KEY, "30")
        .unwrap();
    page.enable();
    assert_eq!(page.ui(|u| u.ardia.idle_minutes), 30);
    assert_eq!(page.ops.idle.lock().unwrap().last(), Some(&30));
}

#[gpui::test]
fn saving_the_idle_quit_writes_the_store_key_and_applies_it_and_zero_means_never(
    cx: &mut TestAppContext,
) {
    let mut page = open(cx);
    page.enable();
    page.type_into("browser-idle-minutes", "25");
    page.click("mono-browser-idle-save");
    assert_eq!(page.saved_idle().as_deref(), Some("25"));
    assert_eq!(page.ops.idle.lock().unwrap().last(), Some(&25));
    assert_eq!(page.ui(|u| u.ardia.idle_minutes), 25);
    page.type_into("browser-idle-minutes", " 0 ");
    page.click("mono-browser-idle-save");
    assert_eq!(page.saved_idle().as_deref(), Some("0"));
    assert_eq!(page.ops.idle.lock().unwrap().last(), Some(&0));
}

#[gpui::test]
fn an_idle_quit_that_is_not_a_number_is_refused_and_changes_nothing(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    for bad in ["soon", "-5", "", "99999999"] {
        page.type_into("browser-idle-minutes", bad);
        page.click("mono-browser-idle-save");
        assert!(page.ui(|u| u.error().is_some()), "{bad:?}");
        assert_eq!(page.saved_idle(), None, "{bad:?}");
    }
    assert_eq!(page.ops.idle.lock().unwrap().last(), Some(&10));
}

#[gpui::test]
fn the_page_says_that_ardias_control_lets_any_local_program_drive_the_browser(
    cx: &mut TestAppContext,
) {
    let mut page = open(cx);
    page.enable();
    assert!(page.on("mono-browser-control-note"));
    assert!(browser_ardia::CONTROL_NOTE.contains("any local program"));
}

#[gpui::test]
fn a_system_with_no_private_upload_folder_says_uploads_are_not_available(cx: &mut TestAppContext) {
    let mut works = open(cx);
    works.enable();
    assert!(!works.on("mono-browser-uploads-note"), "uploads work here");
    let mut page = open(cx);
    *page.ops.uploads.lock().unwrap() = false;
    page.enable();
    assert!(page.on("mono-browser-uploads-note"));
    assert!(browser_ardia::NO_UPLOADS_NOTE.contains("Uploads are not available on this system"));
}

#[gpui::test]
fn safety_rules_can_be_edited_and_invalid_origins_are_refused(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    assert!(page.setting().unwrap().blocked_origins.is_empty());

    // The lists are far below the fold of the test window, so the actions are called directly;
    // the buttons call the same methods.
    page.type_into("browser-blocked-add", "Bank.Example");
    page.manager(|m, cx| m.browser_add_origin(browser_ui::OriginList::Blocked, cx));
    let blocked = page.setting().unwrap().blocked_origins;
    assert_eq!(blocked, ["https://bank.example"]);

    page.type_into("browser-blocked-add", "*.wildcard.example");
    page.manager(|m, cx| m.browser_add_origin(browser_ui::OriginList::Blocked, cx));
    assert!(page.ui(|u| u.error().is_some()));
    assert_eq!(page.setting().unwrap().blocked_origins.len(), 1);

    page.manager(|m, cx| m.browser_remove_origin(browser_ui::OriginList::Blocked, 0, cx));
    assert!(page.setting().unwrap().blocked_origins.is_empty());

    page.type_into("browser-allowed-add", "https://docs.example/some/page");
    page.manager(|m, cx| m.browser_add_origin(browser_ui::OriginList::Allowed, cx));
    assert_eq!(
        page.setting().unwrap().allowed_origins,
        ["https://docs.example"]
    );
    page.manager(|m, cx| m.browser_remove_origin(browser_ui::OriginList::Allowed, 0, cx));
    assert!(page.setting().unwrap().allowed_origins.is_empty());

    // Trusted sites are their own list: adding one leaves the allowed list (a restriction) empty.
    page.type_into("browser-trusted-add", "chatgpt.com");
    page.manager(|m, cx| m.browser_add_origin(browser_ui::OriginList::Trusted, cx));
    let setting = page.setting().unwrap();
    assert_eq!(setting.trusted_origins, ["https://chatgpt.com"]);
    assert!(setting.allowed_origins.is_empty());
    assert_eq!(setting.policy().trusted_origins, ["https://chatgpt.com"]);
    page.manager(|m, cx| m.browser_remove_origin(browser_ui::OriginList::Trusted, 0, cx));
    assert!(page.setting().unwrap().trusted_origins.is_empty());
}

#[gpui::test]
fn the_trust_selector_offers_read_only_act_for_me_and_full_auto(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    // The old "ask before send, post, delete or pay" switch and its read-only note are gone.
    assert!(!page.on("mono-browser-confirm") && !page.on("mono-browser-full-access-note"));
    for trust in BrowserLevel::ALL {
        let selector = browser_ui::trust_selector(trust);
        assert!(page.on(selector), "{selector}");
    }
    // The "ask every action" and "autonomous" choices are gone.
    assert!(!page.on("mono-browser-trust-ask-risky") && !page.on("mono-browser-trust-autonomous"));
    // Each row has its own explanation, and one note says what is enforced.
    for selector in [
        "mono-browser-trust-read-only-text",
        "mono-browser-trust-act-text",
        "mono-browser-trust-note",
    ] {
        assert!(page.on(selector), "{selector}");
    }
    assert_eq!(page.setting().unwrap().trust, BrowserLevel::Act);

    for trust in [BrowserLevel::ReadOnly, BrowserLevel::Act] {
        // The rows are far below the fold of the test window, so the row's action is called
        // directly; the click calls the same method.
        page.manager(|m, cx| m.browser_set_trust(trust, cx));
        assert_eq!(page.setting().unwrap().trust, trust);
    }
}

#[gpui::test]
fn full_auto_is_set_only_after_its_warning_is_confirmed(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    assert!(page.on(browser_ui::trust_selector(BrowserLevel::FullAuto)));
    assert!(!page.on("mono-browser-full-auto-warning"));

    // Picking it shows the warning and changes nothing yet.
    page.manager(|m, cx| m.browser_set_trust(BrowserLevel::FullAuto, cx));
    assert_eq!(page.setting().unwrap().trust, BrowserLevel::Act);
    assert!(page.on("mono-browser-full-auto-warning"));
    assert!(page.on("mono-browser-full-auto-confirm"));

    // Cancel keeps Act for me.
    page.manager(|m, cx| m.browser_confirm_full_auto(false, cx));
    assert_eq!(page.setting().unwrap().trust, BrowserLevel::Act);
    assert!(!page.on("mono-browser-full-auto-warning"));

    // Confirming sets it, and the warning stays on the page as a note.
    page.manager(|m, cx| m.browser_set_trust(BrowserLevel::FullAuto, cx));
    page.manager(|m, cx| m.browser_confirm_full_auto(true, cx));
    assert_eq!(page.setting().unwrap().trust, BrowserLevel::FullAuto);
    assert!(page.on("mono-browser-full-auto-note"));
    assert!(!page.on("mono-browser-full-auto-warning"));

    // A confirm with no open warning does nothing.
    page.manager(|m, cx| m.browser_set_trust(BrowserLevel::Act, cx));
    page.manager(|m, cx| m.browser_confirm_full_auto(true, cx));
    assert_eq!(page.setting().unwrap().trust, BrowserLevel::Act);
}

#[gpui::test]
fn a_stored_legacy_level_reads_as_act_for_me_and_an_unknown_one_as_read_only(
    cx: &mut TestAppContext,
) {
    use super::browser_ui::{CHOICES, trust_label};
    use monocode_core::mono::browser::copy::Lang;
    assert_eq!(
        CHOICES,
        [
            BrowserLevel::ReadOnly,
            BrowserLevel::Act,
            BrowserLevel::FullAuto
        ]
    );
    for (stored, shown) in [
        ("full-auto", BrowserLevel::FullAuto),
        ("fullAuto", BrowserLevel::FullAuto),
        ("autonomous", BrowserLevel::Act),
        ("askRisky", BrowserLevel::Act),
        ("ask-every", BrowserLevel::Act),
        ("readOnly", BrowserLevel::ReadOnly),
        // An unknown value never reads as a level that acts.
        ("someFutureLevel", BrowserLevel::ReadOnly),
    ] {
        let loaded: MonoBrowser =
            serde_json::from_str(&format!(r#"{{"enabled":true,"trust":"{stored}"}}"#)).unwrap();
        assert_eq!(loaded.trust, shown, "{stored}");
    }
    assert_eq!(trust_label(BrowserLevel::Act, Lang::En), "Act for me");
    assert_eq!(trust_label(BrowserLevel::ReadOnly, Lang::En), "Read only");
    assert_ne!(
        trust_label(BrowserLevel::Act, Lang::Vi),
        trust_label(BrowserLevel::Act, Lang::En)
    );
    let mut page = open(cx);
    page.enable();
    assert!(page.on(browser_ui::trust_selector(BrowserLevel::Act)));
}

#[gpui::test]
fn changing_the_level_reconfigures_the_gate_and_keeps_it(cx: &mut TestAppContext) {
    use monocode_core::mono::browser::gate::Policy;
    let mut page = open(cx);
    page.enable();
    let before = page.setting().unwrap().server_key().1.to_owned();
    page.manager(|m, cx| m.browser_edit(cx, |b| b.trust = BrowserLevel::ReadOnly));
    let setting = page.setting().unwrap();
    assert_eq!(setting.trust, BrowserLevel::ReadOnly);
    assert_eq!(setting.server_key().1, before);
    // The level is not part of the gate's shape, so choosing one never drops the gate.
    let mut other = setting.clone();
    other.trust = BrowserLevel::Act;
    assert_eq!(setting.server_key(), other.server_key());
    assert_eq!(
        Policy::ardia(setting.trust, setting.blocked_origins.clone()).trust,
        BrowserLevel::ReadOnly
    );
}

#[gpui::test]
fn the_activity_log_lists_this_monos_browser_calls(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    assert!(page.on("mono-browser-audit-empty"));
    let entry = browser::audit_entry(
        "mcp__playwright_browser__browser_navigate",
        r#"{"url":"https://a.example/"}"#,
        page.s.session,
    )
    .unwrap();
    page.secrets().record(&page.s.id, &entry).unwrap();
    page.manager(|m, cx| m.browser_refresh(cx));
    assert!(page.on("mono-browser-audit-0") && !page.on("mono-browser-audit-empty"));
}

#[gpui::test]
fn deleting_a_mono_deletes_its_activity(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    page.choose("p-work-1");
    let entry = browser::audit_entry("mcp__playwright_browser__browser_click", "{}", 1).unwrap();
    page.secrets().record(&page.s.id, &entry).unwrap();
    let id = page.s.id.clone();
    page.manager(|m, cx| m.remove_mono(&id, cx));
    assert!(page.secrets().recent(&id, 10).is_empty());
}

#[gpui::test]
fn the_reason_a_launch_could_not_attach_the_browser_is_shown_on_the_tab(cx: &mut TestAppContext) {
    let mut page = open(cx);
    page.enable();
    let id = page.s.id.clone();
    assert!(!page.on("mono-browser-attach-error"));
    browser::server::servers()
        .set_attach_error(&id, Some("the zptah Browser link is not running".into()));
    page.manager(|m, cx| m.browser_refresh(cx));
    assert!(page.on("mono-browser-attach-error"));
    browser::server::servers().set_attach_error(&id, None);
    page.manager(|m, cx| m.browser_refresh(cx));
    assert!(!page.on("mono-browser-attach-error"));
}

// ---- A Mono's Site adapters page (its exceptions) ----

/// An element id built at run time, as the tap helpers want it.
fn leak(id: String) -> &'static str {
    Box::leak(id.into_boxed_str())
}

impl Page {
    fn open_sites(&mut self) {
        click(&mut self.visual, "mono-settings-Site adapters");
        self.settle();
    }
    fn tap_site(&mut self, selector: &'static str) {
        tap_in(&mut self.visual, selector, "mono-sites-page");
        self.settle();
    }
    fn site(&self) -> SiteRules {
        self.setting().map(|b| b.site).unwrap_or_default()
    }
}

/// The global rules are shared by the process: a test puts them back.
struct ResetGlobal;
impl Drop for ResetGlobal {
    fn drop(&mut self) {
        rules::set_global_rules(SiteRules::default());
    }
}

/// Adapter health is recorded process-wide too: a test that asserts on it starts with none
/// recorded, whatever ran before it in this process, and leaves none behind.
struct FreshHealth;
impl FreshHealth {
    fn new() -> Self {
        rules::clear_health();
        Self
    }
}
impl Drop for FreshHealth {
    fn drop(&mut self) {
        rules::clear_health();
    }
}

#[gpui::test]
fn the_site_adapters_page_lists_the_switch_the_channels_and_the_bundled_adapters(
    cx: &mut TestAppContext,
) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    assert!(page.on("mono-sites-page"));
    assert!(page.on("mono-sites-reads"));
    for (channel, _) in rules::CHANNELS {
        let id = leak(format!("mono-sites-channel-{channel}"));
        assert!(page.on(id), "{id}");
    }
    assert!(page.on("mono-sites-adapter-hn.top"));
    assert!(page.on("mono-sites-health-hn.top"));
    assert!(
        page.on("mono-sites-check-hn.top"),
        "a public adapter can be checked"
    );
    assert!(
        !page.on("mono-sites-check-hn.front"),
        "a browser adapter has no standalone check"
    );
    // A Mono follows the global setting until it makes an exception.
    assert!(page.on("mono-sites-exceptions"));
    for none in [
        "mono-sites-reset-all",
        "mono-sites-differs-hn.top",
        "mono-sites-reset-adapter-hn.top",
    ] {
        assert!(!page.on(none), "{none}");
    }
    // Nothing user-added or proposed exists yet, so there is nothing to show for it.
    for none in ["mono-sites-user", "mono-sites-proposed"] {
        assert!(!page.on(none), "{none}");
    }
    assert!(
        page.setting().is_none(),
        "looking at the page saves nothing, and every read is on"
    );
}

#[gpui::test]
fn the_structured_site_reads_switch_is_per_mono_and_on_by_default(cx: &mut TestAppContext) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    assert!(!page.site().reads_off);
    page.tap_site("mono-sites-reads");
    assert!(page.site().reads_off, "the Mono's reads are off");
    page.tap_site("mono-sites-reads");
    assert!(!page.site().reads_off);
}

#[gpui::test]
fn a_monos_switch_is_an_exception_that_shows_and_resets_to_the_global_choice(
    cx: &mut TestAppContext,
) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    page.tap_site("mono-sites-adapter-hn.top");
    assert_eq!(page.site().adapters.get("hn.top"), Some(&false));
    assert!(rules::global_rules().adapters.is_empty(), "this Mono only");
    page.tap_site("mono-sites-channel-youtube");
    assert_eq!(page.site().channels.get("youtube"), Some(&false));
    // Both differ from the global setting, so the page says so and offers to reset them.
    for shown in [
        "mono-sites-differs-hn.top",
        "mono-sites-reset-adapter-hn.top",
        "mono-sites-reset-channel-youtube",
        "mono-sites-reset-all",
    ] {
        assert!(page.on(shown), "{shown}");
    }
    page.tap_site("mono-sites-reset-adapter-hn.top");
    assert!(!page.site().adapters.contains_key("hn.top"));
    assert!(!page.on("mono-sites-differs-hn.top"));
    page.tap_site("mono-sites-reset-channel-youtube");
    assert!(page.site().channels.is_empty());
    assert!(!page.on("mono-sites-reset-all"), "no exception is left");
}

#[gpui::test]
fn a_mono_follows_the_global_choice_and_keeps_only_what_differs_from_it(cx: &mut TestAppContext) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    page.manager(|m, cx| m.browser_sites_set_adapter(SiteScope::Global, "arxiv.search", false, cx));
    assert_eq!(
        rules::global_rules().adapters.get("arxiv.search"),
        Some(&false)
    );
    // The Mono sees the global choice without keeping a copy of it.
    assert!(
        !page
            .site()
            .adapter_on(&rules::global_rules(), "arxiv.search")
    );
    assert!(!page.site().adapters.contains_key("arxiv.search"));
    // Turning it on for this Mono is an exception; turning it off again says what the global
    // setting says, so nothing is kept.
    page.tap_site("mono-sites-adapter-arxiv.search");
    assert_eq!(page.site().adapters.get("arxiv.search"), Some(&true));
    assert!(page.on("mono-sites-differs-arxiv.search"));
    page.tap_site("mono-sites-adapter-arxiv.search");
    assert!(
        !page.site().adapters.contains_key("arxiv.search"),
        "a choice equal to the global one is dropped"
    );
    // "Reset all to global" clears every exception and leaves the Mono's own switch.
    page.tap_site("mono-sites-reads");
    page.tap_site("mono-sites-adapter-hn.top");
    page.tap_site("mono-sites-channel-hn");
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Mono, "hn.top", "limit", "7", cx));
    let mine = page.site();
    assert!(mine.reads_off && !mine.adapters.is_empty() && !mine.channels.is_empty());
    assert!(!mine.options.is_empty());
    page.tap_site("mono-sites-reset-all");
    let after = page.site();
    assert!(after.reads_off, "the Mono's own switch stays");
    assert!(after.adapters.is_empty() && after.channels.is_empty() && after.options.is_empty());
    // The choices for all Monos are left as they were.
    assert_eq!(
        rules::global_rules().adapters.get("arxiv.search"),
        Some(&false)
    );
}

#[gpui::test]
fn a_default_equal_to_the_global_one_is_dropped_and_a_reset_refills_the_field(
    cx: &mut TestAppContext,
) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Global, "hn.top", "limit", "7", cx));
    page.tap_site("mono-sites-options-hn.top");
    let key = format!("site-option:{}:hn.top:limit", page.s.id);
    let shown = |page: &Page| {
        page.s
            .manager
            .read_with(&page.visual, |m, cx| m.value(&key, cx))
    };
    assert_eq!(shown(&page), "7", "the field starts at the global default");
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Mono, "hn.top", "limit", "7", cx));
    assert!(
        !page.site().options.contains_key("hn.top"),
        "the same value as the global one is no exception"
    );
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Mono, "hn.top", "limit", "9", cx));
    assert_eq!(page.site().options["hn.top"]["limit"], "9");
    let reset = leak(format!("mono-sites-option-reset-{key}"));
    assert!(page.on(reset), "the option row offers a reset");
    page.tap_site(reset);
    assert!(!page.site().options.contains_key("hn.top"));
    assert_eq!(
        shown(&page),
        "7",
        "the field shows the global default again"
    );
    assert_eq!(rules::global_rules().options["hn.top"]["limit"], "7");
}

#[gpui::test]
fn a_mono_can_override_a_global_default_back_to_the_adapters_own(cx: &mut TestAppContext) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Global, "hn.top", "limit", "7", cx));
    page.tap_site("mono-sites-options-hn.top");
    let key = format!("site-option:{}:hn.top:limit", page.s.id);
    let shown = |page: &Page| {
        page.s
            .manager
            .read_with(&page.visual, |m, cx| m.value(&key, cx))
    };
    let adapter_default = Registry::bundled()
        .get("hn.top")
        .unwrap()
        .options()
        .into_iter()
        .find(|o| o.name == "limit")
        .unwrap()
        .default;
    assert_ne!(adapter_default, "7");
    // The user types the adapter's default into the field and saves.
    page.type_into(&key, &adapter_default);
    page.manager(|m, cx| {
        m.browser_sites_set_option(SiteScope::Mono, "hn.top", "limit", &adapter_default, cx)
    });
    assert_eq!(
        page.site().options["hn.top"]["limit"],
        adapter_default,
        "the adapter's own default is kept as this Mono's choice"
    );
    let mono = page.site();
    assert_eq!(
        mono.option(&rules::global_rules(), "hn.top", "limit"),
        Some(adapter_default.as_str()),
        "the Mono reads with its own value, not the global 7"
    );
    assert_eq!(
        mono.exceptions(&rules::global_rules(), &Registry::bundled())
            .options,
        [("hn.top".to_owned(), "limit".to_owned())]
    );
    assert_eq!(shown(&page), adapter_default);
    assert!(
        page.on(leak(format!("mono-sites-option-reset-{key}"))),
        "the row offers Reset to global"
    );
}

#[gpui::test]
fn a_global_default_change_refreshes_the_option_field_of_a_mono_that_follows_it(
    cx: &mut TestAppContext,
) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    page.tap_site("mono-sites-options-hn.top");
    let key = format!("site-option:{}:hn.top:limit", page.s.id);
    let shown = |page: &Page| {
        page.s
            .manager
            .read_with(&page.visual, |m, cx| m.value(&key, cx))
    };
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Global, "hn.top", "limit", "7", cx));
    assert_eq!(
        shown(&page),
        "7",
        "the field follows the new global default"
    );
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Global, "hn.top", "limit", "6", cx));
    assert_eq!(shown(&page), "6");
    // A Mono that chose its own value keeps showing it.
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Mono, "hn.top", "limit", "9", cx));
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Global, "hn.top", "limit", "5", cx));
    assert_eq!(shown(&page), "9");
    assert_eq!(page.site().options["hn.top"]["limit"], "9");
}

#[gpui::test]
fn a_private_list_read_shows_a_warning_on_the_mono_page(cx: &mut TestAppContext) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    for command in [
        "linkedin.connections",
        "reddit.upvoted",
        "twitter.bookmarks",
    ] {
        let id = leak(format!("mono-sites-warning-{command}"));
        assert!(page.on(id), "{id}");
    }
    for command in ["linkedin.profile", "hn.top"] {
        let id = leak(format!("mono-sites-warning-{command}"));
        assert!(!page.on(id), "{id}");
    }
}

#[gpui::test]
fn check_runs_site_check_and_the_health_shows_ok_changed_or_not_checked(cx: &mut TestAppContext) {
    let _reset = ResetGlobal;
    let _health = FreshHealth::new();
    let mut page = open(cx);
    page.open_sites();
    assert!(rules::health_of("hn.top").is_none());
    page.tap_site("mono-sites-check-hn.top");
    assert_eq!(*page.ops.checked.lock().unwrap(), ["hn.top"]);
    assert_eq!(rules::health_of("hn.top").unwrap().state, HealthState::Ok);
    page.tap_site("mono-sites-check-hn.search");
    let changed = rules::health_of("hn.search").unwrap();
    assert_eq!(changed.state, HealthState::Changed);
    assert!(changed.detail.contains("shape"));
    // Check all runs every public adapter once, none twice at the same time.
    page.tap_site("mono-sites-check-all");
    let checked = page.ops.checked.lock().unwrap().clone();
    assert!(checked.contains(&"hn.item".to_owned()), "{checked:?}");
    assert!(
        !checked.contains(&"hn.front".to_owned()),
        "a browser adapter is checked by a Mono: {checked:?}"
    );
    assert!(page.ui(|ui| ui.sites.checking_none()));
}

#[gpui::test]
fn the_public_channels_show_the_installed_tools_and_the_pinned_yt_dlp(cx: &mut TestAppContext) {
    let _reset = ResetGlobal;
    let ops = Fake::default();
    *ops.tools.lock().unwrap() = ToolStatus {
        ytdlp: YtDlp::Other("2020.01.01".into()),
    };
    let mut page = open_with(cx, ops);
    page.open_sites();
    page.manager(|m, cx| m.browser_refresh(cx));
    let tools = page.ui(|ui| ui.sites.tools().cloned()).expect("read");
    assert_eq!(tools.ytdlp, YtDlp::Other("2020.01.01".into()));
}

#[gpui::test]
fn adapter_defaults_are_saved_checked_and_refused_when_wrong(cx: &mut TestAppContext) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    page.tap_site("mono-sites-options-youtube.transcript");
    let key = format!("site-option:{}:youtube.transcript:lang", page.s.id);
    page.type_into(&key, "vi");
    page.manager(|m, cx| {
        m.browser_sites_set_option(SiteScope::Mono, "youtube.transcript", "lang", "vi", cx)
    });
    assert_eq!(page.site().options["youtube.transcript"]["lang"], "vi");
    page.manager(|m, cx| {
        m.browser_sites_set_option(SiteScope::Mono, "hn.top", "limit", "9999", cx)
    });
    assert!(
        page.ui(|ui| ui.sites.error().is_some()),
        "a limit over the adapter's maximum is refused"
    );
    assert!(!page.site().options.contains_key("hn.top"));
    page.manager(|m, cx| m.browser_sites_set_option(SiteScope::Mono, "hn.top", "limit", "7", cx));
    assert_eq!(page.site().options["hn.top"]["limit"], "7");
    assert!(page.ui(|ui| ui.sites.error().is_none()));
}

#[gpui::test]
fn the_page_says_when_the_browser_is_off_and_a_remote_change_keeps_the_site_choices(
    cx: &mut TestAppContext,
) {
    let _reset = ResetGlobal;
    let mut page = open(cx);
    page.open_sites();
    assert!(page.on("mono-sites-browser-off"));
    page.tap_site("mono-sites-adapter-hn.top");
    let before = page.site();
    // Turning the browser on and off again (as a remote device may) keeps the choices.
    page.manager(|m, cx| m.browser_edit(cx, |b| b.enabled = true));
    page.manager(|m, cx| m.browser_edit(cx, |b| b.enabled = false));
    assert_eq!(page.site(), before);
    page.manager(|m, cx| m.browser_edit(cx, |b| b.enabled = true));
    page.settle();
    assert!(!page.on("mono-sites-browser-off"));
}

// ---- Settings > Browser > Site adapters (all Monos) ----

/// The height of the Settings window of these tests, in pixels (an ordinary window:
/// [`Global::tap`] scrolls the target row into view, so the list can grow with every adapter).
const GLOBAL_HEIGHT: f32 = 1000.;

/// The app's Settings window with the Site adapters page drawing through the test's Monos manager.
struct Global {
    s: Setup,
    visual: VisualTestContext,
    window: gpui::WindowHandle<SettingsView>,
    ops: Arc<Fake>,
    profiles: gpui::Entity<ArdiaProfilesSettings>,
}

fn open_global(cx: &mut TestAppContext, start: Section) -> Global {
    open_global_with(cx, start, |_, _| {})
}

/// [`open_global`] after `prepare` set up the Monos and the fake.
fn open_global_with(
    cx: &mut TestAppContext,
    start: Section,
    prepare: impl FnOnce(&Setup, &Fake),
) -> Global {
    let s = setup(cx);
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        crate::input::bind(cx);
        crate::popover::bind(cx);
    });
    cx.update(crate::monos::settings_pages::register);
    let ops = Arc::new(Fake::default());
    s.manager
        .update(cx, |m, _| m.browser_ui.use_fakes(ops.clone()));
    prepare(&s, &ops);
    let manager = s.manager.clone();
    let profiles = cx.new(|cx| ArdiaProfilesSettings::new(s.manager.clone(), cx));
    let (page, fake) = (profiles.clone(), ops.clone());
    let store = crate::settings::cloud_env::StoreHandle(s.store.clone());
    let window = cx.update(|cx| {
        cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                    gpui::point(gpui::px(0.), gpui::px(0.)),
                    gpui::size(gpui::px(1200.), gpui::px(GLOBAL_HEIGHT)),
                ))),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| {
                    let mut view = SettingsView::new(
                        start,
                        crate::settings::Preferences::default(),
                        crate::settings::SettingsContext {
                            store: Some(store),
                            ..Default::default()
                        },
                        cx,
                    );
                    view.stop_discovery_for_test();
                    view.set_ardia_profiles(page.into(), fake, cx);
                    let sites = cx.new(|cx| SiteAdaptersSettings::new(manager.clone(), cx));
                    view.set_site_adapters(sites.into(), cx);
                    view
                })
            },
        )
        .unwrap()
    });
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    visual.refresh().unwrap();
    Global {
        s,
        visual,
        window,
        ops,
        profiles,
    }
}

impl Global {
    fn on(&mut self, selector: &'static str) -> bool {
        self.visual.debug_bounds(selector).is_some()
    }
    /// Scrolls the page with the mouse wheel until `selector` is well inside the window.
    fn scroll_to(&mut self, selector: &'static str) {
        use gpui::{ScrollDelta, ScrollWheelEvent, point, px};
        let height = px(GLOBAL_HEIGHT);
        for _ in 0..400 {
            self.visual.refresh().unwrap();
            let Some(target) = self.visual.debug_bounds(selector) else {
                break;
            };
            let y = target.center().y;
            if y > px(120.) && y < height - px(60.) {
                break;
            }
            let dy = if y > height / 2. { -300. } else { 300. };
            self.visual.simulate_event(ScrollWheelEvent {
                position: point(px(700.), height / 2.),
                delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                ..Default::default()
            });
            self.visual.run_until_parked();
        }
    }
    fn tap(&mut self, selector: &'static str) {
        self.scroll_to(selector);
        click(&mut self.visual, selector);
        self.visual.run_until_parked();
        self.visual.refresh().unwrap();
    }
    fn manager<R>(&mut self, f: impl FnOnce(&mut Monos, &mut Context<Monos>) -> R) -> R {
        let r = self.s.manager.update(&mut self.visual, f);
        self.visual.run_until_parked();
        self.visual.refresh().unwrap();
        r
    }
    fn saved(&self) -> Option<SiteRules> {
        locked(&self.s.store)
            .unwrap()
            .setting(rules::GLOBAL_KEY)
            .unwrap()
            .map(|text| SiteRules::parse(&text))
    }
}

#[gpui::test]
fn the_site_adapters_page_of_settings_lists_every_channel_and_adapter_for_all_monos(
    cx: &mut TestAppContext,
) {
    let _reset = ResetGlobal;
    let mut page = open_global(cx, Section::General);
    assert!(!page.on("global-sites-page"));
    // The rail lists it under Browser (`settings::model` and the shell's rail test); selecting it
    // shows the page.
    page.window
        .update(&mut page.visual, |view, _, cx| {
            view.select_section(Section::SiteAdapters, cx)
        })
        .unwrap();
    page.visual.run_until_parked();
    page.visual.refresh().unwrap();
    assert!(page.on("settings-page-header"));
    assert!(page.on("global-sites-page"));
    for (channel, _) in rules::CHANNELS {
        let id = leak(format!("global-sites-channel-{channel}"));
        assert!(page.on(id), "{id}");
    }
    for command in ["hn.top", "github.repo", "youtube.transcript", "hn.front"] {
        for what in ["adapter", "health", "options"] {
            let id = leak(format!("global-sites-{what}-{command}"));
            assert!(page.on(id), "{id}");
        }
    }
    assert!(page.on("global-sites-check-hn.top"));
    assert!(page.on("global-sites-check-all"));
    assert!(
        !page.on("global-sites-check-hn.front"),
        "a browser adapter has no standalone check"
    );
    // It is the page of all Monos: no Mono switch and nothing to reset to.
    for none in [
        "global-sites-reads",
        "global-sites-exceptions",
        "global-sites-reset-all",
    ] {
        assert!(!page.on(none), "{none}");
    }
    assert!(page.saved().is_none(), "looking at it saves nothing");
}

#[gpui::test]
fn the_global_switches_are_saved_for_this_computer_and_live_for_every_mono(
    cx: &mut TestAppContext,
) {
    let _reset = ResetGlobal;
    let mut page = open_global(cx, Section::SiteAdapters);
    page.tap("global-sites-adapter-hn.top");
    assert_eq!(rules::global_rules().adapters.get("hn.top"), Some(&false));
    page.tap("global-sites-channel-youtube");
    assert_eq!(rules::global_rules().channels.get("youtube"), Some(&false));
    assert_eq!(page.saved(), Some(rules::global_rules()), "saved at once");
    // Every Mono sees it without a copy of its own.
    let mono = SiteRules::default();
    assert!(!mono.adapter_on(&rules::global_rules(), "hn.top"));
    assert!(!mono.channel_on(&rules::global_rules(), "youtube"));
    // Turning it back on is saved too.
    page.tap("global-sites-adapter-hn.top");
    assert_eq!(rules::global_rules().adapters.get("hn.top"), Some(&true));
    assert!(
        page.saved()
            .unwrap()
            .adapter_on(&SiteRules::default(), "hn.top")
    );
    // A change for all Monos puts nothing in a Mono's own setting.
    page.manager(|m, cx| m.browser_sites_set_adapter(SiteScope::Global, "hn.top", false, cx));
    let id = page.s.id.clone();
    let copied = page.s.manager.read_with(&page.visual, |m, _| {
        m.roster
            .get(&id)
            .and_then(|m| m.browser.clone())
            .map(|b| b.site.adapters.contains_key("hn.top"))
            .unwrap_or(false)
    });
    assert!(!copied, "the Mono keeps no copy of a choice made for all");
}

#[gpui::test]
fn the_global_page_checks_adapters_shows_health_and_saves_defaults(cx: &mut TestAppContext) {
    let _reset = ResetGlobal;
    let _health = FreshHealth::new();
    let mut page = open_global(cx, Section::SiteAdapters);
    assert!(rules::health_of("hn.top").is_none());
    page.tap("global-sites-check-hn.top");
    assert_eq!(*page.ops.checked.lock().unwrap(), ["hn.top"]);
    assert_eq!(rules::health_of("hn.top").unwrap().state, HealthState::Ok);
    page.tap("global-sites-check-hn.search");
    assert_eq!(
        rules::health_of("hn.search").unwrap().state,
        HealthState::Changed
    );
    page.tap("global-sites-check-all");
    let checked = page.ops.checked.lock().unwrap().clone();
    assert!(checked.contains(&"hn.item".to_owned()), "{checked:?}");
    assert!(!checked.contains(&"hn.front".to_owned()), "{checked:?}");
    // Defaults are checked against the adapter and saved for all Monos.
    page.tap("global-sites-options-youtube.transcript");
    assert!(page.on("global-sites-option-save-site-option:all:youtube.transcript:lang"));
    page.manager(|m, cx| {
        m.browser_sites_set_option(SiteScope::Global, "youtube.transcript", "lang", "vi", cx)
    });
    assert_eq!(
        rules::global_rules().options["youtube.transcript"]["lang"],
        "vi"
    );
    assert_eq!(page.saved(), Some(rules::global_rules()));
    page.manager(|m, cx| {
        m.browser_sites_set_option(SiteScope::Global, "hn.top", "limit", "9999", cx)
    });
    let (global_error, mono_error) = page.s.manager.read_with(&page.visual, |m, _| {
        (
            m.browser_ui.sites.global_error().map(str::to_owned),
            m.browser_ui.sites.error().map(str::to_owned),
        )
    });
    assert!(
        global_error.is_some(),
        "a limit over the maximum is refused"
    );
    assert!(mono_error.is_none(), "the Mono's page is not told");
    assert!(page.on("global-sites-error"));
    assert!(!rules::global_rules().options.contains_key("hn.top"));
}

#[gpui::test]
fn a_mono_creates_an_ardia_profile_and_keeps_its_own(cx: &mut TestAppContext) {
    let s = setup(cx);
    let ops = Arc::new(Fake::default());
    s.manager
        .update(cx, |m, _| m.browser_ui.use_fakes(ops.clone()));
    let before = s.manager.read_with(cx, |m, _| {
        m.roster.get(&s.id).and_then(|m| m.browser.clone())
    });
    let made = crate::monos::tests::call_now(
        &s,
        "profile-1",
        "ardia.createProfile",
        serde_json::json!({"name": "Second account"}),
        cx,
    )
    .unwrap();
    assert_eq!(
        made,
        serde_json::json!({"id": "p-new-1", "name": "Second account"})
    );
    assert_eq!(*ops.creates.lock().unwrap(), ["Second account"]);
    let after = s.manager.read_with(cx, |m, _| {
        m.roster.get(&s.id).and_then(|m| m.browser.clone())
    });
    assert_eq!(before, after, "the Mono's browser setting is the owner's");
    // Written to the Mono's action log.
    let logged = || {
        locked(&s.store)
            .unwrap()
            .mono_actions(
                &s.id,
                &monocode_core::mono::action_log::Filter {
                    limit: 50,
                    ..Default::default()
                },
            )
            .unwrap()
            .into_iter()
            .any(|e| e.action == "ardia.createProfile")
    };
    for _ in 0..400 {
        cx.run_until_parked();
        if logged() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(logged());
}

// ---- Settings > Browser > Ardia profiles, and the Slack Dot contact ----

/// Sets the Dot contact with `profile`.
fn set_dot(s: &Setup, profile: &str) {
    watch::Shared::for_store(&locked(&s.store).unwrap())
        .unwrap()
        .update(|state| {
            state.dots = vec![Dot {
                user_id: "U0123ABCD".into(),
                channel: "C1".into(),
                browser_profile: profile.into(),
                ..Dot::named("Dot")
            }];
        })
        .unwrap();
}

fn open_used(cx: &mut TestAppContext, start: Section, dot: &str, closed: bool) -> Global {
    let dot = dot.to_owned();
    let mut page = open_global_with(cx, start, move |s, ops| {
        set_dot(s, &dot);
        if closed {
            *ops.profiles.lock().unwrap() = Err(Readiness::NotRunning);
        }
    });
    page.manager(|m, cx| {
        let id = m.roster.monos[0].id.clone();
        m.roster.get_mut(&id).unwrap().browser = Some(MonoBrowser {
            enabled: true,
            ardia_profile: "p-work-1".into(),
            ardia_profile_name: "Work".into(),
            ..Default::default()
        });
        cx.notify();
    });
    page
}

impl Global {
    fn rows(&self) -> Vec<(String, bool, bool)> {
        self.profiles.read_with(&self.visual, |page, cx| {
            page.rows(cx)
                .into_iter()
                .map(|row| (row.name, !row.monos.is_empty(), !row.dots.is_empty()))
                .collect()
        })
    }
    fn dot_profile(&self) -> String {
        watch::Shared::for_store(&locked(&self.s.store).unwrap())
            .unwrap()
            .snapshot()
            .dots[0]
            .browser_profile
            .clone()
    }
    fn type_name(&mut self, field: gpui::Entity<crate::input::Input>, text: &str) {
        field.update(&mut self.visual, |f, cx| f.set_text(text.to_owned(), cx));
        self.visual.run_until_parked();
        self.visual.refresh().unwrap();
    }
}

#[gpui::test]
fn the_ardia_profiles_page_says_who_uses_each_profile(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::ArdiaProfiles, "work", false);
    assert!(page.on("ardia-profiles-page"));
    assert_eq!(
        page.rows(),
        [
            ("Personal".to_owned(), false, false),
            ("Work".to_owned(), true, true)
        ]
    );
    let used = page
        .profiles
        .read_with(&page.visual, |p, cx| p.rows(cx)[1].used_by());
    assert!(used.starts_with("Used by "), "{used}");
    let usage = page
        .profiles
        .read_with(&page.visual, |p, cx| p.rows(cx)[1].usage());
    assert!(usage.ends_with("Used for Dot: Dot"), "{usage}");
    assert!(!page.on("ardia-profiles-reason"));
}

#[gpui::test]
fn the_ardia_profiles_page_shows_saved_profiles_and_no_button_while_ardia_is_closed(
    cx: &mut TestAppContext,
) {
    let mut page = open_used(cx, Section::ArdiaProfiles, "Old one", true);
    assert_eq!(
        page.rows(),
        [
            ("Work".to_owned(), true, false),
            ("Old one".to_owned(), false, true)
        ]
    );
    assert!(page.on("ardia-profiles-reason"));
    page.tap("ardia-profiles-new");
    assert!(!page.on("ardia-new-profile-dialog"));
}

#[gpui::test]
fn a_profile_made_on_the_ardia_profiles_page_is_listed(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::ArdiaProfiles, "work", false);
    page.tap("ardia-profiles-new");
    let field = page
        .profiles
        .read_with(&page.visual, |p, cx| p.new_profile_name(cx))
        .expect("the dialog is open");
    page.type_name(field, "Second account");
    page.tap("ardia-new-profile-create");
    assert_eq!(*page.ops.creates.lock().unwrap(), ["Second account"]);
    assert!(!page.on("ardia-new-profile-dialog"));
    assert!(page.on("ardia-profiles-created"));
    assert_eq!(
        page.rows().last(),
        Some(&("Second account".to_owned(), false, false))
    );
}

#[gpui::test]
fn opening_a_dots_setup_keeps_a_profile_that_is_not_listed(cx: &mut TestAppContext) {
    for closed in [false, true] {
        let mut page = open_used(cx, Section::Integrations, "Old one", closed);
        page.tap("slack-open-0");
        page.scroll_to("settings-select-slack-dot-profile");
        assert!(page.on("settings-select-slack-dot-profile"));
        assert_eq!(page.dot_profile(), "Old one", "opening changes nothing");
    }
}

#[gpui::test]
fn the_dot_picker_saves_at_once_and_offers_only_profile_with_one(cx: &mut TestAppContext) {
    // Saved by name: the picker shows it as the listed "Work".
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    page.tap("slack-open-0");
    page.tap("settings-select-slack-dot-profile");
    // The list opens at its field, not at the other end of the row.
    let left = |page: &mut Global, id| page.visual.debug_bounds(id).unwrap().left().as_f32();
    let field = left(&mut page, "settings-select-slack-dot-profile");
    let option = left(&mut page, "settings-option-slack-dot-profile-0");
    assert!((option - field).abs() < 12., "{option} beside {field}");
    // Personal, Work: "Only profile" means neither.
    assert!(!page.on("settings-option-slack-dot-profile-2"));
    page.tap("settings-option-slack-dot-profile-0");
    assert_eq!(page.dot_profile(), "default");
}

#[gpui::test]
fn one_profile_can_be_left_as_the_only_one(cx: &mut TestAppContext) {
    let mut page = open_global_with(cx, Section::Integrations, |s, ops| {
        set_dot(s, "Personal");
        ops.profiles.lock().unwrap().as_mut().unwrap().truncate(1);
    });
    page.tap("slack-open-0");
    page.tap("settings-select-slack-dot-profile");
    page.tap("settings-option-slack-dot-profile-0");
    assert_eq!(page.dot_profile(), "");
}

#[gpui::test]
fn a_profile_made_from_a_dots_setup_is_not_selected(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    page.tap("slack-open-0");
    page.tap("slack-dot-new-profile");
    let field = page
        .window
        .update(&mut page.visual, |view, _, cx| {
            view.dot_new_profile_name(cx)
        })
        .unwrap()
        .expect("the dialog is open");
    page.type_name(field, "Second account");
    page.tap("ardia-new-profile-create");
    assert_eq!(*page.ops.creates.lock().unwrap(), ["Second account"]);
    assert!(!page.on("ardia-new-profile-dialog"));
    assert_eq!(page.dot_profile(), "Work");
}

impl Global {
    fn slack(&self) -> watch::State {
        watch::Shared::for_store(&locked(&self.s.store).unwrap())
            .unwrap()
            .snapshot()
    }
}

#[gpui::test]
fn a_dots_texts_save_themselves_and_every_step_shows(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    page.tap("slack-open-0");
    for step in 1..=6 {
        page.scroll_to(match step {
            1 => "slack-step-1",
            2 => "slack-step-2",
            3 => "slack-step-3",
            4 => "slack-step-4",
            5 => "slack-step-5",
            _ => "slack-step-6",
        });
    }
    page.tap("slack-open-ardia");
    for _ in 0..400 {
        page.visual.run_until_parked();
        if *page.ops.opened.lock().unwrap() == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(*page.ops.opened.lock().unwrap(), 1);
    let [name, instructions, plugins] = page
        .window
        .update(&mut page.visual, |view, _, _| view.dot_text_fields())
        .unwrap()
        .expect("the setup is open");
    page.type_name(name, "Coder");
    page.type_name(instructions, "Open a PR");
    page.type_name(plugins, "GitHub");
    assert_eq!(page.slack().dots[0].name, "Dot", "not while typing");
    page.visual
        .executor()
        .advance_clock(std::time::Duration::from_secs(1));
    page.visual.run_until_parked();
    let dot = page.slack().dots[0].clone();
    assert_eq!(
        (
            dot.name.as_str(),
            dot.instructions.as_str(),
            dot.plugins.as_str()
        ),
        ("Coder", "Open a PR", "GitHub")
    );
}

#[gpui::test]
fn the_hint_to_test_shows_once_a_replaced_dot_is_saved(cx: &mut TestAppContext) {
    use monocode_core::slack::setup::{Member, People};
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    assert!(page.on("slack-dot-soul-note"));
    watch::Shared::for_store(&locked(&page.s.store).unwrap())
        .unwrap()
        .update(|state| state.dots[0].channel = "C1".into())
        .unwrap();
    page.tap("slack-open-0");
    let member = |id: &str, name: &str| Member {
        id: id.into(),
        name: name.into(),
        username: name.into(),
        bot: true,
        picture: None,
    };
    let people = People {
        bots: vec![member("U0123ABCD", "one-dot"), member("UNEW", "new-dot")],
        ..People::default()
    };
    let mut choose = |user: &str| {
        let people = people.clone();
        page.window
            .update(&mut page.visual, |view, _, cx| {
                view.choose_dot_from(people, user, cx)
            })
            .unwrap();
        for _ in 0..40 {
            page.visual.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        page.visual.refresh().unwrap();
        (
            page.slack().dots[0].user_id.clone(),
            page.on("slack-test-next"),
        )
    };
    assert_eq!(choose("U0123ABCD"), ("U0123ABCD".to_owned(), false));
    assert_eq!(choose("UNEW"), ("UNEW".to_owned(), true));
}

#[gpui::test]
fn dots_are_added_made_default_turned_off_and_removed(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    page.tap("slack-add-dot");
    assert_eq!(page.slack().dots.len(), 2);
    assert!(page.on("slack-dot-page"), "the new one opens");
    page.scroll_to("slack-dot-connect");
    // Not set up yet: it can not be the default one or be turned off, only removed.
    assert!(!page.on("slack-default-1") && !page.on("slack-enabled-1"));
    assert!(page.on("slack-open-1") && page.on("slack-remove-1"));
    assert!(!page.on("slack-remove-0"), "the other one is set up");
    watch::Shared::for_store(&locked(&page.s.store).unwrap())
        .unwrap()
        .update(|state| {
            state.dots[1].user_id = "U0000TWO".into();
            state.dots[1].channel = "C2".into();
        })
        .unwrap();
    page.tap("slack-enabled-0");
    page.tap("slack-enabled-0");
    assert!(!page.on("slack-remove-1"));
    page.tap("slack-default-1");
    let state = page.slack();
    assert_eq!(state.default_dot, state.dots[1].id);
    page.tap("slack-enabled-0");
    assert!(!page.slack().dots[0].enabled);
    page.tap("slack-remove-dot");
    assert_eq!(page.slack().dots.len(), 2, "asks once more");
    page.tap("slack-remove-dot");
    assert_eq!(page.slack().dots.len(), 1);
    assert!(!page.on("slack-dot-page"));

    // One that was only begun goes from the list.
    page.tap("slack-add-dot");
    page.tap("slack-remove-1");
    assert_eq!(page.slack().dots.len(), 2, "asks once more");
    page.tap("slack-remove-1");
    assert_eq!(page.slack().dots.len(), 1);
    assert!(!page.on("slack-dot-page"));
}

#[gpui::test]
fn the_browser_step_is_green_only_after_the_sign_in_was_checked(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    page.tap("slack-open-0");
    page.scroll_to("slack-step-1");
    assert!(page.on("slack-step-1-open") && !page.on("slack-step-1-done"));
    let id = page.slack().dots[0].id.clone();
    let mut note = |profile: &str, works: bool| {
        page.window
            .update(&mut page.visual, |view, _, cx| {
                view.note_sign_in(&id, profile, works, cx)
            })
            .unwrap();
        page.visual.run_until_parked();
        page.visual.refresh().unwrap();
        page.on("slack-step-1-done")
    };
    assert!(!note("Personal", true), "checked in another profile");
    assert!(note("Work", true));
    assert!(!note("Work", false));
}

#[gpui::test]
fn long_texts_of_the_dot_pages_wrap_and_stay_inside(cx: &mut TestAppContext) {
    use monocode_core::slack::setup::{CONNECT_DOT, CONNECT_RISK};
    let mut page = open_used(cx, Section::Integrations, "", false);
    page.tap("slack-add-dot");
    let bounds = |page: &mut Global, text: &str| {
        let start: String = text.chars().take(24).collect();
        let selector: &'static str = Box::leak(format!("slack-text:{start}").into_boxed_str());
        page.visual
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{text} is not shown"))
    };
    let texts = [
        CONNECT_DOT,
        CONNECT_RISK,
        "Under \"Your App Configuration Tokens\"",
        "Install the app in your workspace and paste",
        "The profile exists. Check sign-in",
        "Ardia has several profiles. Choose the one",
        "Automatic types in your browser. When",
        "Your ChatGPT agents in Slack that Monos",
        "Monos get rules about their Dot from here",
        "None. A thread is watched when",
    ];
    // The narrowest window the app allows, and a wide one.
    for width in [820., 1700.] {
        page.visual
            .simulate_resize(gpui::size(gpui::px(width), gpui::px(GLOBAL_HEIGHT)));
        page.visual.run_until_parked();
        page.visual.refresh().unwrap();
        for text in texts {
            if text.starts_with("The profile exists") || text.starts_with("Ardia has several") {
                // Each belongs to one state of the first step.
                let shown = format!("slack-text:{}", text.chars().take(24).collect::<String>());
                if !page.on(Box::leak(shown.into_boxed_str())) {
                    continue;
                }
            }
            let card = page.visual.debug_bounds("slack-dots").unwrap();
            let text_at = bounds(&mut page, text);
            assert!(
                text_at.right() <= card.right() - gpui::px(15.)
                    && text_at.right() <= gpui::px(width),
                "{width}: {text}: {text_at:?} in {card:?}"
            );
        }
        if width < 1000. {
            let height = bounds(&mut page, CONNECT_DOT).size.height.as_f32();
            assert!(height > 30., "it has more than one line: {height}");
        }
        for button in [
            "slack-open-0",
            "slack-open-1",
            "slack-remove-1",
            "slack-enabled-0",
        ] {
            let card = page.visual.debug_bounds("slack-dots").unwrap();
            let at = page.visual.debug_bounds(button).unwrap();
            assert!(
                at.right() <= card.right() - gpui::px(15.),
                "{width}: {button}"
            );
        }
    }
}

#[gpui::test]
fn long_instructions_show_from_their_start_in_a_field_that_grows(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    let text = "Work in a branch of your own and open a pull request. ".repeat(20);
    watch::Shared::for_store(&locked(&page.s.store).unwrap())
        .unwrap()
        .update(|state| state.dots[0].instructions = text.trim().to_owned())
        .unwrap();
    page.tap("slack-enabled-0");
    page.tap("slack-enabled-0");
    page.tap("slack-open-0");
    page.scroll_to("slack-dot-instructions");
    let height = |page: &mut Global, id| page.visual.debug_bounds(id).unwrap().size.height.as_f32();
    assert!(height(&mut page, "slack-dot-instructions") > 100.);
    assert!(
        height(&mut page, "slack-dot-plugins") < 40.,
        "nothing in it"
    );
    let [_, instructions, _] = page
        .window
        .update(&mut page.visual, |view, _, _| view.dot_text_fields())
        .unwrap()
        .expect("the setup is open");
    let caret = instructions.read_with(&page.visual, |input, _| input.caret());
    assert_eq!(caret, 0, "its start is in view");
}

#[gpui::test]
fn a_text_typed_just_before_the_page_closes_is_saved(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    let type_in = |page: &mut Global, text: &str| {
        let fields = page
            .window
            .update(&mut page.visual, |view, _, _| view.dot_text_fields())
            .unwrap();
        let [_, instructions, _] = fields.expect("the setup is open");
        instructions.update(&mut page.visual, |input, cx| {
            input.set_text(text.to_owned(), cx);
            cx.emit(crate::input::Changed);
        });
    };
    let saved = |page: &Global| page.slack().dots[0].instructions.clone();
    page.tap("slack-open-0");
    type_in(&mut page, "Work in a branch.");
    page.visual.run_until_parked();
    assert_ne!(saved(&page), "Work in a branch.", "not before the pause");
    page.tap("slack-open-0");
    assert!(!page.on("slack-dot-page"));
    assert_eq!(saved(&page), "Work in a branch.");
    // Settings itself closes.
    page.tap("slack-open-0");
    type_in(&mut page, "Open a pull request.");
    page.window
        .update(&mut page.visual, |_, window, _| window.remove_window())
        .unwrap();
    page.visual.run_until_parked();
    assert_eq!(saved(&page), "Open a pull request.");
}

/// The open Dot as its page shows it.
fn shown(page: &mut Global) -> Dot {
    page.window
        .update(&mut page.visual, |view, _, _| view.shown_dot())
        .unwrap()
        .expect("the setup is open")
}

#[gpui::test]
fn a_dots_choice_shows_at_once_and_goes_back_when_it_is_refused(cx: &mut TestAppContext) {
    use monocode_core::slack::dots::RouteChoice;
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    page.tap("slack-open-0");
    let asked = *page.ops.listings.lock().unwrap();
    page.tap("settings-select-slack-dot-route");
    page.tap("settings-option-slack-dot-route-2");
    assert_eq!(page.slack().dots[0].route, RouteChoice::ALL[2]);
    assert_eq!(shown(&mut page).route, RouteChoice::ALL[2]);
    assert!(!page.on("slack-dot-refused"));
    assert_eq!(
        *page.ops.listings.lock().unwrap(),
        asked,
        "Ardia has no part in how messages are sent"
    );
    // Before anything is saved.
    let now = page
        .window
        .update(&mut page.visual, |view, _, cx| {
            view.choose_for_dot(serde_json::json!({"route": RouteChoice::ALL[1].key()}), cx);
            view.choose_for_dot(serde_json::json!({"route": RouteChoice::ALL[0].key()}), cx);
            view.shown_dot().unwrap().route
        })
        .unwrap();
    assert_eq!(now, RouteChoice::ALL[0]);
    assert_eq!(page.slack().dots[0].route, RouteChoice::ALL[2]);
    page.visual.run_until_parked();
    assert_eq!(
        page.slack().dots[0].route,
        RouteChoice::ALL[0],
        "the last choice stays"
    );
    // A profile that is gone by now is refused: the saved one shows again, with why.
    page.ops.profiles.lock().unwrap().as_mut().unwrap().pop();
    let now = page
        .window
        .update(&mut page.visual, |view, _, cx| {
            view.choose_for_dot(serde_json::json!({"browserProfile": "p-none-9"}), cx);
            view.shown_dot().unwrap().browser_profile
        })
        .unwrap();
    assert_eq!(now, "p-none-9");
    page.visual.run_until_parked();
    page.visual.refresh().unwrap();
    assert_eq!(shown(&mut page).browser_profile, "Work");
    assert!(refused_in(&mut page, "slack-step-1"));
}

/// The reason a change was refused is inside `row`.
fn refused_in(page: &mut Global, row: &'static str) -> bool {
    let why = page.visual.debug_bounds("slack-dot-refused");
    let row = page.visual.debug_bounds(row).unwrap();
    why.is_some_and(|why| row.contains(&why.center()))
}

#[gpui::test]
fn a_dot_that_is_already_another_one_is_refused_in_its_own_row(cx: &mut TestAppContext) {
    use monocode_core::slack::setup::{Member, People};
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    watch::Shared::for_store(&locked(&page.s.store).unwrap())
        .unwrap()
        .update(|state| {
            state.dots.push(Dot {
                user_id: "UTAKEN".into(),
                ..Dot::named("Second")
            })
        })
        .unwrap();
    page.tap("slack-open-0");
    let people = People {
        bots: vec![Member {
            id: "UTAKEN".into(),
            name: "second-dot".into(),
            username: "second-dot".into(),
            bot: true,
            picture: None,
        }],
        ..People::default()
    };
    page.window
        .update(&mut page.visual, |view, _, cx| {
            view.choose_dot_from(people, "UTAKEN", cx)
        })
        .unwrap();
    page.visual.run_until_parked();
    page.scroll_to("slack-step-4");
    assert!(refused_in(&mut page, "slack-step-4"));
    assert!(!refused_in(&mut page, "slack-step-6"));
    assert_eq!(page.slack().dots[0].user_id, "U0123ABCD");
}

#[gpui::test]
fn a_choice_that_can_not_be_written_is_taken_back(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    page.tap("slack-open-0");
    let before = shown(&mut page);
    let file = {
        let store = locked(&page.s.store).unwrap();
        watch::path_in(store.data_dir().expect("the test store is on disk"))
    };
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    page.tap("settings-select-slack-dot-route");
    page.tap("settings-option-slack-dot-route-2");
    assert_eq!(shown(&mut page), before);
    assert!(page.on("slack-dot-refused"));
}

#[gpui::test]
fn a_mono_stops_watching_a_thread_and_it_is_logged(cx: &mut TestAppContext) {
    let s = setup(cx);
    let shared = watch::Shared::for_store(&locked(&s.store).unwrap()).unwrap();
    let mono = s.id.clone();
    shared
        .update(|state| {
            state.dots = vec![Dot {
                channel: "C1".into(),
                ..Dot::named("Dot")
            }];
            let dot = state.dots[0].id.clone();
            for (thread, owner) in [("1.0", mono.as_str()), ("2.0", "another")] {
                state.watch(watch::Watch {
                    channel: "C1".into(),
                    thread_ts: thread.into(),
                    owner: watch::Owner::Mono(owner.into()),
                    dm_user: None,
                    created_at: 1,
                    slow_until: None,
                    dot: Some(dot.clone()),
                    asked: None,
                    person: false,
                });
            }
        })
        .unwrap();
    let mut call = |request: &str, thread: &str| {
        crate::monos::tests::call_now(
            &s,
            request,
            "slack.unwatch",
            serde_json::json!({"channel": "C1", "threadTs": thread, "evenIfWaiting": true}),
            cx,
        )
    };
    let gone = call("unwatch-1", "1.0").unwrap();
    assert_eq!(gone["removed"][0]["threadTs"], "1.0");
    let why = call("unwatch-2", "2.0").unwrap_err();
    assert!(why.contains("only when the user asks"), "{why}");
    let left = shared.snapshot().watches;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].thread_ts, "2.0");
    let logged = || {
        let filter = monocode_core::mono::action_log::Filter {
            limit: 50,
            ..Default::default()
        };
        let rows = locked(&s.store).unwrap().mono_actions(&s.id, &filter);
        rows.unwrap()
            .into_iter()
            .filter(|e| e.action == "slack.unwatch")
            .count()
    };
    for _ in 0..400 {
        cx.run_until_parked();
        if logged() == 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(logged(), 2, "the refusal too");
}

#[gpui::test]
fn watched_threads_are_removed_from_the_list(cx: &mut TestAppContext) {
    let mut page = open_used(cx, Section::Integrations, "Work", false);
    let shared = watch::Shared::for_store(&locked(&page.s.store).unwrap()).unwrap();
    shared
        .update(|state| {
            let dot = state.dots[0].id.clone();
            for (thread, dot) in [
                ("1.0", None),
                ("2.0", Some(dot.clone())),
                ("3.0", Some(dot)),
            ] {
                state.watch(watch::Watch {
                    channel: "C1".into(),
                    thread_ts: thread.into(),
                    owner: watch::Owner::Session(1),
                    dm_user: None,
                    created_at: 0,
                    slow_until: None,
                    dot,
                    asked: None,
                    person: false,
                });
            }
        })
        .unwrap();
    // Read when the page is opened or something changes.
    page.tap("slack-enabled-0");
    page.tap("slack-enabled-0");
    // Both blocks keep the inner space of the card's rows.
    for (block, inside) in [
        ("slack-dots", "slack-open-0"),
        ("slack-threads", "slack-thread-0"),
    ] {
        page.scroll_to(inside);
        let outer = page.visual.debug_bounds(block).unwrap();
        let inner = page.visual.debug_bounds(inside).unwrap();
        assert!(
            (inner.left() - outer.left()).as_f32() >= 15.
                && (outer.right() - inner.right()).as_f32() >= 15.,
            "{block}: {inner:?} in {outer:?}"
        );
    }
    // The newest is first.
    page.tap("slack-forget-0");
    let left: Vec<String> = page
        .slack()
        .watches
        .into_iter()
        .map(|w| w.thread_ts)
        .collect();
    assert_eq!(left, ["1.0", "2.0"]);
    page.tap("slack-forget-dot-0");
    assert_eq!(page.slack().watches.len(), 1);
}

#[gpui::test]
fn the_dot_page_says_when_only_profile_no_longer_works_and_shows_a_pinned_one(
    cx: &mut TestAppContext,
) {
    // Two profiles and nothing chosen, as after making the second one in Ardia itself.
    let mut page = open_used(cx, Section::Integrations, "", false);
    page.tap("slack-open-0");
    page.scroll_to("settings-select-slack-dot-profile");
    assert!(page.on("slack-dot-profile-unclear"));
    // A second profile made from here pins the first one behind the page, which then shows it.
    watch::Shared::for_store(&locked(&page.s.store).unwrap())
        .unwrap()
        .update(|state| state.dots[0].browser_profile = "default".into())
        .unwrap();
    page.tap("slack-dot-new-profile");
    let field = page
        .window
        .update(&mut page.visual, |view, _, cx| {
            view.dot_new_profile_name(cx)
        })
        .unwrap()
        .expect("the dialog is open");
    page.type_name(field, "Third");
    page.tap("ardia-new-profile-create");
    assert!(!page.on("slack-dot-profile-unclear"));
    assert_eq!(page.dot_profile(), "default");
}

#[gpui::test]
fn a_habit_run_may_not_make_a_profile(cx: &mut TestAppContext) {
    let (s, ops) = with_one_profile(cx);
    let run = crate::monos::tests::fake_run(&s, cx);
    let reply = crate::monos::tests::call_from(
        &s,
        run,
        "p-1",
        "ardia.createProfile",
        serde_json::json!({"name": "Second"}),
        cx,
    );
    cx.run_until_parked();
    let refused = reply.try_recv().unwrap().unwrap_err();
    assert!(refused.contains("habit run"), "{refused}");
    assert!(ops.creates.lock().unwrap().is_empty());
}

/// A Mono with the browser on and "Personal" as its only profile, and an app call of its chat.
fn with_one_profile(cx: &mut TestAppContext) -> (Setup, Arc<Fake>) {
    let s = setup(cx);
    let ops = Arc::new(Fake::default());
    s.manager.update(cx, |m, cx| {
        m.browser_ui.use_fakes(ops.clone());
        let mono = m.roster.get_mut(&s.id).unwrap();
        mono.browser = Some(MonoBrowser {
            enabled: true,
            ardia_profile: "default".into(),
            ardia_profile_name: "Personal".into(),
            ..Default::default()
        });
        cx.notify();
    });
    (s, ops)
}

fn app(
    s: &Setup,
    request: &str,
    action: &str,
    profile: &str,
    cx: &mut TestAppContext,
) -> Result<serde_json::Value, String> {
    app_from(s, s.session, request, action, profile, cx)
}

fn app_from(
    s: &Setup,
    session: i64,
    request: &str,
    action: &str,
    profile: &str,
    cx: &mut TestAppContext,
) -> Result<serde_json::Value, String> {
    let input = if profile.is_empty() {
        serde_json::json!({})
    } else {
        serde_json::json!({"profile": profile})
    };
    let reply = crate::monos::tests::call_from(s, session, request, action, input, cx);
    for _ in 0..400 {
        cx.run_until_parked();
        if let Ok(result) = reply.try_recv() {
            return result;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("no reply to {action}");
}

fn allowed(s: &Setup, cx: &mut TestAppContext) -> Vec<String> {
    s.manager.read_with(cx, |m, _| {
        m.roster
            .get(&s.id)
            .and_then(|m| m.browser.as_ref())
            .map(|b| b.allowed_profiles().into_iter().map(|p| p.id).collect())
            .unwrap_or_default()
    })
}

fn wait_until(cx: &mut TestAppContext, done: impl Fn(&mut TestAppContext) -> bool) {
    for _ in 0..400 {
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("it never happened");
}

#[gpui::test]
fn a_mono_lists_its_profiles_and_changes_the_default_among_them_only(cx: &mut TestAppContext) {
    let (s, _ops) = with_one_profile(cx);
    let listed = app(&s, "p-1", "browser.profiles", "", cx).unwrap();
    assert_eq!(
        listed,
        serde_json::json!({"profiles": [{"id": "default", "name": "Personal", "default": true}]})
    );
    let refused = app(&s, "p-2", "browser.setDefaultProfile", "Work", cx).unwrap_err();
    assert!(refused.contains("is not one of them"), "{refused}");
    assert_eq!(allowed(&s, cx), ["default"]);
    s.manager.update(cx, |m, _| {
        let setting = m.roster.get_mut(&s.id).unwrap().browser.as_mut().unwrap();
        setting.allow_profile("p-work-1", "Work");
    });
    app(&s, "p-3", "browser.setDefaultProfile", "work", cx).unwrap();
    assert_eq!(allowed(&s, cx), ["p-work-1", "default"]);
}

#[gpui::test]
fn asking_for_a_profile_shows_one_card_that_only_the_computer_approves(cx: &mut TestAppContext) {
    use monocode_core::mono::browser::copy::Lang;
    use monocode_core::mono::browser::trust::{approval, remote};
    let (s, _ops) = with_one_profile(cx);
    // The card is asked and waited for on a thread of its own, as browser cards are.
    cx.executor().allow_parking();
    let queue = approval::queue_for(&s.id);
    for (request, answer, expected) in [
        ("p-1", approval::UserAnswer::Deny, vec!["default"]),
        (
            "p-2",
            approval::UserAnswer::AllowOnce,
            vec!["default", "p-work-1"],
        ),
    ] {
        let asked = app(&s, request, "browser.requestProfile", "Work", cx).unwrap();
        assert_eq!(asked["status"], "asked");
        wait_until(cx, |_| queue.has_pending());
        let card = queue.pending().remove(0);
        let text = card.text().headline;
        assert!(text.contains("Work"), "{text}");
        assert_eq!(
            card.text_in(Lang::En).allow_once,
            "Allow",
            "it stays allowed"
        );
        assert_eq!(remote::card_json(&card, Lang::Vi)["allowOnce"], "Cho phép");
        assert!(!card.offer_conversation);
        assert!(remote::answer(&s.id, &card.id, "allowOnce").is_err());
        assert_eq!(allowed(&s, cx), ["default"], "nothing before the answer");
        let again = app(
            &s,
            &format!("{request}-again"),
            "browser.requestProfile",
            "Work",
            cx,
        );
        assert!(again.unwrap_err().contains("already open"));
        if answer == approval::UserAnswer::Deny {
            // A paired device may refuse.
            remote::answer(&s.id, &card.id, "deny").unwrap();
        } else {
            assert!(queue.answer(&card.id, answer));
        }
        let expected: Vec<String> = expected.into_iter().map(str::to_owned).collect();
        wait_until(cx, |cx| {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(250));
            !queue.has_pending() && allowed(&s, cx) == expected
        });
    }
    let asked = app(&s, "p-3", "browser.requestProfile", "p-work-1", cx).unwrap();
    assert_eq!(asked, serde_json::json!({"status": "allowed"}));
}

#[gpui::test]
fn a_habit_run_may_not_change_or_ask_for_a_profile(cx: &mut TestAppContext) {
    let (s, _ops) = with_one_profile(cx);
    let run = crate::monos::tests::fake_run(&s, cx);
    for (request, action) in [
        ("p-1", "browser.setDefaultProfile"),
        ("p-2", "browser.requestProfile"),
    ] {
        let refused = app_from(&s, run, request, action, "Work", cx).unwrap_err();
        assert!(refused.contains("habit run"), "{refused}");
    }
    assert_eq!(allowed(&s, cx), ["default"]);
}

fn work() -> monocode_core::mono::browser::ProfileRef {
    monocode_core::mono::browser::ProfileRef {
        id: "p-work-1".into(),
        name: "Work".into(),
    }
}

/// Keeps the chat in a turn, so a queued message stays queued and no provider is started.
fn busy(s: &Setup, cx: &mut TestAppContext) {
    let chat = s.manager.read_with(cx, |m, _| m.chats[&s.id].clone());
    chat.update(cx, |view, _| view.busy = true);
}

fn queued(s: &Setup, cx: &mut TestAppContext) -> Vec<monocode_core::mono::Message> {
    s.manager.read_with(cx, |m, _| {
        m.roster
            .get(&s.id)
            .map(|m| m.outbox.clone())
            .unwrap_or_default()
    })
}

fn answered(
    s: &Setup,
    conversation: i64,
    card: &str,
    outcome: monocode_core::mono::browser::trust::approval::Outcome,
    cx: &mut TestAppContext,
) {
    s.manager.update(cx, |m, cx| {
        m.browser_access_answered(&s.id, conversation, card, &work(), outcome, cx)
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_answer_of_an_access_card_wakes_the_conversation_after_its_turn(cx: &mut TestAppContext) {
    use monocode_core::mono::browser::trust::approval::{self, Outcome, UserAnswer};
    for (answer, says, allows) in [
        (UserAnswer::AllowOnce, "approved your request", true),
        (UserAnswer::Deny, "Do not ask for it again", false),
    ] {
        let (s, _ops) = with_one_profile(cx);
        cx.executor().allow_parking();
        busy(&s, cx);
        let queue = approval::queue_for(&s.id);
        app(&s, "p-1", "browser.requestProfile", "Work", cx).unwrap();
        wait_until(cx, |_| queue.has_pending());
        let card = queue.pending().remove(0);
        assert!(queue.answer(&card.id, answer));
        wait_until(cx, |cx| {
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(250));
            !queued(&s, cx).is_empty()
        });
        let messages = queued(&s, cx);
        assert_eq!(messages.len(), 1, "{messages:?}");
        let message = &messages[0];
        assert!(message.internal, "not the words of the user");
        assert!(message.text.contains(says), "{}", message.text);
        assert!(message.text.contains("\"Work\""), "{}", message.text);
        assert_eq!(allowed(&s, cx).contains(&"p-work-1".to_owned()), allows);
        // Held while the turn runs, and next once it ends.
        s.manager.read_with(cx, |m, _| {
            assert!(m.next_message(&s.id, true).is_none());
            assert_eq!(
                m.next_message(&s.id, false).map(|q| q.id),
                Some(message.id.clone())
            );
        });
        // The same card again adds nothing.
        answered(&s, s.session, &card.id, Outcome::Answered(answer), cx);
        assert_eq!(queued(&s, cx).len(), 1);
    }
}

#[gpui::test]
fn an_access_card_nobody_answered_says_so_and_a_withdrawn_one_says_nothing(
    cx: &mut TestAppContext,
) {
    use monocode_core::mono::browser::trust::approval::Outcome;
    let (s, _ops) = with_one_profile(cx);
    busy(&s, cx);
    answered(&s, s.session, "c1", Outcome::Withdrawn, cx);
    assert!(queued(&s, cx).is_empty());
    answered(&s, s.session, "c2", Outcome::TimedOut, cx);
    let messages = queued(&s, cx);
    assert!(messages[0].text.contains("Nobody answered"), "{messages:?}");
    assert_eq!(allowed(&s, cx), ["default"]);
}

#[gpui::test]
fn a_conversation_that_is_gone_is_not_told_the_answer(cx: &mut TestAppContext) {
    use monocode_core::mono::browser::trust::approval::{Outcome, UserAnswer};
    let (s, _ops) = with_one_profile(cx);
    busy(&s, cx);
    let approved = Outcome::Answered(UserAnswer::AllowOnce);
    // Asked by a conversation the Mono no longer has.
    answered(&s, s.session + 1000, "c1", approved, cx);
    assert!(queued(&s, cx).is_empty());
    // The owner approved all the same.
    assert!(allowed(&s, cx).contains(&"p-work-1".to_owned()));
    // A deleted Mono.
    s.manager.update(cx, |m, cx| {
        m.remove_mono(&s.id, cx);
    });
    cx.run_until_parked();
    answered(&s, s.session, "c2", approved, cx);
    assert!(
        s.manager
            .read_with(cx, |m, _| m.roster.get(&s.id).is_none())
    );
}
