//! Settings > Site adapters: the page for structured site reads (`site_read`, see
//! `docs/browser/site-read.md`). It has the Mono's "Structured site reads" switch, the public
//! channels (GitHub with `gh`, YouTube with `yt-dlp`, Hacker News, arXiv), the bundled adapters
//! with an on/off switch, their health and a Check button, and the defaults an adapter runs with.
//!
//! A choice is saved for this Mono (`MonoBrowser::site`, in the roster) or for all Monos (the
//! settings store, [`GLOBAL_KEY`]); the gate reads both on every call. User-added adapters and
//! adapters a Mono proposes are not part of this build, so the page has no section for them yet.
//! Anything that runs a tool or the network goes through `BrowserOps` and runs on a worker.
use super::browser_ui::{action, ago, note};
use super::panels::{card, heading, switch_setting, switch_track};
use super::*;
use monocode_core::mono::browser::sites::rules::{
    self, CHANNELS, GLOBAL_KEY, Health, HealthState, ToolStatus, YtDlp,
};
use monocode_core::mono::browser::sites::{Adapter, ChannelKind, Registry, SiteRules};
use std::collections::BTreeSet;

pub const SUBTITLE: &str = "The reads a Mono can make in one call, such as a Hacker News front page or a GitHub issue, instead of opening and scrolling a page. They only read.";
const MONO_SWITCH_NOTE: &str = "On by default. When off, this Mono's site reads answer with an error and it uses the browser tools instead.";
const BROWSER_OFF_NOTE: &str = "The browser is off for this Mono, so it makes no site reads yet. These choices apply once it is on.";

/// What the page keeps between frames.
#[derive(Default)]
pub struct SitesUi {
    /// The choices below are for all Monos (`true`) or for this Mono.
    pub(super) all_monos: bool,
    /// `gh` and `yt-dlp` on this computer; none until the first answer arrives.
    pub(super) tools: Option<ToolStatus>,
    /// The commands whose check is running.
    pub(super) checking: BTreeSet<String>,
    /// The command whose defaults are open.
    pub(super) open: Option<String>,
    pub(super) error: Option<String>,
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
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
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

    /// The rules the page edits: this Mono's, or the global ones.
    fn site_edited(&self) -> SiteRules {
        if self.browser_ui.sites.all_monos {
            self.site_global_file()
        } else {
            self.browser_setting().site
        }
    }

    /// What the page shows for an adapter: the edited set, then the other, then on.
    fn site_adapter_on(&self, command: &str) -> bool {
        if self.browser_ui.sites.all_monos {
            self.site_global_file()
                .adapter_on(&SiteRules::default(), command)
        } else {
            self.browser_setting()
                .site
                .adapter_on(&self.site_global_file(), command)
        }
    }

    fn site_channel_on(&self, site: &str) -> bool {
        if self.browser_ui.sites.all_monos {
            self.site_global_file()
                .channel_on(&SiteRules::default(), site)
        } else {
            self.browser_setting()
                .site
                .channel_on(&self.site_global_file(), site)
        }
    }

    /// Changes the edited set (this Mono's or the global one) and saves it.
    pub(super) fn browser_sites_edit(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut SiteRules) -> Result<(), String>,
    ) {
        self.browser_ui.sites.error = None;
        if self.browser_ui.sites.all_monos {
            let mut next = self.site_global_file();
            if let Err(error) = change(&mut next) {
                self.browser_ui.sites.error = Some(error);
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
                Ok(()) => rules::set_global_rules(next),
                Err(error) => self.browser_ui.sites.error = Some(error),
            }
            cx.notify();
            return;
        }
        let mut result = Ok(());
        self.browser_edit(cx, |b| result = change(&mut b.site));
        if let Err(error) = result {
            self.browser_ui.sites.error = Some(error);
            cx.notify();
        }
    }

    pub fn browser_sites_set_scope(&mut self, all_monos: bool, cx: &mut Context<Self>) {
        self.browser_ui.sites.all_monos = all_monos;
        self.browser_ui.sites.open = None;
        self.browser_ui.sites.error = None;
        cx.notify();
    }

    pub fn browser_sites_set_reads(&mut self, on: bool, cx: &mut Context<Self>) {
        self.browser_edit(cx, |b| b.site.reads_off = !on);
    }

    pub fn browser_sites_set_adapter(&mut self, command: &str, on: bool, cx: &mut Context<Self>) {
        let command = command.to_owned();
        self.browser_sites_edit(cx, move |r| {
            // Back to the other set's choice when that is what it already says.
            r.adapters.insert(command, on);
            Ok(())
        });
    }

    pub fn browser_sites_set_channel(&mut self, site: &str, on: bool, cx: &mut Context<Self>) {
        let site = site.to_owned();
        self.browser_sites_edit(cx, move |r| {
            r.channels.insert(site, on);
            Ok(())
        });
    }

    /// Saves one default of an adapter from its field; an empty field clears it.
    pub fn browser_sites_set_option(
        &mut self,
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
        self.browser_sites_edit(cx, move |r| r.set_option(&adapter, &name, &value));
    }

    /// Reads which of `gh` and `yt-dlp` are installed, on a worker.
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
    pub fn browser_sites_check(&mut self, commands: Vec<String>, cx: &mut Context<Self>) {
        let commands: Vec<String> = commands
            .into_iter()
            .filter(|c| !self.browser_ui.sites.checking.contains(c))
            .collect();
        if commands.is_empty() {
            return;
        }
        self.browser_ui.sites.error = None;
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
                        this.browser_ui.sites.error = Some(format!("{command}: {error}"));
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn site_option_field(&self, command: &str, name: &str) -> String {
        let scope = if self.browser_ui.sites.all_monos {
            "all".to_owned()
        } else {
            self.active.clone().unwrap_or_default()
        };
        format!("site-option:{scope}:{command}:{name}")
    }

    fn site_scope_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let all = self.browser_ui.sites.all_monos;
        let pick = |id: &'static str, label: &'static str, selected: bool, value: bool| {
            action(id, label)
                .when(selected, |d| d.bg(content(0.1)).text_color(content(1.)))
                .aria_selected(selected)
                .on_click(
                    cx.listener(move |this, _, _, cx| this.browser_sites_set_scope(value, cx)),
                )
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .px_1()
            .child(note("mono-sites-scope-label", "Apply choices to", 0.55))
            .child(pick("mono-sites-scope-mono", "This Mono", !all, false))
            .child(pick("mono-sites-scope-all", "All Monos", all, true))
            .into_any_element()
    }

    fn site_channels_card(&self, cx: &mut Context<Self>) -> AnyElement {
        let tools = self.browser_ui.sites.tools.clone();
        let rows: Vec<AnyElement> = CHANNELS
            .iter()
            .map(|(site, label)| {
                let on = self.site_channel_on(site);
                let id = format!("mono-sites-channel-{site}");
                let name = (*site).to_owned();
                let toggle = switch_track(SharedString::from(id.clone()), *label, on)
                    .debug_selector({
                        let id = id.clone();
                        move || id.clone()
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let now = this.site_channel_on(&name);
                        this.browser_sites_set_channel(&name, !now, cx);
                    }));
                switch_setting(
                    label,
                    &channel_note(site, tools.as_ref()),
                    false,
                    toggle.into_any_element(),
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

    fn site_options_rows(&mut self, adapter: &Adapter, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let edited = self.site_edited();
        let global = self.site_global_file();
        let none = SiteRules::default();
        adapter
            .options()
            .into_iter()
            .map(|option| {
                let key = self.site_option_field(&adapter.command, &option.name);
                let saved = if self.browser_ui.sites.all_monos {
                    edited.option(&none, &adapter.command, &option.name)
                } else {
                    edited.option(&global, &adapter.command, &option.name)
                }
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
                            this.browser_sites_set_option(&command, &name, &value, cx);
                        },
                    ));
                }
                let label = match (option.name.as_str(), option.max) {
                    ("limit", Some(max)) => format!("Items per read (1 to {max})"),
                    ("lang", _) => "Subtitle language".to_owned(),
                    (other, _) => format!("Default for `{other}`"),
                };
                let (command, name, save_key) =
                    (adapter.command.clone(), option.name.clone(), key.clone());
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .py_1()
                    .child(div().flex_1().min_w_0().child(note(
                        SharedString::from(format!("mono-sites-option-label-{key}")),
                        label,
                        0.7,
                    )))
                    .child(
                        div()
                            .id(SharedString::from(format!("mono-sites-option-{key}")))
                            .w(px(96.))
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
                        dyn_action(format!("mono-sites-option-save-{key}"), "Save").on_click(
                            cx.listener(move |this, _, _, cx| {
                                let value = this.value(&save_key, cx);
                                this.browser_sites_set_option(&command, &name, &value, cx);
                            }),
                        ),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn site_adapter_row(&mut self, adapter: &Adapter, cx: &mut Context<Self>) -> AnyElement {
        let command = adapter.command.clone();
        let on = self.site_adapter_on(&command);
        let (health, alpha) = health_line(rules::health_of(&command));
        let can_check = adapter.check.is_some() && adapter.channels.contains(&ChannelKind::Public);
        let checking = self.browser_ui.sites.checking.contains(&command);
        let open = self.browser_ui.sites.open.as_deref() == Some(command.as_str());
        let channel_text = adapter
            .channels
            .iter()
            .map(|c| c.name())
            .collect::<Vec<_>>()
            .join(" + ");
        let toggle_id = format!("mono-sites-adapter-{command}");
        let toggle = {
            let command = command.clone();
            switch_track(SharedString::from(toggle_id.clone()), command.clone(), on)
                .debug_selector(move || toggle_id.clone())
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let now = this.site_adapter_on(&command);
                    this.browser_sites_set_adapter(&command, !now, cx);
                }))
        };
        let mut buttons = div().flex().items_center().gap_2();
        if can_check {
            let target = command.clone();
            buttons = buttons.child(
                dyn_action(
                    format!("mono-sites-check-{command}"),
                    if checking { "Checking..." } else { "Check" },
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.browser_sites_check(vec![target.clone()], cx)
                })),
            );
        }
        buttons = buttons.child({
            let target = command.clone();
            dyn_action(
                format!("mono-sites-options-{command}"),
                if open { "Hide options" } else { "Options" },
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                let sites = &mut this.browser_ui.sites;
                sites.open =
                    (sites.open.as_deref() != Some(target.as_str())).then(|| target.clone());
                cx.notify();
            }))
        });
        let mut row = div().flex().flex_col().child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(note(
                            SharedString::from(format!("mono-sites-name-{command}")),
                            format!("{command}   bundled, {channel_text}"),
                            0.9,
                        ))
                        .child(note(
                            SharedString::from(format!("mono-sites-summary-{command}")),
                            adapter.summary.clone(),
                            0.5,
                        ))
                        .child(note(
                            SharedString::from(format!("mono-sites-health-{command}")),
                            format!("Health: {health}"),
                            alpha,
                        )),
                )
                .child(buttons)
                .child(toggle),
        );
        if open {
            row = row.children(self.site_options_rows(adapter, cx));
        }
        row.into_any_element()
    }

    fn site_adapters_card(&mut self, cx: &mut Context<Self>) -> AnyElement {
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
            rows.push(self.site_adapter_row(adapter, cx));
        }
        let head = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .pt_2()
            .child(div().flex_1().min_w_0().child(note(
                "mono-sites-summary",
                format!("Site adapters: {summary}"),
                0.7,
            )))
            .child(action("mono-sites-check-all", "Check all").on_click(
                cx.listener(move |this, _, _, cx| this.browser_sites_check(checkable.clone(), cx)),
            ));
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading(
                "Adapters",
                Some("Bundled with zptah and checked against its manifest. A switch is for this Mono or for all Monos, as chosen above. A reply that changed shape, or a tool or site that cannot answer, shows here after the next read or check."),
            ))
            .child(card().child(head).children(rows))
            .into_any_element()
    }

    pub(super) fn browser_sites_page(&mut self, mono: &Mono, cx: &mut Context<Self>) -> AnyElement {
        let setting = mono.browser.clone().unwrap_or_default();
        let mut sections: Vec<AnyElement> =
            vec![note("mono-sites-subtitle", SUBTITLE, 0.55).into_any_element()];
        if let Some(error) = self.browser_ui.sites.error.clone() {
            sections
                .push(crate::cloud_dialog_ui::alert("mono-sites-error", error).into_any_element());
        }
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
        sections.push(self.site_scope_row(cx));
        sections.push(self.site_channels_card(cx));
        sections.push(self.site_adapters_card(cx));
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
