//! The Project filter of the sidebar Monos list: every Mono shows under All, and the filter
//! narrows the list to the Monos that work on one project.
use super::*;
use crate::popover::{MenuAction, MenuItem, MenuStyle};

const SETTING: &str = "monos-project-filter";

/// The saved filter: None is All.
pub(super) fn load(store: &Database) -> Option<String> {
    locked(store)
        .ok()
        .and_then(|s| s.setting(SETTING).ok().flatten())
        .and_then(|text| serde_json::from_str::<Option<String>>(&text).ok())
        .flatten()
}

impl Monos {
    /// Whether a Mono passes the Project filter. Under All every Mono does; under a project the
    /// Monos that work on it do, plus the ones without a project, so a Mono made without one
    /// can still be found and given a project.
    pub(super) fn passes_project_filter(&self, mono: &Mono) -> bool {
        self.project_filter
            .as_ref()
            .is_none_or(|project| mono.listed_under(project))
    }

    pub fn project_filter(&self) -> Option<&str> {
        self.project_filter.as_deref()
    }

    /// Picks the project the Monos list is narrowed to (None is All) and saves the choice.
    pub fn set_project_filter(&mut self, project: Option<String>, cx: &mut Context<Self>) {
        let project = project.filter(|p| !p.is_empty());
        if self.project_filter == project {
            return;
        }
        self.project_filter = project;
        let store = self.store.clone();
        let text = serde_json::to_string(&self.project_filter).unwrap_or_default();
        let saves = self.project_filter_saves.clone();
        let mine = saves.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        cx.background_executor()
            .spawn(async move {
                // The store lock orders the writes; a save a newer pick overtook is dropped.
                let _ = locked(&store).and_then(|db| {
                    if saves.load(std::sync::atomic::Ordering::SeqCst) == mine {
                        db.save_setting(SETTING, &text)
                    } else {
                        Ok(())
                    }
                });
            })
            .detach();
        cx.notify();
    }

    fn project_filter_items(&self) -> Vec<MenuItem> {
        let key = |p: &str| monocode_core::files::path_key(p);
        let mut items = vec![
            MenuItem::Header("Project".into()),
            MenuAction::new("project:", "All")
                .checked(self.project_filter.is_none())
                .keep_open()
                .into(),
        ];
        let mut choices = self.project_choices.clone();
        // A project picked earlier stays offered, so it can be switched off.
        if let Some(path) = &self.project_filter
            && !choices.iter().any(|(p, _)| key(p) == key(path))
        {
            choices.push((path.clone(), monocode_core::search::project_name(path)));
        }
        for (path, label) in choices {
            items.push(
                MenuAction::new(format!("project:{path}"), label)
                    .checked(
                        self.project_filter
                            .as_deref()
                            .is_some_and(|p| key(p) == key(&path)),
                    )
                    .keep_open()
                    .into(),
            );
        }
        items
    }

    pub(super) fn toggle_project_filter_menu(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project_filter_menu.take().is_some() {
            cx.notify();
            return;
        }
        let items = self.project_filter_items();
        let menu = cx.new(|cx| {
            Menu::new("Filter Monos", items, window, cx)
                .width(228.)
                .style(MenuStyle::Filter)
        });
        let events = cx.subscribe(&menu, |this, menu, event: &MenuEvent, cx| match event {
            MenuEvent::Picked(id, _) => {
                if let Some(project) = id.strip_prefix("project:") {
                    this.set_project_filter((!project.is_empty()).then(|| project.to_owned()), cx);
                    let items = this.project_filter_items();
                    menu.update(cx, |menu, cx| menu.replace_items(items, cx));
                }
            }
            _ => {
                this.project_filter_menu = None;
                cx.notify();
            }
        });
        self.project_filter_menu = Some((menu, events));
        cx.notify();
    }

    pub(super) fn project_filter_surface(&self, cx: &App) -> Option<AnyElement> {
        self.project_filter_menu.as_ref().map(|(menu, _)| {
            menu_popover(menu, Anchor::Slot(self.project_filter_anchor.clone()), cx)
                .align(crate::popover::Align::Start)
                .into_any_element()
        })
    }

    /// The filter button next to "+": lit while a project is chosen or its menu is open.
    pub(super) fn project_filter_button(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let active = self.project_filter.is_some() || self.project_filter_menu.is_some();
        icon_button("filter-monos", "Filter Monos", "filter")
            .debug_selector(|| "sidebar-mono-filter-button".into())
            .size(px(20.))
            .when(active, |d| d.bg(content(0.1)))
            .relative()
            .child(self.project_filter_anchor.probe())
            .on_click(cx.listener(|this, _, w, cx| this.toggle_project_filter_menu(w, cx)))
    }
}
