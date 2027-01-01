//! The registry of Settings pages that live above Settings, and the narrow surface they draw on.
//!
//! `zptah-settings` owns the Settings window, its rail, its search and its row, toggle, select
//! and slider building blocks. The Monos and Chief pages (and the Agent Dock card of Monos) belong to `zptah-monos`,
//! which sits beside Settings, not below it. Each of those pages registers a [`SettingsPage`]
//! with the [`SettingsPages`] global at startup; Settings looks the page up by [`Section`] and
//! calls its render function with a [`PageHost`], the part of the Settings view a page may use.
//! Titles, the rail order and the search index stay with Settings (`Section::label`, `GROUPS`,
//! `INDEX`), and so does where a card is shown (the Agent Dock card only where the window layer
//! exists, see `prefs::dock::window_layer_supported`).
use crate::prefs::{Preferences, Section};
use crate::theme::*;
use gpui::{
    AnyElement, AnyView, App, ClickEvent, Div, ElementId, Global, Role, SharedString, Stateful,
    Window, div, prelude::*, px,
};
use std::rc::Rc;

/// The id of the emoji library section of the Monos page: the target of "Manage emoji library...".
pub const EMOJI_LIBRARY: &str = "emoji-library";

/// One Mono as the Monos page lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct MonoSetting {
    pub id: String,
    pub name: String,
    pub mascot: String,
    pub color: u32,
    pub projects: Vec<String>,
    pub show: bool,
    pub folders: bool,
}

/// A handler that changes the Settings view. It runs when the user acts on a control.
pub type PageChangeBool = Rc<dyn Fn(&mut dyn PageControl, bool)>;
pub type PageChangeText = Rc<dyn Fn(&mut dyn PageControl, String)>;
pub type PageClick = Rc<dyn Fn(&mut dyn PageControl, &mut Window)>;
/// A click listener for `on_click`.
pub type PageListener = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// What a page handler may do to the Settings view.
pub trait PageControl {
    /// Change preferences and tell the shell to keep them.
    fn update(&mut self, change: &dyn Fn(&mut Preferences));
    /// A Mono's "show sessions in the sidebar" switch changed.
    fn mono_sidebar(&mut self, id: String, show: bool, folders: bool);
    /// "Reset position" on the Agent Dock card.
    fn reset_dock_position(&mut self);
    /// Open the confirmation that resets a Mono to its defaults.
    fn reset_mono(&mut self, mono: MonoSetting, window: &mut Window);
    /// Switch to another page, as a click in the rail does.
    fn open_section(&mut self, section: Section);
    /// Scroll to a row of the page that is open and flash it.
    fn show_row(&mut self, row: &'static str);
}

/// The part of the Settings view a registered page draws with. Every method is what Settings'
/// own pages use, so a registered page looks exactly like one Settings draws itself.
pub trait PageHost {
    fn prefs(&self) -> &Preferences;
    /// The Monos the Monos page lists.
    fn monos(&self) -> &[MonoSetting];
    fn app(&self) -> &App;
    /// Whether search just landed on this row or group (it flashes).
    fn flashing(&self, id: Option<&str>) -> bool;
    /// Where search lands: each target reports its place in the page.
    fn reveal_probe(&self, id: &'static str) -> AnyElement;
    /// The shared emoji library view, once the app installed the library.
    fn emoji_library(&self) -> Option<AnyView>;
    /// The Chief's own page view, once the app installed it.
    fn chief(&self) -> Option<AnyView>;
    /// The Ardia profiles page view, once the app installed it.
    fn ardia_profiles(&self) -> Option<AnyView>;
    /// The Site adapters page view, once the app installed it.
    fn site_adapters(&self) -> Option<AnyView>;
    /// The Trusted sites page view, once the app installed it.
    fn trusted_sites(&self) -> Option<AnyView>;
    fn group(
        &self,
        id: Option<&'static str>,
        first: bool,
        title: AnyElement,
        description: Option<SharedString>,
        action: Option<AnyElement>,
        children: Vec<AnyElement>,
    ) -> AnyElement;
    fn row(
        &self,
        id: Option<&'static str>,
        first: bool,
        label: AnyElement,
        description: Option<SharedString>,
        controls: Vec<AnyElement>,
    ) -> AnyElement;
    fn toggle(
        &mut self,
        id: &'static str,
        label: SharedString,
        on: bool,
        disabled: bool,
        change: PageChangeBool,
    ) -> AnyElement;
    #[allow(clippy::too_many_arguments)]
    fn select(
        &mut self,
        id: &'static str,
        label: &'static str,
        value: &str,
        options: Vec<(String, SharedString, Option<AnyElement>)>,
        width: Option<f32>,
        change: PageChangeText,
    ) -> AnyElement;
    /// The Agent Dock size slider, showing `display` beside the track.
    fn dock_size_slider(&mut self, display: String, disabled: bool) -> AnyElement;
    /// A click handler that can change the Settings view.
    fn click(&mut self, handler: PageClick) -> PageListener;
}

/// Draws one page: the rows and groups that go below the page header.
pub type PageRender = fn(&mut dyn PageHost) -> Vec<AnyElement>;

#[derive(Clone, Copy)]
pub struct SettingsPage {
    pub section: Section,
    pub render: PageRender,
}

/// The pages registered from above. Install them before Settings can open.
#[derive(Default)]
pub struct SettingsPages(Vec<SettingsPage>);

impl Global for SettingsPages {}

impl SettingsPages {
    /// Registers a page; a page registered again for the same section replaces the earlier one.
    pub fn register(cx: &mut App, page: SettingsPage) {
        let pages = cx.default_global::<SettingsPages>();
        match pages.0.iter_mut().find(|p| p.section == page.section) {
            Some(slot) => *slot = page,
            None => pages.0.push(page),
        }
    }

    /// The render function registered for `section`, if any.
    pub fn render_for(cx: &App, section: Section) -> Option<PageRender> {
        cx.try_global::<SettingsPages>()?
            .0
            .iter()
            .find(|p| p.section == section)
            .map(|p| p.render)
    }
}

/// A muted line inside a group card: an empty state or a hint.
pub fn note(text: impl Into<SharedString>) -> AnyElement {
    div()
        .px_4()
        .py(px(14.))
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(content(0.45))
        .child(text.into())
        .into_any_element()
}

/// Borderless, square icon actions used by SkillsPage and MonoRow.
pub fn icon_action(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    path: &'static str,
    side: f32,
    icon_side: f32,
    alpha: f32,
    disabled: bool,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.into())
        .group("settings-icon-action")
        .when(!disabled, |d| d.tab_index(0))
        .size(px(side))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if side == 20. { 4. } else { 6. }))
        .text_color(content(alpha))
        .when(disabled, |d| d.opacity(0.4))
        .when(!disabled, |d| {
            d.cursor_pointer()
                .hover(|s| s.bg(content(0.1)).text_color(content(1.)))
        })
        .child(
            icon(path, icon_side)
                .text_color(content(alpha))
                .when(!disabled, |i| {
                    i.group_hover("settings-icon-action", |s| s.text_color(content(1.)))
                }),
        )
}
