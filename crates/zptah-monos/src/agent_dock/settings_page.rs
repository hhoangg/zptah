use crate::agent_dock::placement::Edge;
use crate::agent_dock::settings as dock;
use crate::prefs::secondary_button;
use crate::settings_pages::PageHost;
use gpui::{AnyElement, SharedString, div, prelude::*, px};
use std::rc::Rc;

/// Whether the card is drawn: only where the dock window layer exists. Tests draw it everywhere,
/// so Linux can see it.
pub(crate) fn shown() -> bool {
    crate::prefs::dock::window_layer_supported() || cfg!(any(test, feature = "test-support"))
}

/// The Agent Dock card of Settings > Monos: whether the dock shows, where, how large, and the
/// seats link. The rows keep their ids; the first one, `agent-dock`, is where the old page's
/// link lands.
pub(crate) fn agent_dock_card(host: &mut dyn PageHost) -> AnyElement {
    let prefs = host.prefs().dock.clone();
    let on = prefs.agent_dock;
    let (_, displays) = crate::agent_dock::display_infos(host.app());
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
        .child("Reset position")
        // Centered on the title's line, like the toggle (26 px tall, the line is 19.5).
        .mt(px(-3.))
        .debug_selector(|| "settings-agent-dock-reset".into())
        .on_click(host.click(Rc::new(|ctl, _| ctl.reset_dock_position())));
    let link = secondary_button("agent-dock-open-monos", "Go to Your monos", false, false)
        .child("Go to Your monos")
        .mt(px(-3.))
        .debug_selector(|| "settings-agent-dock-monos".into())
        .on_click(host.click(Rc::new(|ctl, _| ctl.show_row("mono-list"))));
    let show = host.toggle(
        "agent-dock",
        "Show Agent Dock".into(),
        on,
        false,
        Rc::new(|ctl, on| ctl.update(&|p| p.dock.agent_dock = on)),
    );
    let display = host.select(
        "agent-dock-display",
        "Display",
        &dock::display_value(&prefs.agent_dock_display, &displays_for_value),
        display_options,
        Some(192.),
        Rc::new(move |ctl, value| {
            if let Some(choice) = dock::display_from_value(&value, &displays_for_change) {
                ctl.update(&|p| p.dock.agent_dock_display = choice.clone());
            }
        }),
    );
    let edge = host.select(
        "agent-dock-edge",
        "Edge",
        match prefs.agent_dock_edge {
            Edge::Left => "left",
            Edge::Right => "right",
        },
        edge_options,
        Some(192.),
        Rc::new(|ctl, value| {
            let edge = match value.as_str() {
                "left" => Edge::Left,
                "right" => Edge::Right,
                _ => return,
            };
            ctl.update(&|p| p.dock.agent_dock_edge = edge);
        }),
    );
    let size = host.dock_size_slider(format!("{}%", prefs.agent_dock_size), false);
    let autohide = host.toggle(
        "agent-dock-autohide",
        "Auto-hide".into(),
        prefs.agent_dock_autohide,
        false,
        Rc::new(|ctl, on| ctl.update(&|p| p.dock.agent_dock_autohide = on)),
    );
    let rows = vec![
        host.row(
            Some("agent-dock"),
            true,
            "Show Agent Dock".into_any_element(),
            Some(
                "Keep one seat for each Mono at the edge of the screen. The tray menu has the same switch."
                    .into(),
            ),
            vec![show],
        ),
        host.row(
            Some("agent-dock-display"),
            false,
            "Display".into_any_element(),
            Some("Which screen carries the dock.".into()),
            vec![display],
        ),
        host.row(
            Some("agent-dock-edge"),
            false,
            "Edge".into_any_element(),
            Some("Which side of the screen the dock sits on.".into()),
            vec![edge],
        ),
        host.row(
            Some("agent-dock-size"),
            false,
            "Size".into_any_element(),
            Some("How large the seats are, from 70% to 140%.".into()),
            vec![size],
        ),
        host.row(
            Some("agent-dock-autohide"),
            false,
            "Auto-hide".into_any_element(),
            Some(
                "Tuck the dock against the edge while the pointer is away. Point at the edge to bring it back."
                    .into(),
            ),
            vec![autohide],
        ),
        host.row(
            Some("agent-dock-reset"),
            false,
            "Reset position".into_any_element(),
            Some(
                "Move the dock back to the middle of the edge on the display it is on.".into(),
            ),
            vec![reset.into_any_element()],
        ),
        host.row(
            Some("agent-dock-monos"),
            false,
            "Seats".into_any_element(),
            Some("Seats follow the Mono list in the sidebar.".into()),
            vec![link.into_any_element()],
        ),
    ];
    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .child("Agent Dock")
        .child(crate::beta_badge::beta_badge("settings-agent-dock"));
    host.group(
        None,
        false,
        title.into_any_element(),
        Some(
            "An always-visible dock at the screen edge with one seat for each of your Monos."
                .into(),
        ),
        None,
        rows,
    )
}
