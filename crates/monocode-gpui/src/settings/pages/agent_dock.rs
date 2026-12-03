use crate::agent_dock::displays::DisplayId;
use crate::agent_dock::placement::Edge;
use crate::agent_dock::settings as dock;
use crate::settings::{
    Section, SettingsEvent, SettingsView, SliderKind, widgets::secondary_button,
};
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*, px};

use crate::theme::*;

impl SettingsView {
    pub(super) fn agent_dock_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let prefs = self.prefs.dock.clone();
        let on = prefs.agent_dock;
        let (ids, displays) = crate::agent_dock::display_infos(cx);
        // The display of this window is the main one while Settings is open.
        let main: Option<DisplayId> = window
            .display(cx)
            .and_then(|d| ids.iter().position(|id| *id == d.id()))
            .map(|i| i as DisplayId);
        let display_options: Vec<(String, SharedString, Option<AnyElement>)> =
            dock::display_options(&prefs.agent_dock_display, &displays)
                .into_iter()
                .map(|(value, label)| (value, SharedString::from(label), None))
                .collect();
        let edge_options: Vec<(String, SharedString, Option<AnyElement>)> = vec![
            ("left".into(), "Left".into(), None),
            ("right".into(), "Right".into(), None),
        ];
        let displays_for_value = displays.clone();
        let displays_for_change = displays.clone();
        let reset = secondary_button("agent-dock-reset", "Reset position", false, false)
            .debug_selector(|| "settings-agent-dock-reset".into())
            .on_click(cx.listener(move |this, _, _, cx| {
                this.update(cx, |p| p.dock.reset_current_position(&displays, main));
            }));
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
            self.row(
                Some("agent-dock-display"),
                false,
                "Display",
                Some("Which screen carries the dock.".into()),
                vec![self.select(
                    "agent-dock-display",
                    "Display",
                    &dock::display_value(&prefs.agent_dock_display, &displays_for_value),
                    display_options,
                    Some(192.),
                    cx,
                    move |this, value, cx| {
                        if let Some(choice) = dock::display_from_value(&value, &displays_for_change)
                        {
                            this.update(cx, |p| p.dock.agent_dock_display = choice);
                        }
                    },
                )],
            ),
            self.row(
                Some("agent-dock-edge"),
                false,
                "Edge",
                Some("Which side of the screen the dock sits on.".into()),
                vec![self.select(
                    "agent-dock-edge",
                    "Edge",
                    match prefs.agent_dock_edge {
                        Edge::Left => "left",
                        Edge::Right => "right",
                    },
                    edge_options,
                    Some(192.),
                    cx,
                    |this, value, cx| {
                        let edge = match value.as_str() {
                            "left" => Edge::Left,
                            "right" => Edge::Right,
                            _ => return,
                        };
                        this.update(cx, |p| p.dock.agent_dock_edge = edge);
                    },
                )],
            ),
            self.row(
                Some("agent-dock-size"),
                false,
                "Size",
                Some("How large the seats are, from 70% to 140%.".into()),
                vec![self.slider(
                    SliderKind::DockSize,
                    format!("{}%", prefs.agent_dock_size),
                    false,
                    cx,
                )],
            ),
            self.row(
                Some("agent-dock-reset"),
                false,
                "Reset position",
                Some(
                    "Move the dock back to the middle of the edge on the display it is on."
                        .into(),
                ),
                vec![reset.into_any_element()],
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
