use crate::settings::{Section, SettingsEvent, SettingsView, widgets::secondary_button};
use gpui::{AnyElement, Context, div, prelude::*, px};

use crate::theme::*;

impl SettingsView {
    pub(super) fn agent_dock_page(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let on = self.prefs.dock.agent_dock;
        let link = secondary_button("agent-dock-open-monos", "Open Monos", false, false)
            .debug_selector(|| "settings-agent-dock-monos".into())
            .on_click(cx.listener(|this, _, _, cx| {
                this.select_section(Section::Monos, cx);
                cx.emit(SettingsEvent::Section(Section::Monos));
            }));
        vec![
            self.row(
                Some("agent-dock"),
                true,
                "Show Agent Dock",
                Some(
                    "Keep one seat for each Mono at the edge of the screen. The tray menu has the same switch."
                        .into(),
                ),
                vec![self.toggle(
                    "agent-dock",
                    "Show Agent Dock",
                    on,
                    false,
                    cx,
                    |this, on, cx| this.update(cx, |p| p.dock.agent_dock = on),
                )],
            ),
            div()
                .px_4()
                .py(px(14.))
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(content(0.45))
                .child("Seats follow the Mono list in the sidebar.")
                .child(link)
                .into_any_element(),
        ]
    }
}
