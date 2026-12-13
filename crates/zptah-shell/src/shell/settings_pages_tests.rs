//! Settings pages that zptah-monos draws (Monos, Agent Dock), laid out inside the real Settings
//! view. They moved here from `zptah-settings`, which no longer links zptah-monos, so this is the
//! lowest crate that sees both.
use crate::settings::{MonoSetting, Preferences, Section, SettingsContext, SettingsView};
use gpui::{
    AppContext, Bounds, TestAppContext, VisualTestContext, WindowBounds, WindowHandle,
    WindowOptions, point, px, size,
};

fn window(
    section: Section,
    monos: Vec<MonoSetting>,
    cx: &mut TestAppContext,
) -> WindowHandle<SettingsView> {
    cx.update(crate::monos::settings_pages::register);
    let window = cx.update(|cx| {
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1200.), px(800.)),
                ))),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| {
                    let mut view = SettingsView::new(
                        section,
                        Preferences::default(),
                        SettingsContext {
                            monos,
                            ..SettingsContext::default()
                        },
                        cx,
                    );
                    view.stop_discovery_for_test();
                    view
                })
            },
        )
        .unwrap()
    });
    cx.refresh().unwrap();
    cx.run_until_parked();
    window
}

#[gpui::test]
fn mono_mascot_is_beside_name_and_sidebar_switch_stays_visible(cx: &mut TestAppContext) {
    let monos = vec![MonoSetting {
        id: "layout-mono".into(),
        name: "Big Boss".into(),
        mascot: "ghost".into(),
        color: 0xee99bb,
        projects: vec!["monocode".into(), "mono-web".into()],
        show: false,
        folders: false,
    }];
    let window = window(Section::Monos, monos, cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    let mascot = visual.debug_bounds("settings-mono-mascot").unwrap();
    let switch = visual
        .debug_bounds("settings-toggle-mono-sidebar-show")
        .unwrap();
    let reset = visual.debug_bounds("settings-mono-reset").unwrap();
    assert_eq!(mascot.size, size(px(16.), px(16.)));
    assert_eq!(switch.size, size(px(36.), px(20.)));
    let name = visual.debug_bounds("settings-mono-name").unwrap();
    assert!(mascot.right() < name.left());
    assert!(mascot.left() < px(200.));
    assert!(switch.left() > px(800.));
    assert!(switch.right() <= reset.left());
    assert!(reset.right() <= px(1200.));
    assert!((mascot.top() - switch.top()).abs() < px(4.));
    assert!(
        visual
            .debug_bounds("settings-toggle-mono-sidebar-folders")
            .is_none()
    );
    visual.simulate_click(reset.center(), Default::default());
    visual.run_until_parked();
    assert!(visual.debug_bounds("settings-management-dialog").is_some());
    window
        .update(visual, |view, window, cx| {
            view.close_management_for_test(window, cx);
            cx.notify();
        })
        .unwrap();
    visual.simulate_resize(size(px(700.), px(800.)));
    visual.run_until_parked();
    let switch = visual
        .debug_bounds("settings-toggle-mono-sidebar-show")
        .unwrap();
    assert_eq!(switch.size, size(px(36.), px(20.)));
    assert!(switch.right() <= px(700.));
}

#[gpui::test]
fn agent_dock_buttons_have_labels_titled_rows_and_line_up_with_the_toggle(cx: &mut TestAppContext) {
    let window = window(Section::Monos, Vec::new(), cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    let bounds = |visual: &mut VisualTestContext, id: &'static str| {
        visual
            .debug_bounds(id)
            .unwrap_or_else(|| panic!("{id} is drawn"))
    };
    let reset = bounds(visual, "settings-agent-dock-reset");
    let monos = bounds(visual, "settings-agent-dock-monos");
    // A button with no text child is only its padding and border (about 22 px).
    for (name, button, text_min) in [("reset", reset, 70.), ("monos", monos, 60.)] {
        assert!(
            button.size.width.as_f32() > text_min,
            "{name} shows its label: {:?}",
            button.size
        );
        assert!(
            button.size.height.as_f32() >= 24.,
            "{name} is a full-size button: {:?}",
            button.size
        );
    }
    // The last row is a titled row like the others, with its own rule on top.
    let row = bounds(visual, "settings-row-agent-dock-monos");
    assert!(row.contains(&monos.center()));
    let title_row = bounds(visual, "settings-row-agent-dock-reset");
    assert_eq!(row.size.height, title_row.size.height);
    // The controls sit on the title line, the way the toggle does.
    let toggle = bounds(visual, "settings-toggle-agent-dock-autohide");
    let autohide = bounds(visual, "settings-row-agent-dock-autohide");
    let offset = |inner: Bounds<gpui::Pixels>, outer: Bounds<gpui::Pixels>| {
        (inner.center().y - outer.origin.y).as_f32()
    };
    let expected = offset(toggle, autohide);
    for (name, button, outer) in [("reset", reset, title_row), ("monos", monos, row)] {
        assert!(
            (offset(button, outer) - expected).abs() < 1.5,
            "{name}: {} vs the toggle's {expected}",
            offset(button, outer)
        );
    }
}

#[gpui::test]
fn the_dock_seats_button_scrolls_to_the_monos_list(cx: &mut TestAppContext) {
    let window = window(Section::Monos, Vec::new(), cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    // The Agent Dock card closes the page: a tall window shows it without scrolling.
    visual.simulate_resize(size(px(1200.), px(4000.)));
    visual.run_until_parked();
    assert_eq!(
        window
            .update(visual, |view, _, _| view.revealed_row().map(str::to_owned))
            .unwrap(),
        None
    );
    let button = visual.debug_bounds("settings-agent-dock-monos").unwrap();
    visual.simulate_click(button.center(), Default::default());
    visual.run_until_parked();
    assert_eq!(
        window
            .update(visual, |view, _, _| view.revealed_row().map(str::to_owned))
            .unwrap(),
        Some("mono-list".to_owned())
    );
}

#[gpui::test]
fn settings_monos_offers_the_chat_type_for_new_monos_with_single_by_default(
    cx: &mut TestAppContext,
) {
    use monocode_core::mono::ChatType;
    let window = window(Section::Monos, Vec::new(), cx);
    let visual = &mut VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    assert!(
        visual
            .debug_bounds("settings-row-mono-new-chat-type")
            .is_some()
    );
    let chat_type = |visual: &mut VisualTestContext| {
        window
            .update(visual, |view, _, _| view.preferences().mono_new_chat_type)
            .unwrap()
    };
    assert_eq!(chat_type(visual), ChatType::Single);
    let trigger = visual
        .debug_bounds("settings-select-mono-new-chat-type")
        .unwrap();
    visual.simulate_click(trigger.center(), Default::default());
    visual.run_until_parked();
    let threads = visual
        .debug_bounds("settings-option-mono-new-chat-type-1")
        .unwrap();
    visual.simulate_click(threads.center(), Default::default());
    visual.run_until_parked();
    assert_eq!(chat_type(visual), ChatType::Threads);
}
