//! The cloud status chip in the footer, the last item of the terminal controls group (right of
//! Terminal, or of the running-terminals chip that replaces it): how many
//! cloud workspaces (codespaces and Docker sandboxes) of the open project there are and in which
//! state (running, stopping, stopped, failed, deleting, unknown), so a forgotten one that keeps
//! billing, or a Stop that is not finishing, is visible without opening anything. Clicking it (or
//! Enter or Space with it focused) opens the Cloud workspaces side drawer, the only way into it.
//!
//! What it reads is [`monocode_core::cloud_sessions::footer_status::FooterStatus`], computed
//! from the overview the dialog loads (`gh codespace list` and `sbx ls`, which never wake a
//! workspace, cached by the core service for 30 s). Asking is deliberately sparse:
//!
//! * only for a project that uses cloud ([`monocode_core::cloud_sessions::CloudSessions::project_uses_cloud`],
//!   a store read) so a plain project never starts `gh`;
//! * at most about once a minute ([`REFRESH_EVERY`]) and only while the window is active;
//! * a failing `gh` or `sbx` is silent: that backend lists nothing, so with nothing listed the
//!   chip is hidden. No toast, no error text;
//! * the chip shows while the project has at least one workspace, in any state (running,
//!   starting, stopping, stopped, failed), because the drawer is the only way to reach (and
//!   delete) a stopped or failed one. With none, or for a project that does not use cloud or a
//!   remote one, it shows nothing;
//! * a workspace that is stopping keeps the chip on screen (`1 stopping`, neutral colour), a
//!   stopped one shows as `1 stopped`, and the chip turns to the warning colour once a workspace
//!   has been stopping for more than 15 minutes
//!   ([`monocode_core::cloud_sessions::stopping::STOPPING_WARN`]) or has another concern.
use super::OpenCloudStatus;
use crate::{
    cloud_mark::{CloudTip, backend_name},
    runtime::Database,
    theme::*,
};
use gpui::{
    Context, EventEmitter, FocusHandle, Focusable, Render, Role, SharedString, Window, div,
    prelude::*,
};
use monocode_core::cloud_sessions::footer_status::{FooterEntry, FooterStatus};
use monocode_core::mono::cloud_api::CloudApi;
use std::{sync::Arc, time::Duration};

/// How often the chip asks again while the window is active. The core service reuses an overview
/// for 30 s ([`monocode_core::cloud_sessions::workspaces::WORKSPACES_TTL`]), so every ask is a
/// real read of `gh` and `sbx`.
pub(crate) const REFRESH_EVERY: Duration = Duration::from_secs(60);
/// The tooltip names at most this many workspaces, then "and N more".
const TIP_ENTRIES: usize = 5;

/// The outside world the dialog reaches: the app's cloud service and its store.
#[derive(Clone)]
pub(crate) struct Env {
    /// `None` uses the process-wide service ([`CloudApi::shared`]), built on first use off the
    /// UI thread; tests pass their own over fake `gh` and `sbx`.
    pub api: Option<Arc<CloudApi>>,
    pub store: Database,
}

impl Env {
    pub(crate) fn system(store: Database) -> Self {
        Self { api: None, store }
    }
    pub(crate) fn api(&self) -> Result<Arc<CloudApi>, String> {
        match &self.api {
            Some(api) => Ok(api.clone()),
            None => CloudApi::shared(&self.store),
        }
    }
}

pub(crate) enum Event {
    /// The chip was activated: open the Cloud workspaces drawer of this project, reading through
    /// the same service the chip reads through.
    Open { project: String, env: Env },
}

pub(crate) struct CloudChip {
    /// `None` until the shell hands over its store; the chip then asks nobody.
    env: Option<Env>,
    /// The local project the chip reports on (a cloud session's own project, not its
    /// `remote://` folder). Empty: none.
    project: String,
    window_active: bool,
    classic: bool,
    status: FooterStatus,
    /// A load is running.
    loading: bool,
    /// A load started since the last tick: events (a new project, the window coming back) do not
    /// ask again until the next one, which keeps it to about one ask per [`REFRESH_EVERY`].
    asked: bool,
    /// Bumped when the project changes, so a late answer for the old one is dropped.
    generation: u64,
    focus: FocusHandle,
    _tick: gpui::Task<()>,
}

impl EventEmitter<Event> for CloudChip {}

impl Focusable for CloudChip {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl CloudChip {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH_EVERY).await;
                if this
                    .update(cx, |this, cx| {
                        this.asked = false;
                        this.refresh(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            env: None,
            project: String::new(),
            window_active: false,
            classic: false,
            status: FooterStatus::default(),
            loading: false,
            asked: false,
            generation: 0,
            focus: cx.focus_handle(),
            _tick: tick,
        }
    }

    pub(crate) fn set_env(&mut self, env: Env, cx: &mut Context<Self>) {
        self.env = Some(env);
        self.refresh(cx);
    }

    /// The project the chip reports on. A different one hides the chip until it has been read.
    pub(crate) fn set_project(&mut self, project: String, cx: &mut Context<Self>) {
        if self.project == project {
            return;
        }
        self.project = project;
        self.generation += 1;
        self.asked = false;
        if self.status != FooterStatus::default() {
            self.status = FooterStatus::default();
            cx.notify();
        }
        self.refresh(cx);
    }

    /// The window gained or lost focus. Coming back asks again (when the last ask is older than
    /// a tick); while it is inactive nothing is asked.
    pub(crate) fn set_window_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.window_active == active {
            return;
        }
        self.window_active = active;
        if active {
            self.refresh(cx);
        }
    }

    pub(crate) fn set_classic(&mut self, classic: bool, cx: &mut Context<Self>) {
        if self.classic != classic {
            self.classic = classic;
            cx.notify();
        }
    }

    /// A stop or delete changed what the dialog shows: read again right away (the core service
    /// forgot its cached overview, so this is a real read), if the window is active.
    pub(crate) fn changed(&mut self, cx: &mut Context<Self>) {
        self.asked = false;
        self.refresh(cx);
    }

    /// The chip shows: the project has a workspace, in any state.
    pub(crate) fn visible(&self) -> bool {
        self.status.visible()
    }

    #[cfg(test)]
    pub(crate) fn status(&self) -> &FooterStatus {
        &self.status
    }
    #[cfg(test)]
    pub(crate) fn project(&self) -> &str {
        &self.project
    }
    #[cfg(test)]
    pub(crate) fn warns(&self) -> bool {
        self.status.warns()
    }
    #[cfg(test)]
    pub(crate) fn focus(&self) -> &FocusHandle {
        &self.focus
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.window_active || self.loading || self.asked || self.project.is_empty() {
            return;
        }
        let Some(env) = self.env.clone() else { return };
        // A test that did not bring its own service must never reach the real gh and sbx.
        if cfg!(test) && env.api.is_none() {
            return;
        }
        self.loading = true;
        self.asked = true;
        let (project, generation) = (self.project.clone(), self.generation);
        cx.spawn(async move |this, cx| {
            let status = cx
                .background_executor()
                .spawn(async move { read(&env, &project) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                // The project changed while this ran: it answers a question nobody asks now.
                if this.generation != generation {
                    this.asked = false;
                    this.refresh(cx);
                    return;
                }
                if this.status != status {
                    this.status = status;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn open(&mut self, cx: &mut Context<Self>) {
        if let Some(env) = self.env.clone().filter(|_| !self.project.is_empty()) {
            cx.emit(Event::Open {
                project: self.project.clone(),
                env,
            });
        }
    }
}

/// One read, on a worker thread. Anything that goes wrong reads as "no workspaces".
fn read(env: &Env, project: &str) -> FooterStatus {
    let Ok(api) = env.api() else {
        return FooterStatus::default();
    };
    let cloud = api.cloud();
    if !cloud.project_uses_cloud(project) {
        return FooterStatus::default();
    }
    FooterStatus::of(
        &cloud.workspaces_overview(project, false),
        monocode_core::time::now_ms(),
    )
}

/// The chip's text: the non-zero counts, in this order, joined by commas: `2 running`,
/// `1 stopping`, `1 stopped`, `1 failed`, `1 deleting`, `1 unknown`,
/// `2 running, 1 stopping`.
pub(crate) fn label(status: &FooterStatus) -> String {
    [
        (status.running, "running"),
        (status.stopping, "stopping"),
        (status.stopped, "stopped"),
        (status.failed, "failed"),
        (status.deleting, "deleting"),
        (status.unknown, "unknown"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, word)| format!("{count} {word}"))
    .collect::<Vec<_>>()
    .join(", ")
}

fn entry_line(entry: &FooterEntry) -> String {
    let mut line = format!(
        "{} \u{b7} {} \u{b7} {}",
        backend_name(entry.backend),
        entry.name,
        entry.state.label()
    );
    if let Some(concern) = entry.concern {
        line.push_str(" \u{2014} ");
        line.push_str(concern.label());
    }
    line
}

/// What the tooltip and the accessible description say: the headline, a line per workspace
/// (the ones with a concern first, the rest as the overview ordered them, stopped ones too) and
/// how to act.
pub(crate) fn tip_text(status: &FooterStatus) -> String {
    let mut lines = vec![format!("Cloud workspaces: {}", label(status))];
    let mut entries: Vec<&FooterEntry> = status.entries.iter().collect();
    entries.sort_by_key(|e| e.concern.is_none());
    lines.extend(entries.iter().take(TIP_ENTRIES).map(|e| entry_line(e)));
    if entries.len() > TIP_ENTRIES {
        lines.push(format!("and {} more", entries.len() - TIP_ENTRIES));
    }
    lines.push("Click to manage".into());
    lines.join("\n")
}

impl Render for CloudChip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.visible() {
            return div().into_any_element();
        }
        let warns = self.status.warns();
        let classic = self.classic;
        let tip: SharedString = tip_text(&self.status).into();
        let label = label(&self.status);
        let color = if warns {
            warning_color()
        } else {
            content(0.55)
        };
        // The same button the footer's Terminal control is: the shell places it as the last item
        // of the terminal controls group, so it carries no margins of its own.
        footer_button(classic)
            .id("cloud-status-chip")
            .debug_selector(|| "cloud-status-chip".into())
            .role(Role::Button)
            .aria_label(format!(
                "Cloud workspaces: {label}{}",
                if warns { ", needs attention" } else { "" }
            ))
            .aria_description(tip.clone())
            .track_focus(&self.focus)
            .key_context("CloudChip")
            .tab_index(0)
            .text_color(color)
            .when(warns, |d| d.bg(warning_color().opacity(0.14)))
            .cursor_pointer()
            .hover(move |s| {
                s.bg(if warns {
                    warning_color().opacity(0.24)
                } else {
                    content(0.1)
                })
            })
            .child(icon("cloud", FOOTER_ICON_SIZE).text_color(color))
            .child(
                div()
                    .debug_selector(|| "cloud-status-chip-label".into())
                    .child(label),
            )
            .tooltip(move |_, cx| cx.new(|_| CloudTip(tip.clone())).into())
            .on_click(cx.listener(|this, _, _, cx| this.open(cx)))
            .on_action(cx.listener(|this, _: &OpenCloudStatus, _, cx| this.open(cx)))
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "../cloud_workspaces_dialog/chip_tests.rs"]
mod tests;
