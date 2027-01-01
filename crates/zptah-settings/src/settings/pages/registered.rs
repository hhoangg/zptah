//! The pages registered from above (Monos with its Agent Dock card, Chief and Site adapters): `SettingsPages` holds their render
//! functions, and this file is the view of Settings they draw with. Both types forward to the
//! same helpers the pages of this crate use, so a registered page is laid out the same way.
use super::super::management::Target;
use super::super::widgets::note;
use super::super::{Section, SettingsEvent, SettingsView, SliderKind};
use crate::prefs::Preferences;
use crate::settings_pages::{
    MonoSetting, PageChangeBool, PageChangeText, PageClick, PageControl, PageHost, PageListener,
    SettingsPages,
};
use gpui::{AnyElement, AnyView, App, ClickEvent, Context, SharedString, Window};

/// What a page draws with while it renders.
struct Host<'a, 'b> {
    view: &'a mut SettingsView,
    cx: &'a mut Context<'b, SettingsView>,
}

/// What a page's handler may change when the user acts on a control.
struct Control<'a, 'b> {
    view: &'a mut SettingsView,
    cx: &'a mut Context<'b, SettingsView>,
}

impl SettingsView {
    /// The page of a section whose code lives above Settings. A section with no registered page
    /// is an app that forgot to register it: say so in the log, fail loudly in debug builds, and
    /// show a line instead of an empty page.
    pub(super) fn registered_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let section = self.section;
        match SettingsPages::render_for(cx, section) {
            Some(render) => render(&mut Host { view: self, cx }),
            None => {
                log::error!(
                    "the {} settings page was never registered with SettingsPages",
                    section.id()
                );
                debug_assert!(
                    false,
                    "the {} settings page was never registered with SettingsPages",
                    section.id()
                );
                vec![note("This page is not available here.")]
            }
        }
    }
}

impl PageHost for Host<'_, '_> {
    fn prefs(&self) -> &Preferences {
        &self.view.prefs
    }
    fn monos(&self) -> &[MonoSetting] {
        &self.view.ctx.monos
    }
    fn app(&self) -> &App {
        self.cx
    }
    fn flashing(&self, id: Option<&str>) -> bool {
        self.view.flashing(id)
    }
    fn reveal_probe(&self, id: &'static str) -> AnyElement {
        self.view.reveal_probe(id)
    }
    fn emoji_library(&self) -> Option<AnyView> {
        self.view.emoji_library.clone().map(AnyView::from)
    }
    fn chief(&self) -> Option<AnyView> {
        self.view.chief.clone()
    }
    fn ardia_profiles(&self) -> Option<AnyView> {
        self.view.ardia_profiles.clone()
    }
    fn site_adapters(&self) -> Option<AnyView> {
        self.view.site_adapters.clone()
    }
    fn trusted_sites(&self) -> Option<AnyView> {
        self.view.trusted_sites.clone()
    }
    fn group(
        &self,
        id: Option<&'static str>,
        first: bool,
        title: AnyElement,
        description: Option<SharedString>,
        action: Option<AnyElement>,
        children: Vec<AnyElement>,
    ) -> AnyElement {
        self.view
            .group(id, first, title, description, action, children)
    }
    fn row(
        &self,
        id: Option<&'static str>,
        first: bool,
        label: AnyElement,
        description: Option<SharedString>,
        controls: Vec<AnyElement>,
    ) -> AnyElement {
        self.view.row(id, first, label, description, controls)
    }
    fn toggle(
        &mut self,
        id: &'static str,
        label: SharedString,
        on: bool,
        disabled: bool,
        change: PageChangeBool,
    ) -> AnyElement {
        self.view
            .toggle(id, label, on, disabled, self.cx, move |view, on, cx| {
                change(&mut Control { view, cx }, on)
            })
    }
    fn select(
        &mut self,
        id: &'static str,
        label: &'static str,
        value: &str,
        options: Vec<(String, SharedString, Option<AnyElement>)>,
        width: Option<f32>,
        change: PageChangeText,
    ) -> AnyElement {
        self.view.select(
            id,
            label,
            value,
            options,
            width,
            self.cx,
            move |view, value, cx| change(&mut Control { view, cx }, value),
        )
    }
    fn dock_size_slider(&mut self, display: String, disabled: bool) -> AnyElement {
        self.view
            .slider(SliderKind::DockSize, display, disabled, self.cx)
    }
    fn click(&mut self, handler: PageClick) -> PageListener {
        Box::new(self.cx.listener(move |view, _: &ClickEvent, window, cx| {
            handler(&mut Control { view, cx }, window)
        }))
    }
}

impl PageControl for Control<'_, '_> {
    fn update(&mut self, change: &dyn Fn(&mut Preferences)) {
        self.view.update(self.cx, |prefs| change(prefs));
    }
    fn mono_sidebar(&mut self, id: String, show: bool, folders: bool) {
        self.cx.emit(SettingsEvent::MonoSidebar(id, show, folders));
    }
    fn reset_dock_position(&mut self) {
        self.cx.emit(SettingsEvent::ResetDockPosition);
    }
    fn reset_mono(&mut self, mono: MonoSetting, window: &mut Window) {
        self.view
            .open_management(Target::ResetMono(mono), window, self.cx);
    }
    fn open_section(&mut self, section: Section) {
        self.view.select_section(section, self.cx);
        self.cx.emit(SettingsEvent::Section(section));
    }
    fn show_row(&mut self, row: &'static str) {
        self.view.show_row(row, self.cx);
    }
}
