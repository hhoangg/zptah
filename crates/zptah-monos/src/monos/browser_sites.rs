//! Settings > Browser > Site adapters: the page for structured site reads (`site_read`, see
//! `docs/browser/site-read.md`). It has the public channels (GitHub through its anonymous API, YouTube with `yt-dlp`, Hacker News, arXiv, and more), the bundled adapters
//! with an on/off switch, their health and a Check button, and the defaults an adapter runs with.
//!
//! One component draws both pages ([`Monos::site_sections`]), told which [`SiteScope`] it edits:
//! the global page of the app's Settings (`SiteAdaptersSettings`) edits the choices for all Monos
//! (the settings store, [`GLOBAL_KEY`]); a Mono's own page edits only that Mono's exceptions
//! (`MonoBrowser::site`, in the roster), shows which values differ from the global setting and
//! resets them to it. The gate reads both on every call. User-added adapters and
//! adapters a Mono proposes are not part of this build, so the page has no section for them yet.
//! Anything that runs a tool or the network goes through `BrowserOps` and runs on a worker.
use super::browser_ui::{ago, note};
use super::panels::{card, heading, switch_setting, switch_track};
use super::*;
use monocode_core::mono::browser::sites::rules::{
    self, CHANNELS, Exceptions, GLOBAL_KEY, Health, HealthState, ToolStatus, YtDlp,
};
use monocode_core::mono::browser::sites::{Adapter, ChannelKind, Login, Registry, SiteRules};
use std::collections::BTreeSet;

pub const SUBTITLE: &str = "The reads a Mono can make in one call, such as a Hacker News front page or a GitHub issue, instead of opening and scrolling a page. They only read.";
const MONO_SWITCH_NOTE: &str = "On by default. When off, this Mono's site reads answer with an error and it uses the browser tools instead.";
const BROWSER_OFF_NOTE: &str = "The browser is off for this Mono, so it makes no site reads yet. These choices apply once it is on.";
const GLOBAL_SUBTITLE: &str = "These choices are for all Monos on this computer. A Mono can make its own exceptions in its Site adapters settings, and its choice wins over these.";

/// Whose choices the page edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteScope {
    /// All Monos: the `browser-site-rules` setting of this computer.
    Global,
    /// One Mono: only what differs from the global setting.
    Mono,
}

impl SiteScope {
    /// The start of every element id of the page.
    fn prefix(self) -> &'static str {
        match self {
            Self::Global => "global-sites",
            Self::Mono => "mono-sites",
        }
    }

    fn slot(self) -> usize {
        match self {
            Self::Global => 0,
            Self::Mono => 1,
        }
    }
}

/// What a Mono's "reset to global" puts back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SiteReset {
    Adapter(String),
    Channel(String),
    Option(String, String),
    /// Every exception of the Mono (not its "Structured site reads" switch).
    All,
}

/// What one page keeps between frames.
#[derive(Default)]
pub(super) struct SitesPane {
    /// The command whose defaults are open.
    pub(super) open: Option<String>,
    pub(super) error: Option<String>,
}

/// What the pages keep between frames.
#[derive(Default)]
pub struct SitesUi {
    /// `yt-dlp` on this computer; none until the first answer arrives.
    pub(super) tools: Option<ToolStatus>,
    /// The commands whose check is running.
    pub(super) checking: BTreeSet<String>,
    /// The global page and the Mono's page, by [`SiteScope::slot`].
    pub(super) panes: [SitesPane; 2],
}

/// [`action`] with an id built at run time.
fn dyn_action(id: String, label: impl Into<SharedString>) -> gpui::Stateful<gpui::Div> {
    let selector = id.clone();
    crate::modal::ghost_button(SharedString::from(id), label)
        .debug_selector(move || selector.clone())
        .border_1()
        .border_color(content(0.1))
        .cursor_pointer()
}

#[cfg(any(test, feature = "test-support"))]
impl SitesUi {
    pub fn tools(&self) -> Option<&ToolStatus> {
        self.tools.as_ref()
    }
    /// The error of the Mono's page.
    pub fn error(&self) -> Option<&str> {
        self.panes[SiteScope::Mono.slot()].error.as_deref()
    }
    /// The error of the global page.
    pub fn global_error(&self) -> Option<&str> {
        self.panes[SiteScope::Global.slot()].error.as_deref()
    }
    pub fn checking_none(&self) -> bool {
        self.checking.is_empty()
    }
}

fn health_line(health: Option<Health>) -> (String, f32) {
    match health {
        None => ("Not checked yet".into(), 0.45),
        Some(h) => {
            let when = ago(h.at_ms);
            match h.state {
                HealthState::Ok => (format!("ok, {when}"), 0.7),
                HealthState::Changed => (format!("changed, {when}. {}", short(&h.detail)), 0.9),
                HealthState::Unavailable => {
                    (format!("unavailable, {when}. {}", short(&h.detail)), 0.9)
                }
            }
        }
    }
}

fn short(text: &str) -> String {
    let line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > 90 {
        format!("{}...", line.chars().take(90).collect::<String>())
    } else {
        line
    }
}

/// The text under a channel: what is installed and what runs.
fn channel_note(site: &str, tools: Option<&ToolStatus>) -> String {
    match (site, tools) {
        ("youtube", None) => "Looking for the tool...".into(),
        ("github", _) => {
            "Reads GitHub's public API with no login (60 an hour). Private repositories are never read.".into()
        }
        ("youtube", Some(t)) => {
            let pinned = monocode_core::mono::browser::sites::channels::YTDLP_VERSION;
            match &t.ytdlp {
                YtDlp::Pinned(v) => format!("yt-dlp {v} is installed (pinned version {pinned})."),
                YtDlp::Other(v) => format!(
                    "yt-dlp {} is installed, but zptah runs only {pinned}. Install it yourself: pipx install yt-dlp=={pinned}",
                    if v.is_empty() { "(unknown version)" } else { v }
                ),
                YtDlp::Missing => format!(
                    "yt-dlp is not installed. zptah never installs it: pipx install yt-dlp=={pinned}"
                ),
            }
        }
        _ => "Needs nothing installed.".into(),
    }
}

impl Monos {
    fn site_global_file(&self) -> SiteRules {
        rules::global_rules()
    }

    /// Reads the rules for all Monos from the settings store and makes them the live ones.
    pub(super) fn browser_sites_load(&mut self) {
        let text = locked(&self.store)
            .ok()
            .and_then(|s| s.setting(GLOBAL_KEY).ok().flatten());
        // Nothing saved: the rules are still the defaults, so there is nothing to load (and a
        // Mono made while tests share the process must not reset what another one set).
        if let Some(text) = text {
            rules::set_global_rules(SiteRules::parse(&text));
        }
    }

    /// The rules a page edits: the global ones, or this Mono's.
    fn site_edited(&self, scope: SiteScope) -> SiteRules {
        match scope {
            SiteScope::Global => self.site_global_file(),
            SiteScope::Mono => self.browser_setting().site,
        }
    }

    /// What the edited rules fall back to: nothing for the global ones, the global ones for a Mono.
    fn site_base(&self, scope: SiteScope) -> SiteRules {
        match scope {
            SiteScope::Global => SiteRules::default(),
            SiteScope::Mono => self.site_global_file(),
        }
    }

    /// What the page shows for an adapter: the edited set, then the global one, then on.
    fn site_adapter_on(&self, scope: SiteScope, command: &str) -> bool {
        self.site_edited(scope)
            .adapter_on(&self.site_base(scope), command)
    }

    fn site_channel_on(&self, scope: SiteScope, site: &str) -> bool {
        self.site_edited(scope)
            .channel_on(&self.site_base(scope), site)
    }

    /// What a Mono's choices have that differ from the global ones (none on the global page).
    fn site_exceptions(&self, scope: SiteScope) -> Exceptions {
        match scope {
            SiteScope::Global => Exceptions::default(),
            SiteScope::Mono => self
                .browser_setting()
                .site
                .exceptions(&self.site_global_file(), &Registry::bundled()),
        }
    }

    /// Changes the edited set (the global one or this Mono's) and saves it. A Mono keeps only
    /// what differs from the global set.
    pub(super) fn browser_sites_edit(
        &mut self,
        scope: SiteScope,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut SiteRules) -> Result<(), String>,
    ) {
        self.browser_ui.sites.panes[scope.slot()].error = None;
        if scope == SiteScope::Global {
            let mut next = self.site_global_file();
            if let Err(error) = change(&mut next) {
                self.browser_ui.sites.panes[scope.slot()].error = Some(error);
                cx.notify();
                return;
            }
            next.normalize(&Registry::bundled());
            let saved = serde_json::to_string(&next)
                .map_err(|e| e.to_string())
                .and_then(|text| {
                    locked(&self.store).and_then(|s| s.save_setting(GLOBAL_KEY, &text))
                });
            match saved {
                Ok(()) => {
                    rules::set_global_rules(next);
                    // A Mono that follows the global default shows the new one: its option
                    // fields are made again from the effective values.
                    self.drop_mono_option_fields();
                }
                Err(error) => self.browser_ui.sites.panes[scope.slot()].error = Some(error),
            }
            cx.notify();
            return;
        }
        let global = self.site_global_file();
        let mut result = Ok(());
        self.browser_edit(cx, |b| {
            result = change(&mut b.site);
            if result.is_ok() {
                b.site.keep_exceptions(&global, &Registry::bundled());
            }
        });
        if let Err(error) = result {
            self.browser_ui.sites.panes[scope.slot()].error = Some(error);
            cx.notify();
        }
    }

    pub fn browser_sites_set_reads(&mut self, on: bool, cx: &mut Context<Self>) {
        self.browser_edit(cx, |b| b.site.reads_off = !on);
    }

    pub fn browser_sites_set_adapter(
        &mut self,
        scope: SiteScope,
        command: &str,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let command = command.to_owned();
        self.browser_sites_edit(scope, cx, move |r| {
            // A Mono's choice that matches the global one is dropped on saving.
            r.adapters.insert(command, on);
            Ok(())
        });
    }

    pub fn browser_sites_set_channel(
        &mut self,
        scope: SiteScope,
        site: &str,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let site = site.to_owned();
        self.browser_sites_edit(scope, cx, move |r| {
            r.channels.insert(site, on);
            Ok(())
        });
    }

    /// Saves one default of an adapter from its field; an empty field clears it.
    pub fn browser_sites_set_option(
        &mut self,
        scope: SiteScope,
        command: &str,
        name: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(adapter) = Registry::bundled().get(command).cloned() else {
            return;
        };
        let name = name.to_owned();
        let value = value.to_owned();
        // A Mono's value is compared with the effective global one (the global saved value, else
        // the adapter's own default): no saved value there means "follow the global setting".
        let base = self.site_base(scope);
        let mono_cleared = scope == SiteScope::Mono && value.trim().is_empty();
        if mono_cleared {
            // An emptied field follows the global setting again: show that value.
            let key = self.site_option_field(scope, command, &name);
            self.fields.remove(&key);
        }
        self.browser_sites_edit(scope, cx, move |r| {
            r.set_option_over(&base, &adapter, &name, &value)
        });
    }

    /// Drops the cached option inputs of every Mono (the global page's own stay), so the next
    /// render makes them again from the effective values.
    fn drop_mono_option_fields(&mut self) {
        let global = self.site_option_field(SiteScope::Global, "", "");
        let global = global.trim_end_matches(':').to_owned();
        self.fields.retain(|key, _| {
            !key.starts_with("site-option:") || key.starts_with(&format!("{global}:"))
        });
    }

    /// A Mono's "Reset to global": puts the global choice back for one value, or for all of them.
    pub fn browser_sites_reset(&mut self, reset: SiteReset, cx: &mut Context<Self>) {
        // The inputs keep the text they were made with: make them again from the global values.
        let scope = SiteScope::Mono;
        match &reset {
            SiteReset::Option(command, name) => {
                let key = self.site_option_field(scope, command, name);
                self.fields.remove(&key);
            }
            SiteReset::All => {
                let prefix = self.site_option_field(scope, "", "");
                let prefix = prefix.trim_end_matches(':').to_owned();
                self.fields
                    .retain(|key, _| !key.starts_with(&format!("{prefix}:")));
            }
            _ => {}
        }
        self.browser_sites_edit(scope, cx, move |r| {
            match reset {
                SiteReset::Adapter(command) => {
                    r.adapters.remove(&command);
                }
                SiteReset::Channel(site) => {
                    r.channels.remove(&site);
                }
                SiteReset::Option(command, name) => {
                    if let Some(set) = r.options.get_mut(&command) {
                        set.remove(&name);
                        if set.is_empty() {
                            r.options.remove(&command);
                        }
                    }
                }
                SiteReset::All => {
                    r.adapters.clear();
                    r.channels.clear();
                    r.options.clear();
                }
            }
            Ok(())
        });
    }

    /// Reads whether `yt-dlp` is installed, on a worker.
    pub(super) fn browser_sites_refresh(&mut self, cx: &mut Context<Self>) {
        let ops = self.browser_ui.ops.clone();
        cx.spawn(async move |this, cx| {
            let tools = cx
                .background_executor()
                .spawn(async move { ops.site_tools() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.browser_ui.sites.tools = Some(tools);
                cx.notify();
            });
        })
        .detach();
    }

    /// Runs `site_check` on the public channel of `commands`, one after the other, on a worker.
    pub fn browser_sites_check(
        &mut self,
        scope: SiteScope,
        commands: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let commands: Vec<String> = commands
            .into_iter()
            .filter(|c| !self.browser_ui.sites.checking.contains(c))
            .collect();
        if commands.is_empty() {
            return;
        }
        self.browser_ui.sites.panes[scope.slot()].error = None;
        self.browser_ui
            .sites
            .checking
            .extend(commands.iter().cloned());
        let ops = self.browser_ui.ops.clone();
        cx.spawn(async move |this, cx| {
            for command in commands {
                let ops = ops.clone();
                let name = command.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { ops.site_check(&name) })
                    .await;
                let _ = this.update(cx, |this, cx| {
                    this.browser_ui.sites.checking.remove(&command);
                    if let Err(error) = result {
                        this.browser_ui.sites.panes[scope.slot()].error =
                            Some(format!("{command}: {error}"));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn site_option_field(&self, scope: SiteScope, command: &str, name: &str) -> String {
        let owner = match scope {
            SiteScope::Global => "all".to_owned(),
            SiteScope::Mono => self.active.clone().unwrap_or_default(),
        };
        format!("site-option:{owner}:{command}:{name}")
    }

    /// The Mono page's line over the lists: how many choices differ from the global setting.
    fn site_exceptions_card(&self, exceptions: &Exceptions, cx: &mut Context<Self>) -> AnyElement {
        let id = SiteScope::Mono.prefix();
        let text = if exceptions.is_empty() {
            "This Mono follows the global site adapter settings.".to_owned()
        } else {
            format!(
                "{} of this Mono's choices differ from the global settings: {} adapter, {} channel and {} default. Everything else follows them.",
                exceptions.count(),
                exceptions.adapters.len(),
                exceptions.channels.len(),
                exceptions.options.len()
            )
        };
        let mut row = div().flex().items_center().gap_3().px_3().py_2().child(
            div().flex_1().min_w_0().child(note(
                SharedString::from(format!("{id}-exceptions")),
                text,
                0.7,
            )),
        );
        if !exceptions.is_empty() {
            row = row.child(
                dyn_action(format!("{id}-reset-all"), "Reset all to global").on_click(
                    cx.listener(|this, _, _, cx| this.browser_sites_reset(SiteReset::All, cx)),
                ),
            );
        }
        card().child(row).into_any_element()
    }

    fn site_channels_card(
        &self,
        scope: SiteScope,
        exceptions: &Exceptions,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tools = self.browser_ui.sites.tools.clone();
        let prefix = scope.prefix();
        let rows: Vec<AnyElement> = CHANNELS
            .iter()
            .map(|(site, label)| {
                let on = self.site_channel_on(scope, site);
                let id = format!("{prefix}-channel-{site}");
                let name = (*site).to_owned();
                let toggle = switch_track(SharedString::from(id.clone()), *label, on)
                    .debug_selector({
                        let id = id.clone();
                        move || id.clone()
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let now = this.site_channel_on(scope, &name);
                        this.browser_sites_set_channel(scope, &name, !now, cx);
                    }));
                let mut note_text = channel_note(site, tools.as_ref());
                let mut control = div().flex().items_center().gap_2();
                if exceptions.channels.iter().any(|s| s == site) {
                    let global_on = self
                        .site_global_file()
                        .channel_on(&SiteRules::default(), site);
                    note_text.push_str(&format!(
                        " Differs from the global setting ({}).",
                        if global_on { "on" } else { "off" }
                    ));
                    let target = (*site).to_owned();
                    control = control.child(
                        dyn_action(format!("{prefix}-reset-channel-{site}"), "Reset to global")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.browser_sites_reset(SiteReset::Channel(target.clone()), cx)
                            })),
                    );
                }
                switch_setting(
                    label,
                    &note_text,
                    false,
                    control.child(toggle).into_any_element(),
                )
                .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading(
                "Public channels",
                Some("Reads that need no browser and no login. A channel that is off stops every adapter of that site that reads this way."),
            ))
            .child(card().children(rows))
            .into_any_element()
    }

    fn site_options_rows(
        &mut self,
        scope: SiteScope,
        adapter: &Adapter,
        exceptions: &Exceptions,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let edited = self.site_edited(scope);
        let base = self.site_base(scope);
        let prefix = scope.prefix();
        adapter
            .options()
            .into_iter()
            .map(|option| {
                let key = self.site_option_field(scope, &adapter.command, &option.name);
                let saved = edited
                    .option(&base, &adapter.command, &option.name)
                    .unwrap_or(&option.default)
                    .to_owned();
                let input = self.field(&key, &option.default, saved, false, cx);
                if self.field_blurs.insert(input.entity_id()) {
                    let (command, name, key) =
                        (adapter.command.clone(), option.name.clone(), key.clone());
                    self.observations.push(cx.subscribe(
                        &input,
                        move |this, _, _: &input::Submitted, cx| {
                            let value = this.value(&key, cx);
                            this.browser_sites_set_option(scope, &command, &name, &value, cx);
                        },
                    ));
                }
                let mut label = match (option.name.as_str(), option.max) {
                    ("limit", Some(max)) => format!("Items per read (1 to {max})"),
                    ("lang", _) => "Subtitle language".to_owned(),
                    ("account", _) => {
                        "Google account number (0 is the first signed-in one)".to_owned()
                    }
                    (other, _) => format!("Default for `{other}`"),
                };
                let differs = exceptions
                    .options
                    .iter()
                    .any(|(c, n)| *c == adapter.command && *n == option.name);
                if differs {
                    label.push_str(" - differs from the global setting");
                }
                let (command, name, save_key) =
                    (adapter.command.clone(), option.name.clone(), key.clone());
                let mut row = div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_1()
                    .child(div().flex_1().min_w_0().child(note(
                        SharedString::from(format!("{prefix}-option-label-{key}")),
                        label,
                        0.7,
                    )))
                    .child(
                        div()
                            .id(SharedString::from(format!("{prefix}-option-{key}")))
                            .w(px(96.))
                            .h(px(28.))
                            .px_2()
                            .flex()
                            .items_center()
                            .rounded_md()
                            .border_1()
                            .border_color(content(0.1))
                            .child(input),
                    );
                if differs {
                    let (command, name) = (adapter.command.clone(), option.name.clone());
                    row = row.child(
                        dyn_action(format!("{prefix}-option-reset-{key}"), "Reset to global")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.browser_sites_reset(
                                    SiteReset::Option(command.clone(), name.clone()),
                                    cx,
                                )
                            })),
                    );
                }
                row.child(
                    dyn_action(format!("{prefix}-option-save-{key}"), "Save").on_click(
                        cx.listener(move |this, _, _, cx| {
                            let value = this.value(&save_key, cx);
                            this.browser_sites_set_option(scope, &command, &name, &value, cx);
                        }),
                    ),
                )
                .into_any_element()
            })
            .collect()
    }

    fn site_adapter_row(
        &mut self,
        scope: SiteScope,
        adapter: &Adapter,
        exceptions: &Exceptions,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefix = scope.prefix();
        let command = adapter.command.clone();
        let on = self.site_adapter_on(scope, &command);
        let (health, alpha) = health_line(rules::health_of(&command));
        let can_check = adapter.check.is_some() && adapter.channels.contains(&ChannelKind::Public);
        let checking = self.browser_ui.sites.checking.contains(&command);
        let open =
            self.browser_ui.sites.panes[scope.slot()].open.as_deref() == Some(command.as_str());
        let channel_text = adapter
            .channels
            .iter()
            .map(|c| c.name())
            .collect::<Vec<_>>()
            .join(" + ");
        let differs = exceptions.adapters.contains(&command);
        let login_note = match adapter.login {
            Login::None => "",
            Login::Optional => ", uses your login in Ardia if there is one",
            Login::Required => ", needs your login in Ardia",
        };
        let off_note = if adapter.default_on {
            ""
        } else {
            ", off by default"
        };
        let toggle_id = format!("{prefix}-adapter-{command}");
        let toggle = {
            let command = command.clone();
            switch_track(SharedString::from(toggle_id.clone()), command.clone(), on)
                .debug_selector(move || toggle_id.clone())
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let now = this.site_adapter_on(scope, &command);
                    this.browser_sites_set_adapter(scope, &command, !now, cx);
                }))
        };
        let mut buttons = div().flex().items_center().gap_2();
        if differs {
            let target = command.clone();
            buttons = buttons.child(
                dyn_action(
                    format!("{prefix}-reset-adapter-{command}"),
                    "Reset to global",
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.browser_sites_reset(SiteReset::Adapter(target.clone()), cx)
                })),
            );
        }
        if can_check {
            let target = command.clone();
            buttons = buttons.child(
                dyn_action(
                    format!("{prefix}-check-{command}"),
                    if checking { "Checking..." } else { "Check" },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.browser_sites_check(scope, vec![target.clone()], cx)
                })),
            );
        }
        buttons = buttons.child({
            let target = command.clone();
            dyn_action(
                format!("{prefix}-options-{command}"),
                if open { "Hide options" } else { "Options" },
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let pane = &mut this.browser_ui.sites.panes[scope.slot()];
                pane.open = (pane.open.as_deref() != Some(target.as_str())).then(|| target.clone());
                cx.notify();
            }))
        });
        let mut details = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(note(
                SharedString::from(format!("{prefix}-name-{command}")),
                format!("{command}   bundled, {channel_text}{login_note}{off_note}"),
                0.9,
            ))
            .child(note(
                SharedString::from(format!("{prefix}-summary-{command}")),
                adapter.summary.clone(),
                0.5,
            ));
        if differs {
            let global_on = self
                .site_global_file()
                .adapter_on(&SiteRules::default(), &command);
            details = details.child(note(
                SharedString::from(format!("{prefix}-differs-{command}")),
                format!(
                    "Differs from the global setting ({})",
                    if global_on { "on" } else { "off" }
                ),
                0.9,
            ));
        }
        if let Some(warning) = rules::read_warning(&command) {
            details = details.child(note(
                SharedString::from(format!("{prefix}-warning-{command}")),
                warning,
                0.9,
            ));
        }
        let details = details.child(note(
            SharedString::from(format!("{prefix}-health-{command}")),
            format!("Health: {health}"),
            alpha,
        ));
        let mut row = div().flex().flex_col().child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .child(details)
                .child(buttons)
                .child(toggle),
        );
        if open {
            row = row.children(self.site_options_rows(scope, adapter, exceptions, cx));
        }
        row.into_any_element()
    }

    fn site_adapters_card(
        &mut self,
        scope: SiteScope,
        exceptions: &Exceptions,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let prefix = scope.prefix();
        let registry = Registry::bundled();
        let adapters: Vec<Adapter> = registry.all().cloned().collect();
        let mut counts = [0usize; 4];
        for a in &adapters {
            let slot = match rules::health_of(&a.command).map(|h| h.state) {
                Some(HealthState::Ok) => 0,
                Some(HealthState::Changed) => 1,
                Some(HealthState::Unavailable) => 2,
                None => 3,
            };
            counts[slot] += 1;
        }
        let summary = format!(
            "{} ok, {} changed, {} unavailable, {} not checked",
            counts[0], counts[1], counts[2], counts[3]
        );
        let checkable: Vec<String> = adapters
            .iter()
            .filter(|a| a.check.is_some() && a.channels.contains(&ChannelKind::Public))
            .map(|a| a.command.clone())
            .collect();
        let mut rows: Vec<AnyElement> = Vec::new();
        for (index, adapter) in adapters.iter().enumerate() {
            if index > 0 {
                rows.push(div().h(px(1.)).bg(content(0.05)).into_any_element());
            }
            rows.push(self.site_adapter_row(scope, adapter, exceptions, cx));
        }
        let head = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .pt_2()
            .child(div().flex_1().min_w_0().child(note(
                SharedString::from(format!("{prefix}-summary")),
                format!("Site adapters: {summary}"),
                0.7,
            )))
            .child(
                dyn_action(format!("{prefix}-check-all"), "Check all").on_click(cx.listener(
                    move |this, _, _, cx| this.browser_sites_check(scope, checkable.clone(), cx),
                )),
            );
        let help = match scope {
            SiteScope::Global => {
                "Bundled with zptah and checked against its manifest. A switch here is for all Monos. A reply that changed shape, or a tool or site that cannot answer, shows here after the next read or check."
            }
            SiteScope::Mono => {
                "Bundled with zptah and checked against its manifest. A switch here is for this Mono only and is kept as an exception to the global setting; set it back to the global choice, or press Reset to global, and the Mono follows the global setting again."
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading("Adapters", Some(help)))
            .child(card().child(head).children(rows))
            .into_any_element()
    }

    /// The sections both pages share, for the choices of `scope`: its error, a Mono's exceptions,
    /// the public channels and the adapters with their health and defaults.
    pub(super) fn site_sections(
        &mut self,
        scope: SiteScope,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let prefix = scope.prefix();
        let mut sections: Vec<AnyElement> = Vec::new();
        if let Some(error) = self.browser_ui.sites.panes[scope.slot()].error.clone() {
            sections.push(
                crate::cloud_dialog_ui::alert(SharedString::from(format!("{prefix}-error")), error)
                    .into_any_element(),
            );
        }
        let exceptions = self.site_exceptions(scope);
        if scope == SiteScope::Mono {
            sections.push(self.site_exceptions_card(&exceptions, cx));
        }
        sections.push(self.site_channels_card(scope, &exceptions, cx));
        sections.push(self.site_adapters_card(scope, &exceptions, cx));
        sections
    }

    /// A Mono's page: its "Structured site reads" switch, then the shared sections showing only
    /// where it differs from the global setting.
    pub(super) fn browser_sites_page(&mut self, mono: &Mono, cx: &mut Context<Self>) -> AnyElement {
        let setting = mono.browser.clone().unwrap_or_default();
        let mut sections: Vec<AnyElement> =
            vec![note("mono-sites-subtitle", SUBTITLE, 0.55).into_any_element()];
        if !setting.enabled {
            sections.push(note("mono-sites-browser-off", BROWSER_OFF_NOTE, 0.7).into_any_element());
        }
        let reads_on = !setting.site.reads_off;
        let toggle = switch_track("mono-sites-reads", "Structured site reads", reads_on)
            .debug_selector(|| "mono-sites-reads".into())
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                let now = !this.browser_setting().site.reads_off;
                this.browser_sites_set_reads(!now, cx);
            }));
        sections.push(
            card()
                .child(switch_setting(
                    "Structured site reads",
                    MONO_SWITCH_NOTE,
                    false,
                    toggle.into_any_element(),
                ))
                .into_any_element(),
        );
        sections.extend(self.site_sections(SiteScope::Mono, cx));
        div()
            .id("mono-sites-page")
            .debug_selector(|| "mono-sites-page".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(Self::settings_page_header_beta("Site adapters"))
            .child(
                div()
                    .id("mono-sites-scroll")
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
}

/// Settings > Browser > Site adapters: the page of the app's Settings window. It edits the
/// choices for all Monos (the `browser-site-rules` setting of this computer) with the same
/// sections as a Mono's page, which keeps only the exceptions to them. It draws and writes through
/// the Monos manager, so the live gate and the Mono pages follow a change at once.
pub struct SiteAdaptersSettings {
    monos: Entity<Monos>,
    _observe: Subscription,
}

impl SiteAdaptersSettings {
    pub fn new(monos: Entity<Monos>, cx: &mut Context<Self>) -> Self {
        monos.update(cx, |m, cx| {
            m.browser_sites_load();
            m.browser_sites_refresh(cx);
        });
        let observe = cx.observe(&monos, |_, _, cx| cx.notify());
        Self {
            monos,
            _observe: observe,
        }
    }
}

impl Render for SiteAdaptersSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut sections: Vec<AnyElement> =
            vec![note("global-sites-subtitle", GLOBAL_SUBTITLE, 0.55).into_any_element()];
        sections.extend(
            self.monos
                .update(cx, |m, cx| m.site_sections(SiteScope::Global, cx)),
        );
        div()
            .id("global-sites-page")
            .debug_selector(|| "global-sites-page".into())
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .children(
                sections
                    .into_iter()
                    .map(|section| div().flex_shrink_0().child(section)),
            )
    }
}
