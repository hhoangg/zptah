//! The Cloud section of Project settings and the fix terminal it opens for a checklist line.
//! The Git credential panel is not a modal: it is a side panel inside the section, which owns
//! its Escape. Escape closes the fix terminal first, then the section's transient parts, then
//! the dialog (see `project_settings_escape`).
use super::project_settings::ProjectSettingsSection;
use super::*;
use crate::cloud_settings::{self, CloudSettings, Env};
use crate::fix_terminal::{FixEvent, FixTerminal};
use gpui::AnyView;
use monocode_core::cloud_sessions::project_cloud::DefaultBackend;
use std::path::PathBuf;

/// The Project settings dialog; its barrier is one below. An open select's list draws above it
/// (`cloud_settings::SELECT_PRIORITY`, 61).
pub(super) const SETTINGS_PRIORITY: usize = 60;
/// The fix terminal stacks on the dialog and over a select's list.
const FIX_PRIORITY: usize = 62;
const _: () = assert!(
    SETTINGS_PRIORITY < cloud_settings::SELECT_PRIORITY
        && cloud_settings::SELECT_PRIORITY < FIX_PRIORITY
);

pub(super) struct Child<V: 'static> {
    pub(super) view: Entity<V>,
    pub(super) _events: Subscription,
}

impl Shell {
    /// The open dialog's Cloud view.
    #[cfg(test)]
    pub(super) fn cloud_view(&self) -> Entity<CloudSettings> {
        self.project_settings
            .as_ref()
            .and_then(|open| open.views.cloud.as_ref())
            .expect("the Cloud section is open")
            .view
            .clone()
    }

    /// Opens Project settings on the Cloud section for the project at `path`, on `backend` or
    /// else the project's default backend.
    pub(super) fn open_cloud_settings(
        &mut self,
        path: String,
        backend: Option<DefaultBackend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_project_settings(
            path,
            Some(ProjectSettingsSection::Cloud),
            backend,
            window,
            cx,
        );
    }

    /// The Cloud section's view for the open dialog, created on first use so the checks it
    /// starts (credentials, readiness) run only when the section is looked at.
    pub(super) fn ensure_cloud_view(
        &mut self,
        backend: Option<DefaultBackend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &self.project_settings else {
            return;
        };
        if open.views.cloud.is_some() {
            return;
        }
        let path = open.path.clone();
        let env = Env::for_shell(
            self.store.clone(),
            self.gh.clone(),
            cloud_settings::claude_accounts(cx),
            cx,
        );
        let name = self.project_label(&path);
        let project = path.clone();
        let view = cx.new(|cx| CloudSettings::new(path.clone(), name, backend, env, cx).embedded());
        let events = cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &cloud_settings::Event, window, cx| match event {
                cloud_settings::Event::Close => this.close_project_settings(window, cx),
                cloud_settings::Event::Saved => this.cloud_settings_saved(&project, cx),
                cloud_settings::Event::Resized => cx.notify(),
                cloud_settings::Event::Fix(slot) => {
                    if let Some(command) = slot.take() {
                        this.open_fix_terminal(command, window, cx);
                    }
                }
                cloud_settings::Event::ReplaceDockerToken => {
                    this.close_project_settings(window, cx);
                    this.open_settings_id("remote#cloud-docker-accounts", window, cx);
                }
            },
        );
        if let Some(open) = &mut self.project_settings {
            open.views.cloud = Some(Child {
                view,
                _events: events,
            });
        }
    }

    /// The settings were stored: open conversations of the project forget what they read
    /// (config, default backend) and an open cloud panel follows the new defaults on the rows
    /// the user did not change.
    pub(super) fn cloud_settings_saved(&mut self, project: &str, cx: &mut Context<Self>) {
        for session in self.sessions.values() {
            if session.read(cx).summary.cwd == project {
                session.update(cx, |session, cx| session.project_cloud_saved(cx));
            }
        }
    }

    /// The project's cloud sessions changed (one started, archived, moved): the Workspace
    /// menus re-read the most recent instance the next time they open.
    pub(super) fn forget_cloud_menus(&mut self, cx: &mut Context<Self>) {
        for session in self.sessions.values() {
            session.update(cx, |session, _| session.forget_cloud_menu());
        }
    }

    fn open_fix_terminal(
        &mut self,
        command: crate::fix_terminal::FixCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &self.project_settings else {
            return;
        };
        let Some(settings) = open.views.cloud.as_ref().map(|cloud| cloud.view.clone()) else {
            return;
        };
        if open.fix.is_some() {
            return;
        }
        let cwd = if std::path::Path::new(&open.path).is_dir() {
            PathBuf::from(&open.path)
        } else {
            std::env::temp_dir()
        };
        let view = cx.new(|cx| FixTerminal::new(command, &cwd, cx));
        let events = cx.subscribe_in(
            &view,
            window,
            move |this, _, event: &FixEvent, window, cx| match event {
                FixEvent::Exited { .. } => {
                    settings.update(cx, |dialog, cx| dialog.fix_finished(cx))
                }
                FixEvent::Close => this.close_fix_terminal(window, cx),
            },
        );
        window.focus(&view.focus_handle(cx), cx);
        if let Some(open) = &mut self.project_settings {
            open.fix = Some(Child {
                view,
                _events: events,
            });
        }
        cx.notify();
    }

    pub(super) fn close_fix_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &mut self.project_settings else {
            return;
        };
        if let Some(fix) = open.fix.take() {
            fix.view.update(cx, |view, cx| view.shutdown(cx));
            // The command may have ended without the dialog hearing of it (Close first).
            let Some(settings) = open.views.cloud.as_ref().map(|cloud| cloud.view.clone()) else {
                return;
            };
            settings.update(cx, |dialog, cx| dialog.fix_finished(cx));
            window.focus(&settings.focus_handle(cx), cx);
            cx.notify();
        }
    }

    pub(super) fn cloud_modal(
        &self,
        id: &'static str,
        view: impl Into<AnyView>,
        priority: usize,
        close: fn(&mut Shell, &mut Window, &mut Context<Shell>),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.cloud_modal_sized(id, view, priority, 460., close, window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn cloud_modal_sized(
        &self,
        id: &'static str,
        view: impl Into<AnyView>,
        priority: usize,
        width: f32,
        close: fn(&mut Shell, &mut Window, &mut Context<Shell>),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = window.viewport_size();
        let width = width.min(viewport.width.as_f32() - 24.);
        let weak = cx.weak_entity();
        div()
            .absolute()
            .size_full()
            // A barrier, not a plain scrim: the window behind gets no hover, click or scroll
            // while the dialog is open.
            .child(crate::modal::barrier(
                format!("{id}-scrim"),
                priority,
                window,
            ))
            .child(
                popover(id, Anchor::Center)
                    .modal_surface(self.workspace.boxy_layout())
                    .width(width)
                    .gap(0.)
                    .max_height(viewport.height.as_f32() - 32.)
                    .priority(priority)
                    .on_dismiss(move |window, cx| {
                        let _ = weak.update(cx, |this, cx| close(this, window, cx));
                    })
                    .child(view.into()),
            )
            .into_any_element()
    }

    pub(super) fn fix_terminal_modal(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let view = self.project_settings.as_ref()?.fix.as_ref()?.view.clone();
        Some(self.cloud_modal(
            "cloud-fix-modal",
            view,
            FIX_PRIORITY,
            |this, window, cx| this.close_fix_terminal(window, cx),
            window,
            cx,
        ))
    }
}

#[cfg(test)]
mod tests;
