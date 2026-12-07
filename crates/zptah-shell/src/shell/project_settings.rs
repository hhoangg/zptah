use super::project_cloud::{Child, SETTINGS_PRIORITY};
use super::*;
use crate::cloud_settings::CloudSettings;
use crate::fix_terminal::FixTerminal;
use crate::git_identity_settings::{Env as GitIdentityEnv, GitIdentitySettings};
use crate::{
    project_background::ProjectBackground,
    project_settings::{AppearanceControls, BackgroundDialog, Event, project_icon},
    project_theme::ThemeDialog,
    sectioned_dialog::{NavItem, SectionedDialog, card, heading},
};
use monocode_core::cloud_sessions::project_cloud::DefaultBackend;
use monocode_core::project_appearance::ProjectAppearance;

#[cfg(test)]
mod git_identity_tests;

/// Tests that read a whole long form at once raise the dialog's height cap with this.
#[cfg(test)]
pub(crate) struct TestDialogHeight(pub f32);
#[cfg(test)]
impl gpui::Global for TestDialogHeight {}

/// A page of the Project settings dialog. Add a variant here and to `ALL` to add a section.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ProjectSettingsSection {
    #[default]
    Appearance,
    Cloud,
    GitIdentity,
}

impl ProjectSettingsSection {
    pub(crate) const ALL: [Self; 3] = [Self::Appearance, Self::Cloud, Self::GitIdentity];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Cloud => "Cloud",
            Self::GitIdentity => "Git identity",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Appearance => "palette",
            Self::Cloud => "cloud-upload",
            Self::GitIdentity => "settings",
        }
    }

    /// Whether the dialog lists the section for a project. Remote folders have no Cloud. Git
    /// identity stays listed for them and says it is not available there.
    pub(crate) fn visible(self, remote: bool) -> bool {
        match self {
            Self::Appearance => true,
            Self::Cloud => !remote,
            Self::GitIdentity => true,
        }
    }
}

/// The views of the sections that have one.
pub(super) struct ProjectSettingsViews {
    pub(super) appearance: Entity<AppearanceControls>,
    pub(super) theme: Entity<ThemeDialog>,
    pub(super) background: Entity<BackgroundDialog>,
    /// Created the first time the Cloud section is shown.
    pub(super) cloud: Option<Child<CloudSettings>>,
    /// Created the first time the Git identity section is shown.
    pub(super) git_identity: Option<Entity<GitIdentitySettings>>,
}

/// The open Project settings dialog of one project.
pub(super) struct OpenProjectSettings {
    pub(super) path: String,
    pub(super) section: ProjectSettingsSection,
    pub(super) views: ProjectSettingsViews,
    pub(super) fix: Option<Child<FixTerminal>>,
    focus: FocusHandle,
    _events: Vec<Subscription>,
}

impl Shell {
    pub(super) fn appearance(&self, path: &str) -> ProjectAppearance {
        self.workspace
            .project_appearance
            .get(path)
            .cloned()
            .unwrap_or_default()
    }
    pub(super) fn project_label(&self, path: &str) -> String {
        self.appearance(path).label(path)
    }
    pub(super) fn project_mark(&self, path: &str, side: f32) -> AnyElement {
        project_icon(&self.appearance(path), path, side)
    }
    pub(super) fn save_project_appearance(
        &mut self,
        path: String,
        mut appearance: ProjectAppearance,
        cx: &mut Context<Self>,
    ) {
        appearance.normalize();
        for session in self.sessions.values() {
            if session.read(cx).summary.cwd == path {
                session.update(cx, |session, cx| {
                    session.set_project_appearance(appearance.clone(), cx)
                });
            }
        }
        self.workspace.project_appearance.insert(path, appearance);
        self.invalidate_chrome(cx);
        self.persist(cx);
        cx.notify();
    }
    pub(super) fn project_appearance_controls(
        &self,
        path: &str,
        events: &mut Vec<Subscription>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<AppearanceControls> {
        let path = path.to_owned();
        let controls =
            cx.new(|cx| AppearanceControls::new(path.clone(), self.appearance(&path), cx));
        events.push(cx.subscribe_in(
            &controls,
            window,
            move |this, _, event: &Event, window, cx| match event {
                Event::Changed(appearance) => {
                    this.save_project_appearance(path.clone(), appearance.clone(), cx)
                }
                Event::Close => {
                    this.close_menu(cx);
                    this.focus_workspace(window, cx);
                }
            },
        ));
        controls
    }
    /// Opens Project settings for `path` on `section`, or else on the section used last.
    /// `backend` picks the Cloud tab when the dialog lands on Cloud.
    pub(super) fn open_project_settings(
        &mut self,
        path: String,
        section: Option<ProjectSettingsSection>,
        backend: Option<DefaultBackend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(cx);
        self.close_preview(cx);
        self.drop_project_settings(cx);
        let remote = path.starts_with(monocode_core::remote::REMOTE_PATH_PREFIX);
        let explicit = section;
        let mut section = section.unwrap_or(self.project_settings_section);
        if !section.visible(remote) {
            section = ProjectSettingsSection::Appearance;
        }
        // The theme shows live, so the project opens first.
        if section == ProjectSettingsSection::Appearance && self.workspace.project != path {
            self.select_project(path.clone(), window, cx);
        }
        let appearance = self.appearance(&path);
        let prefs = &self.workspace.preferences;
        let light = prefs.theme == "light"
            || (prefs.theme == "system"
                && matches!(
                    window.appearance(),
                    gpui::WindowAppearance::Light | gpui::WindowAppearance::VibrantLight
                ));
        let app = prefs.project_theme();
        let mut events = Vec::new();
        let controls = cx.new(|cx| AppearanceControls::new(path.clone(), appearance.clone(), cx));
        let theme = cx.new(|cx| {
            ThemeDialog::new(path.clone(), appearance.clone(), app, light, cx).embedded()
        });
        let background =
            cx.new(|cx| BackgroundDialog::new(path.clone(), appearance, cx).embedded());
        events.push(self.project_settings_events(&controls, &path, false, window, cx));
        events.push(self.project_settings_events(&theme, &path, true, window, cx));
        events.push(self.project_settings_events(&background, &path, true, window, cx));
        let focus = cx.focus_handle();
        self.project_settings = Some(OpenProjectSettings {
            path,
            section,
            views: ProjectSettingsViews {
                appearance: controls,
                theme,
                background,
                cloud: None,
                git_identity: None,
            },
            fix: None,
            focus,
            _events: events,
        });
        // Only a choice is remembered: the fallback for a remote project is not one.
        if explicit.is_some_and(|asked| asked == section) {
            self.project_settings_section = section;
        }
        if section == ProjectSettingsSection::Cloud {
            self.ensure_cloud_view(backend, window, cx);
        }
        if section == ProjectSettingsSection::GitIdentity {
            self.ensure_git_identity_view(cx);
        }
        self.focus_project_settings(window, cx);
        cx.notify();
    }

    fn ensure_git_identity_view(&mut self, cx: &mut Context<Self>) {
        let Some(open) = &self.project_settings else {
            return;
        };
        if open.views.git_identity.is_some() {
            return;
        }
        let path = open.path.clone();
        let env = GitIdentityEnv::for_shell(self.store.clone(), cx);
        let view = cx.new(|cx| GitIdentitySettings::new(path, env, cx));
        if let Some(open) = &mut self.project_settings {
            open.views.git_identity = Some(view);
        }
    }

    /// Saves what a section view changed and tells the other views, which each hold a copy.
    fn project_settings_events<T: gpui::EventEmitter<Event>>(
        &mut self,
        view: &Entity<T>,
        path: &str,
        closes: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let path = path.to_owned();
        cx.subscribe_in(
            view,
            window,
            move |this, _, event: &Event, window, cx| match event {
                Event::Changed(appearance) => {
                    this.save_project_appearance(path.clone(), appearance.clone(), cx);
                    this.sync_project_settings_appearance(appearance, cx);
                }
                // Enter in the name field keeps the dialog open.
                Event::Close if !closes => {}
                Event::Close => this.close_project_settings(window, cx),
            },
        )
    }

    fn sync_project_settings_appearance(
        &mut self,
        appearance: &ProjectAppearance,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &self.project_settings else {
            return;
        };
        let views = (
            open.views.appearance.clone(),
            open.views.theme.clone(),
            open.views.background.clone(),
        );
        views
            .0
            .update(cx, |v, _| v.set_appearance(appearance.clone()));
        views
            .1
            .update(cx, |v, _| v.set_appearance(appearance.clone()));
        views
            .2
            .update(cx, |v, _| v.set_appearance(appearance.clone()));
    }

    /// Gives the keyboard to the section on show.
    fn focus_project_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.project_settings else {
            return;
        };
        let handle = match (open.section, &open.views.cloud) {
            (ProjectSettingsSection::Cloud, Some(cloud)) => cloud.view.focus_handle(cx),
            _ => open.focus.clone(),
        };
        window.focus(&handle, cx);
    }

    pub(super) fn set_project_settings_section(
        &mut self,
        section: ProjectSettingsSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = &self.project_settings else {
            return;
        };
        let remote = open
            .path
            .starts_with(monocode_core::remote::REMOTE_PATH_PREFIX);
        if open.section == section || !section.visible(remote) {
            return;
        }
        let (path, background) = (open.path.clone(), open.views.background.clone());
        // An effect list left open would reappear when the section comes back.
        background.update(cx, |dialog, cx| {
            dialog.close_transient(window, cx);
        });
        if section == ProjectSettingsSection::Appearance && self.workspace.project != path {
            self.select_project(path, window, cx);
        }
        if let Some(open) = &mut self.project_settings {
            open.section = section;
        }
        self.project_settings_section = section;
        if section == ProjectSettingsSection::Cloud {
            self.ensure_cloud_view(None, window, cx);
        }
        if section == ProjectSettingsSection::GitIdentity {
            self.ensure_git_identity_view(cx);
        }
        self.focus_project_settings(window, cx);
        cx.notify();
    }

    /// Ends everything the dialog and its children run, and forgets them.
    fn drop_project_settings(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.project_settings.take() else {
            return false;
        };
        if let Some(fix) = open.fix {
            fix.view.update(cx, |view, cx| view.shutdown(cx));
        }
        if let Some(cloud) = open.views.cloud {
            cloud.view.update(cx, |view, cx| view.shutdown(cx));
        }
        true
    }

    pub(super) fn close_project_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drop_project_settings(cx) {
            self.focus_workspace(window, cx);
            cx.notify();
        }
    }

    /// Escape closes the innermost layer first: the fix terminal, then what the open section
    /// has up (a select, the Git credential panel, the effect list), then the dialog. A
    /// terminal with the keyboard keeps Escape for its program.
    pub(super) fn project_settings_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.project_settings else {
            return;
        };
        if let Some(fix) = &open.fix {
            if !fix.view.read(cx).terminal_focused(window, cx) {
                self.close_fix_terminal(window, cx);
            }
            return;
        }
        match open.section {
            ProjectSettingsSection::Cloud => {
                let Some(cloud) = open.views.cloud.as_ref().map(|cloud| cloud.view.clone()) else {
                    return self.close_project_settings(window, cx);
                };
                if cloud.read(cx).terminal_focused(window, cx) {
                    return;
                }
                if cloud.update(cx, |dialog, cx| dialog.dismiss_transient(Some(window), cx)) {
                    return;
                }
            }
            ProjectSettingsSection::GitIdentity => {
                if let Some(view) = open.views.git_identity.clone()
                    && view.update(cx, |page, cx| page.dismiss_transient(Some(window), cx))
                {
                    return;
                }
            }
            _ => {
                let background = open.views.background.clone();
                if background.update(cx, |dialog, cx| dialog.close_transient(window, cx)) {
                    return;
                }
            }
        }
        self.close_project_settings(window, cx);
    }

    pub(super) fn project_settings_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.project_settings.as_ref()?;
        let section = open.section;
        let remote = open
            .path
            .starts_with(monocode_core::remote::REMOTE_PATH_PREFIX);
        let focus = open.focus.clone();
        let popup_region = open.views.background.read(cx).popup_region();
        let label = self.project_label(&open.path);
        let body = match section {
            ProjectSettingsSection::Appearance => self.appearance_section(&label),
            ProjectSettingsSection::Cloud => match &open.views.cloud {
                Some(cloud) => div()
                    .id("project-settings-cloud")
                    .debug_selector(|| "project-settings-cloud".into())
                    .flex_1()
                    .min_h_0()
                    .child(cloud.view.clone())
                    .into_any_element(),
                None => div().into_any_element(),
            },
            ProjectSettingsSection::GitIdentity => match &open.views.git_identity {
                Some(view) => div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(view.clone())
                    .into_any_element(),
                None => div().into_any_element(),
            },
        };
        let nav = ProjectSettingsSection::ALL
            .into_iter()
            .filter(|tab| tab.visible(remote))
            .map(|tab| {
                NavItem::new(
                    tab.label(),
                    tab.icon(),
                    tab == section,
                    cx.listener(move |this, _, window, cx| {
                        this.set_project_settings_section(tab, window, cx)
                    }),
                )
            })
            .collect::<Vec<_>>();
        let weak = cx.weak_entity();
        let weak_close = cx.weak_entity();
        let weak_key = cx.weak_entity();
        let dialog = SectionedDialog::new("project-settings", "Project settings", &focus);
        #[cfg(test)]
        let dialog = match cx.try_global::<TestDialogHeight>() {
            Some(height) => dialog.max_height(height.0),
            None => dialog,
        };
        Some(
            dialog
                .nav_title("Project settings")
                .close_button("project-settings-close", "Close project settings")
                .classic(self.workspace.boxy_layout())
                .animated(true)
                .themed_scrim(true)
                .priority(SETTINGS_PRIORITY)
                .ignore(popup_region)
                .nav(nav)
                .on_dismiss(move |window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        // A press outside the dialog that also dismisses an open select's
                        // list (the list's own listener handles it in the same press) closes
                        // only the list.
                        let list_open = this.project_settings.as_ref().is_some_and(|open| {
                            open.views
                                .cloud
                                .as_ref()
                                .is_some_and(|cloud| cloud.view.read(cx).select_open())
                                || open
                                    .views
                                    .git_identity
                                    .as_ref()
                                    .is_some_and(|view| view.read(cx).select_open())
                        });
                        if !list_open {
                            this.close_project_settings(window, cx);
                        }
                    });
                })
                .on_close(move |_, window, cx| {
                    let _ =
                        weak_close.update(cx, |this, cx| this.close_project_settings(window, cx));
                })
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.key == "escape" {
                        let _ = weak_key
                            .update(cx, |this, cx| this.project_settings_escape(window, cx));
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                })
                .body(body)
                .render(window),
        )
    }

    /// The Appearance page: the project's name, logo, color and mascot, then its theme
    /// colors and background image. Every change is saved as it is made.
    fn appearance_section(&self, label: &str) -> AnyElement {
        let Some(open) = &self.project_settings else {
            return div().into_any_element();
        };
        let views = &open.views;
        div()
            .id("project-settings-appearance")
            .debug_selector(|| "project-settings-appearance".into())
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_8()
            .pt_6()
            .pb_8()
            .child(
                div()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child("Appearance"),
            )
            .child(heading("Project", Some(label)))
            .child(div().max_w(px(360.)).child(views.appearance.clone()))
            .child(heading(
                "Theme colors",
                Some("Used while this project is open."),
            ))
            .child(card().p_4().child(views.theme.clone()))
            .child(heading(
                "Background image",
                Some("Overrides the app background for this project."),
            ))
            .child(card().p_4().child(views.background.clone()))
            .into_any_element()
    }

    pub(super) fn chat_with_background(
        &mut self,
        id: i64,
        chat: Option<Entity<Conversation>>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let Some(chat) = chat else {
            return div().flex_1().min_h_0();
        };
        let (path, empty) = {
            let session = chat.read(cx);
            (session.summary.cwd.clone(), !session.summary.has_messages)
        };
        let mut appearance = self.appearance(&path);
        if appearance.background.is_none() {
            use monocode_core::project_appearance::{Background, Effect, Scope};
            let p = &self.workspace.preferences;
            appearance.background = p.chat_background.as_ref().map(|path| Background {
                path: path.clone(),
                effect: match p.chat_background_effect.as_str() {
                    "dither" => Effect::Dither,
                    "ascii" => Effect::Ascii,
                    "halftone" => Effect::Halftone,
                    "scanlines" => Effect::Scanlines,
                    "gradient-blur" => Effect::GradientBlur,
                    _ => Effect::None,
                },
                scope: if p.chat_background_scope == "empty" {
                    Scope::Empty
                } else {
                    Scope::All
                },
                empty_opacity: p.chat_background_empty.clamp(5, 65) as f32 / 100.,
                session_opacity: p.chat_background_session.clamp(5, 65) as f32 / 100.,
            });
        }
        let classic = self.workspace.boxy_layout();
        chat.update(cx, |session, cx| {
            session.set_project_appearance(appearance.clone(), cx);
            session.set_classic_layout(classic, cx);
        });
        let settings = appearance.background.filter(|b| b.opacity(empty) > 0.);
        if settings.is_none() {
            self.backgrounds.remove(&id);
        }
        let background = settings.map(|settings| {
            let clip = (!self.workspace.boxy_layout()).then(|| self.background_card.clone());
            let background = self
                .backgrounds
                .entry(id)
                .or_insert_with(|| cx.new(|_| ProjectBackground::default()))
                .clone();
            background.update(cx, |background, cx| {
                background.configure(Some(settings), empty, clip, cx)
            });
            background
        });
        if self.workspace.active == Some(id) {
            let previous = self.backdrop.replace((id, background.is_some()));
            if let (Some((previous, false)), Some(background)) = (previous, &background)
                && previous != id
            {
                background.update(cx, |background, cx| background.fade_in(cx));
            }
        }
        let linked = if self.workspace.active == Some(id) && !self.review_focused {
            self.linked_notice(id, cx)
        } else {
            None
        };
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .when_some(background, |d, background| {
                d.child(background.cached(StyleRefinement::default().absolute().size_full()))
            })
            .child(
                div()
                    .relative()
                    .size_full()
                    .child(chat.cached(StyleRefinement::default().size_full())),
            )
            .children(linked.map(|notice| {
                div()
                    .absolute()
                    .top(px(12.))
                    .right(px(12.))
                    .w(px(320.))
                    .max_w_full()
                    .child(notice)
            }))
    }
}

impl Shell {
    pub(super) fn project_notification_menu(&self, cwd: &str) -> MenuAction {
        let now = monocode_core::time::now_ms();
        let prefs = &self.workspace.preferences;
        let muted = prefs.known_notification_project_id(cwd).is_some_and(|id| {
            let preference = &prefs.project_notifications[id];
            preference.get("mutedUntil") == Some(&serde_json::Value::Null)
                || preference["mutedUntil"].as_u64().is_some_and(|at| at > now)
        });
        if muted {
            MenuAction::new("mute:resume", "Resume notifications").icon("bell")
        } else {
            MenuAction::new("notifications-mute", "Mute notifications")
                .icon("bell-off")
                .submenu(vec![
                    MenuAction::new("mute:1h", "For 1 hour"),
                    MenuAction::new("mute:4h", "For 4 hours"),
                    MenuAction::new("mute:8h", "For 8 hours"),
                    MenuAction::new("mute:forever", "Until resumed"),
                    MenuAction::new("mute:custom", "Custom…"),
                ])
        }
    }

    pub(super) fn run_project_notification_menu(
        &mut self,
        cwd: &str,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action == "mute:custom" {
            self.open_settings_id("general#project-notifications", window, cx);
            return;
        }
        if action == "mute:resume" {
            self.workspace.preferences.resume_notification_project(cwd);
        } else {
            let hours = match action {
                "mute:1h" => Some(1),
                "mute:4h" => Some(4),
                "mute:8h" => Some(8),
                "mute:forever" => None,
                _ => return,
            };
            let until = hours.map(|hours| monocode_core::time::now_ms() + hours * 3_600_000);
            self.workspace
                .preferences
                .mute_notification_project(cwd, until);
        }
        self.apply_preferences(cx);
        self.sync_settings(cx);
        self.persist(cx);
        cx.notify();
    }
}
