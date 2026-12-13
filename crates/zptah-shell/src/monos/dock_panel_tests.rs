//! The panel that opens from a dock seat (spec 8): the one `dock_panel`
//! window, the Esc that closes it, and the open and close animation driven by
//! explicit steps. No sleeps: nothing here waits for a clock.
use super::floating::tests::{float_on, new_mono};
use super::tests::{Setup, setup};
use super::*;
use crate::agent_dock::AgentDock;
use crate::agent_dock::ghost::Direction;
use crate::agent_dock::model::SeatId;
use crate::agent_dock::placement::{Edge, Rect};
use gpui::TestAppContext;

fn dock_at(y: f32) -> Placement {
    Placement::Dock(DockPlacement {
        display: None,
        panel: Rect::new(560., y, 384., 560.),
        start_hidden: true,
    })
}

fn open_at(
    manager: &Entity<Monos>,
    id: &str,
    placement: Placement,
    cx: &mut TestAppContext,
) -> DockOpen {
    let opened = manager.update(cx, |m, cx| m.open_floating_at(id.to_owned(), placement, cx));
    cx.run_until_parked();
    opened
}

/// The panels that still have a window: tests close a hidden panel by removing its window,
/// where the app only orders it out.
fn panel_count(manager: &Entity<Monos>, cx: &mut TestAppContext) -> usize {
    manager.read_with(cx, |m, cx| {
        m.floating
            .iter()
            .filter(|w| {
                w.downcast::<super::floating::Floating>()
                    .is_some_and(|w| w.read(cx).is_ok())
            })
            .count()
    })
}

/// Hides the dock panel the way the app does, keeping its window alive.
fn soft_hide(manager: &Entity<Monos>, cx: &mut TestAppContext) {
    let panel = manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    panel.update(cx, |view, _, _| view.hide_for_test()).unwrap();
    cx.run_until_parked();
}

fn shown(manager: &Entity<Monos>, cx: &mut TestAppContext) -> Option<String> {
    manager.read_with(cx, |m, cx| m.dock_panel_shown(cx))
}

/// The dock controller, started the way the preference starts it, placed by hand.
fn placed_dock(s: &Setup, cx: &mut TestAppContext) -> Entity<AgentDock> {
    let dock = s.manager.update(cx, |m, cx| {
        let mut prefs = m.prefs.clone();
        prefs.dock.agent_dock = true;
        m.set_preferences(prefs, cx);
        m.dock.clone().expect("the preference started the dock")
    });
    cx.run_until_parked();
    dock.update(cx, |dock, _| {
        dock.set_geometry_for_test(
            Rect::new(1396., 300., 44., 96.),
            Rect::new(0., 0., 1440., 900.),
            Edge::Right,
        )
    });
    dock
}

fn click(dock: &Entity<AgentDock>, id: &str, cx: &mut TestAppContext) {
    dock.update(cx, |d, cx| {
        d.act(
            crate::agent_dock::view::DockAction::OpenPanel(SeatId::Mono(id.into())),
            cx,
        )
    });
    cx.run_until_parked();
}

/// A dock window view wired to `dock` the way the app wires it: the action is
/// handled after the mouse event is over. In GPUI the seat's click (a child)
/// runs before the column's button-up that sends `DragEnd`.
fn wired_view(
    dock: &Entity<AgentDock>,
    id: &str,
    cx: &mut TestAppContext,
) -> (
    Entity<crate::agent_dock::view::DockView>,
    gpui::VisualTestContext,
) {
    use crate::agent_dock::model::{SeatInput, build_presentation};
    use crate::agent_dock::status::SeatFlags;
    use crate::agent_dock::view::{ActionSink, DockView};
    cx.update(|cx| cx.set_reduce_motion(true));
    let input = SeatInput {
        id: SeatId::Mono(id.into()),
        name: "a".into(),
        mascot: "cat".into(),
        color: "#6f84a3".into(),
        flags: SeatFlags::default(),
        hidden: false,
        open: false,
    };
    let presentation = build_presentation(true, &[input], None);
    let controller = dock.downgrade();
    let sink: ActionSink = std::rc::Rc::new(move |action, cx| {
        let controller = controller.clone();
        cx.defer(move |cx| {
            let _ = controller.update(cx, |dock, cx| dock.act(action, cx));
        });
    });
    let (view, vcx) = cx.add_window_view(|_, _| DockView::new(sink, presentation, 1.));
    let vcx = vcx.clone();
    (view, vcx)
}

#[gpui::test]
fn the_click_that_ends_a_drag_is_swallowed_once_and_the_next_one_opens_the_panel(
    cx: &mut TestAppContext,
) {
    use gpui::{MouseButton, point, px};
    let s = setup(cx);
    let dock = placed_dock(&s, cx);
    let (_view, mut vcx) = wired_view(&dock, &s.id, cx);
    let selector: &'static str = Box::leak(format!("dock-seat-{}", s.id).into_boxed_str());
    let start = vcx.debug_bounds(selector).unwrap().center();
    let moved = point(start.x, start.y + px(8.));
    vcx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    vcx.run_until_parked();
    vcx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
    vcx.run_until_parked();
    vcx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
    vcx.run_until_parked();
    assert_eq!(
        shown(&s.manager, cx),
        None,
        "the click ending a drag is swallowed"
    );
    // The next click is a real one. No press comes before it here (as with a
    // keyboard activation), so only the swallow bookkeeping can decide.
    click(&dock, &s.id, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
}

#[gpui::test]
fn a_swallow_after_the_button_up_also_covers_only_one_click(cx: &mut TestAppContext) {
    use crate::agent_dock::view::DockAction;
    let s = setup(cx);
    let dock = placed_dock(&s, cx);
    let act = |action: DockAction, cx: &mut TestAppContext| {
        dock.update(cx, |d, cx| d.act(action, cx));
        cx.run_until_parked();
    };
    // The other order: the button-up is handled before the click.
    act(DockAction::DragPress { pointer_y: 20. }, cx);
    act(DockAction::DragMove { pointer_y: 60. }, cx);
    act(DockAction::DragEnd, cx);
    click(&dock, &s.id, cx);
    assert_eq!(shown(&s.manager, cx), None, "swallowed");
    click(&dock, &s.id, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
}

/// Steps the animation until it reports done; the number of steps it took.
fn run_to_end(dock: &Entity<AgentDock>, cx: &mut TestAppContext) -> usize {
    for n in 1..=600 {
        let frame = dock.update(cx, |d, cx| d.advance_for_test(1. / 60., cx));
        cx.run_until_parked();
        if frame.is_none_or(|f| f.done) {
            return n;
        }
    }
    panic!("the animation never ended");
}

#[gpui::test]
fn every_seat_uses_the_one_dock_panel_window(cx: &mut TestAppContext) {
    let s = setup(cx);
    let other = new_mono(cx, &s.manager);
    cx.run_until_parked();
    assert_eq!(
        open_at(&s.manager, &s.id, dock_at(200.), cx),
        DockOpen::Placed
    );
    let first = s
        .manager
        .read_with(cx, |m, _| m.dock_panel)
        .expect("the dock panel");
    assert_eq!(panel_count(&s.manager, cx), 1);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    // Seat B: the same window switches, there is never a second dock panel.
    assert_eq!(
        open_at(&s.manager, &other, dock_at(300.), cx),
        DockOpen::Placed
    );
    let second = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    assert_eq!(first.window_id(), second.window_id());
    assert_eq!(panel_count(&s.manager, cx), 1);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(other.as_str()));
}

#[gpui::test]
fn closing_hides_the_dock_panel_and_keeps_its_handle_for_reuse(cx: &mut TestAppContext) {
    let s = setup(cx);
    open_at(&s.manager, &s.id, dock_at(200.), cx);
    let handle = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    s.manager.update(cx, |m, cx| m.hide_dock_panel(cx));
    cx.run_until_parked();
    assert_eq!(shown(&s.manager, cx), None);
    assert_eq!(s.manager.read_with(cx, |m, _| m.dock_panel), Some(handle));
}

#[gpui::test]
fn a_hidden_dock_panel_is_shown_again_by_the_next_open_without_a_second_window(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    open_at(&s.manager, &s.id, dock_at(200.), cx);
    let handle = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    soft_hide(&s.manager, cx);
    assert_eq!(shown(&s.manager, cx), None);
    open_at(&s.manager, &s.id, dock_at(260.), cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    assert_eq!(panel_count(&s.manager, cx), 1);
    let again = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    assert_eq!(handle.window_id(), again.window_id());
}

#[gpui::test]
fn the_tray_path_does_not_reuse_the_dock_panel_unless_it_shows_that_mono(cx: &mut TestAppContext) {
    let s = setup(cx);
    let other = new_mono(cx, &s.manager);
    cx.run_until_parked();
    open_at(&s.manager, &s.id, dock_at(200.), cx);
    // The dock panel shows `s.id`; the tray opens it: that panel is brought back, not duplicated.
    s.manager
        .update(cx, |m, cx| m.open_floating(s.id.clone(), cx));
    cx.run_until_parked();
    assert_eq!(panel_count(&s.manager, cx), 1);
    // Hidden, the dock panel is not borrowed by the tray for another Mono.
    soft_hide(&s.manager, cx);
    s.manager
        .update(cx, |m, cx| m.open_floating(other.clone(), cx));
    cx.run_until_parked();
    assert_eq!(
        panel_count(&s.manager, cx),
        2,
        "the tray made its own panel"
    );
    assert_eq!(shown(&s.manager, cx), None, "the dock panel stayed hidden");
    assert!(
        s.manager
            .read_with(cx, |m, cx| m.floating_shows(&other, cx))
    );
}

#[gpui::test]
fn a_mono_shown_in_a_tray_panel_is_focused_and_not_moved(cx: &mut TestAppContext) {
    let s = setup(cx);
    let other = new_mono(cx, &s.manager);
    cx.run_until_parked();
    float_on(cx, &s.manager, &s.id);
    open_at(&s.manager, &other, dock_at(200.), cx);
    assert_eq!(panel_count(&s.manager, cx), 2);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(other.as_str()));
    // The dock asks for the Mono the tray panel shows: that panel is focused,
    // the dock panel (showing another Mono) is hidden, and nothing new opens.
    assert_eq!(
        open_at(&s.manager, &s.id, dock_at(300.), cx),
        DockOpen::Focused
    );
    // (The tests remove a hidden panel's window; the app only orders it out.)
    assert_eq!(panel_count(&s.manager, cx), 1);
    assert_eq!(shown(&s.manager, cx), None);
    assert!(s.manager.read_with(cx, |m, cx| m.floating_shows(&s.id, cx)));
}

#[gpui::test]
fn a_missing_mono_opens_nothing(cx: &mut TestAppContext) {
    let s = setup(cx);
    assert_eq!(
        open_at(&s.manager, "nobody", dock_at(200.), cx),
        DockOpen::Missing
    );
    assert_eq!(panel_count(&s.manager, cx), 0);
}

#[gpui::test]
fn the_default_open_keeps_the_top_right_place_and_no_dock_panel(cx: &mut TestAppContext) {
    let s = setup(cx);
    s.manager
        .update(cx, |m, cx| m.open_floating(s.id.clone(), cx));
    cx.run_until_parked();
    assert_eq!(panel_count(&s.manager, cx), 1);
    assert!(s.manager.read_with(cx, |m, _| m.dock_panel).is_none());
}

fn make_busy(s: &Setup, cx: &mut TestAppContext) {
    s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id)
            .unwrap()
            .update(cx, |chat, _| chat.busy = true);
    });
}

fn running(s: &Setup, cx: &mut TestAppContext) -> bool {
    s.manager.read_with(cx, |m, cx| {
        m.open_chat(&s.id).unwrap().read(cx).responding()
    })
}

#[gpui::test]
fn esc_closes_the_dock_panel_and_does_not_stop_the_turn(cx: &mut TestAppContext) {
    let s = setup(cx);
    open_at(&s.manager, &s.id, dock_at(200.), cx);
    make_busy(&s, cx);
    let panel = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    cx.simulate_keystrokes(panel.into(), "escape");
    cx.run_until_parked();
    assert_eq!(shown(&s.manager, cx), None, "Esc closed the panel");
    assert!(running(&s, cx), "the turn keeps running");
}

#[gpui::test]
fn esc_in_a_tray_panel_still_stops_the_turn_and_keeps_the_panel(cx: &mut TestAppContext) {
    let s = setup(cx);
    let panel = float_on(cx, &s.manager, &s.id);
    make_busy(&s, cx);
    cx.simulate_keystrokes(panel.into(), "escape");
    cx.run_until_parked();
    assert!(!running(&s, cx), "the turn was stopped");
    assert!(s.manager.read_with(cx, |m, cx| m.floating_shows(&s.id, cx)));
}

#[gpui::test]
fn esc_goes_through_the_dock_with_the_close_animation_and_never_stops(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = placed_dock(&s, cx);
    click(&dock, &s.id, cx);
    run_to_end(&dock, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    make_busy(&s, cx);
    let panel = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    cx.simulate_keystrokes(panel.into(), "escape");
    cx.run_until_parked();
    // Closing runs first; the panel is still there while it animates.
    assert_eq!(
        dock.read_with(cx, |d, _| d.panel_direction()),
        Some(Direction::Closing)
    );
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    run_to_end(&dock, cx);
    assert_eq!(shown(&s.manager, cx), None);
    assert!(running(&s, cx), "the turn keeps running");
    assert!(dock.read_with(cx, |d, _| d.panel_direction()).is_none());
}

#[gpui::test]
fn a_seat_click_opens_the_panel_and_the_same_seat_again_closes_it(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = placed_dock(&s, cx);
    click(&dock, &s.id, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    assert_eq!(
        dock.read_with(cx, |d, _| d.panel_direction()),
        Some(Direction::Opening)
    );
    run_to_end(&dock, cx);
    click(&dock, &s.id, cx);
    assert_eq!(
        dock.read_with(cx, |d, _| d.panel_direction()),
        Some(Direction::Closing)
    );
    run_to_end(&dock, cx);
    assert_eq!(shown(&s.manager, cx), None);
    assert!(s.manager.read_with(cx, |m, _| m.dock_panel).is_some());
}

#[gpui::test]
fn a_click_while_the_panel_closes_opens_it_again(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = placed_dock(&s, cx);
    click(&dock, &s.id, cx);
    run_to_end(&dock, cx);
    click(&dock, &s.id, cx);
    dock.update(cx, |d, cx| d.advance_for_test(1. / 60., cx));
    click(&dock, &s.id, cx);
    assert_eq!(
        dock.read_with(cx, |d, _| d.panel_direction()),
        Some(Direction::Opening)
    );
    run_to_end(&dock, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
}

#[gpui::test]
fn another_seat_switches_the_one_panel_at_once_and_fades_the_new_chat_in(cx: &mut TestAppContext) {
    let s = setup(cx);
    let other = new_mono(cx, &s.manager);
    cx.run_until_parked();
    let dock = placed_dock(&s, cx);
    click(&dock, &s.id, cx);
    run_to_end(&dock, cx);
    let window = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    click(&dock, &other, cx);
    // The chat is swapped in at the click, not after a fade out, and the panel
    // is the very same window.
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(other.as_str()));
    // Before any animation step: the new chat already starts at opacity 0, 8 px
    // down, inside an opaque panel (the fill is not part of it, so the panel
    // never blinks), and the dock still has the one open panel.
    let panel = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    let content = panel
        .update(cx, |view, _, _| view.content_for_test())
        .unwrap();
    assert_eq!(content, (0., (0., 8.)));
    assert_eq!(
        dock.read_with(cx, |d, _| d.panel_direction()),
        Some(Direction::Opening)
    );
    let first = dock
        .update(cx, |d, cx| d.advance_for_test(1. / 60., cx))
        .expect("the switch animates");
    cx.run_until_parked();
    assert!(!first.done);
    assert_eq!(first.panel_alpha, 1., "the panel window stays opaque");
    assert!(!first.window_slide, "and in place");
    assert!(first.content_alpha < 0.3, "the new chat starts transparent");
    assert_eq!(first.panel_offset.0, 0., "the panel never slides sideways");
    assert!(first.panel_offset.1 > 4., "and the chat rises from below");
    assert!(first.move_panel);
    let body = first
        .scene
        .and_then(|s| s.body)
        .expect("the body stays under it");
    assert!(body.w > 300. && body.h > 500., "{body:?}");
    run_to_end(&dock, cx);
    let content = panel
        .update(cx, |view, _, _| view.content_for_test())
        .unwrap();
    assert_eq!(
        content,
        (1., (0., 0.)),
        "the chat ends fully visible, in place"
    );
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(other.as_str()));
    let after = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    assert_eq!(window.window_id(), after.window_id());
    assert_eq!(panel_count(&s.manager, cx), 1);
}

#[gpui::test]
fn a_switch_before_the_panel_is_open_leaves_the_chat_opaque_and_the_window_to_its_own_fade(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let other = new_mono(cx, &s.manager);
    cx.run_until_parked();
    let dock = placed_dock(&s, cx);
    click(&dock, &s.id, cx);
    for _ in 0..3 {
        dock.update(cx, |d, cx| d.advance_for_test(1. / 60., cx));
        cx.run_until_parked();
    }
    click(&dock, &other, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(other.as_str()));
    // Still opening: there is no chat fade, so the chat is at full opacity and
    // the window (hidden by the open, `start_hidden`) follows the open's alpha.
    let panel = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    let content = panel
        .update(cx, |view, _, _| view.content_for_test())
        .unwrap();
    assert_eq!(content, (1., (0., 0.)));
    let frame = dock
        .update(cx, |d, cx| d.advance_for_test(1. / 60., cx))
        .expect("the open goes on");
    cx.run_until_parked();
    assert!(frame.panel_alpha < 0.05, "{}", frame.panel_alpha);
    assert_eq!(frame.content_alpha, 1.);
    run_to_end(&dock, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(other.as_str()));
}

#[gpui::test]
fn a_switch_to_a_seat_shown_in_a_tray_panel_closes_the_dock_panel_and_it_can_reopen(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let other = new_mono(cx, &s.manager);
    cx.run_until_parked();
    float_on(cx, &s.manager, &other);
    let dock = placed_dock(&s, cx);
    click(&dock, &s.id, cx);
    run_to_end(&dock, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    // The seat the dock switches to is already shown in a tray panel: that one
    // is focused, and there is nothing to show in the dock panel.
    click(&dock, &other, cx);
    assert_eq!(shown(&s.manager, cx), None, "the dock panel is hidden");
    assert!(dock.read_with(cx, |d, _| d.panel_direction()).is_none());
    // No panel animation is left to step, so no shape or neck is shown.
    assert!(
        dock.update(cx, |d, cx| d.advance_for_test(1. / 60., cx))
            .is_none()
    );
    // The first Mono opens again, fully visible.
    click(&dock, &s.id, cx);
    let mut last = None;
    for _ in 0..600 {
        let frame = dock.update(cx, |d, cx| d.advance_for_test(1. / 60., cx));
        cx.run_until_parked();
        let Some(frame) = frame else { break };
        last = Some(frame);
        if frame.done {
            break;
        }
    }
    let last = last.expect("the reopen animates");
    assert!(last.done);
    assert_eq!(last.panel_alpha, 1.);
    assert_eq!(last.content_alpha, 1.);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
}

#[gpui::test]
fn reduced_motion_uses_no_ghost_frame_for_open_and_close(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let dock = placed_dock(&s, cx);
    click(&dock, &s.id, cx);
    let mut steps = 0;
    for _ in 0..30 {
        let frame = dock
            .update(cx, |d, cx| d.advance_for_test(1. / 60., cx))
            .expect("a step");
        steps += 1;
        assert!(
            frame.ghost.is_none() && !frame.ghost_visible,
            "no ghost under reduced motion"
        );
        if frame.done {
            break;
        }
    }
    // 120 ms at 60 fps.
    assert!((7..=9).contains(&steps), "{steps}");
    click(&dock, &s.id, cx);
    loop {
        let frame = dock
            .update(cx, |d, cx| d.advance_for_test(1. / 60., cx))
            .expect("a step");
        assert!(frame.ghost.is_none() && !frame.ghost_visible);
        if frame.done {
            break;
        }
    }
    cx.run_until_parked();
    assert_eq!(shown(&s.manager, cx), None);
}

#[gpui::test]
fn the_dock_without_a_place_still_opens_the_dock_panel_so_esc_never_stops(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = s.manager.update(cx, |m, cx| {
        let mut prefs = m.prefs.clone();
        prefs.dock.agent_dock = true;
        m.set_preferences(prefs, cx);
        m.dock.clone().unwrap()
    });
    cx.run_until_parked();
    // The macOS platform layer gives the dock a place; take it away so this
    // test covers the no-place path on every platform.
    dock.update(cx, |d, _| d.clear_geometry_for_test());
    click(&dock, &s.id, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    assert!(s.manager.read_with(cx, |m, _| m.dock_panel).is_some());
    assert!(dock.read_with(cx, |d, _| d.panel_direction()).is_none());
    make_busy(&s, cx);
    let panel = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    cx.simulate_keystrokes(panel.into(), "escape");
    cx.run_until_parked();
    assert_eq!(shown(&s.manager, cx), None, "Esc closed the panel");
    assert!(running(&s, cx), "and did not stop the turn");
}

#[gpui::test]
fn two_seat_clicks_in_one_cycle_open_one_dock_panel(cx: &mut TestAppContext) {
    let s = setup(cx);
    let other = new_mono(cx, &s.manager);
    cx.run_until_parked();
    // No park between the two requests: the window of the first is not made yet.
    s.manager.update(cx, |m, cx| {
        m.open_floating_at(s.id.clone(), dock_at(200.), cx);
        m.open_floating_at(other.clone(), dock_at(300.), cx);
    });
    cx.run_until_parked();
    assert_eq!(panel_count(&s.manager, cx), 1);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(other.as_str()));
    // And the one panel is the dock's: Esc closes it.
    make_busy(&s, cx);
    let panel = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    cx.simulate_keystrokes(panel.into(), "escape");
    cx.run_until_parked();
    assert_eq!(shown(&s.manager, cx), None);
}

#[gpui::test]
fn a_reset_ends_the_old_step_loop_so_two_never_run(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = placed_dock(&s, cx);
    click(&dock, &s.id, cx);
    let first = dock.read_with(cx, |d, _| d.drive_generation());
    dock.update(cx, |d, cx| d.reset_panel_for_test(cx));
    soft_hide(&s.manager, cx);
    click(&dock, &s.id, cx);
    let second = dock.read_with(cx, |d, _| d.drive_generation());
    assert_ne!(first, second);
    // The first loop wakes after the second started: it is stale and ends.
    assert!(
        dock.update(cx, |d, cx| d.step_for_test(first, cx))
            .is_none()
    );
    assert!(
        dock.update(cx, |d, cx| d.step_for_test(second, cx))
            .is_some()
    );
}

#[gpui::test]
fn a_reduce_motion_change_mid_animation_does_not_switch_the_motion(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = placed_dock(&s, cx);
    click(&dock, &s.id, cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let frame = dock
        .update(cx, |d, cx| d.advance_for_test(1. / 60., cx))
        .expect("a step");
    assert!(frame.ghost_visible, "still the ghost frame it started with");
}

#[gpui::test]
fn esc_with_a_transient_surface_open_dismisses_it_and_keeps_the_panel(cx: &mut TestAppContext) {
    let s = setup(cx);
    open_at(&s.manager, &s.id, dock_at(200.), cx);
    make_busy(&s, cx);
    s.manager.update(cx, |m, cx| {
        m.open_chat(&s.id).unwrap().update(cx, |chat, cx| {
            chat.transcript.update(cx, |t, _| t.select_for_test());
        });
    });
    let panel = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    cx.simulate_keystrokes(panel.into(), "escape");
    cx.run_until_parked();
    assert_eq!(
        shown(&s.manager, cx).as_deref(),
        Some(s.id.as_str()),
        "the panel stays"
    );
    assert!(running(&s, cx), "and the turn is not stopped");
    // The next Esc has nothing left inside: it closes the panel.
    cx.simulate_keystrokes(panel.into(), "escape");
    cx.run_until_parked();
    assert_eq!(shown(&s.manager, cx), None);
    assert!(running(&s, cx));
}

#[gpui::test]
fn the_chief_seat_opens_in_the_dock_panel_and_the_default_open_stays_top_right(
    cx: &mut TestAppContext,
) {
    use super::chief_tests::world;
    let w = world(cx, "codex");
    let opened = w
        .manager
        .update(cx, |m, cx| m.open_chief_panel_at(dock_at(200.), cx));
    cx.run_until_parked();
    assert_eq!(opened, DockOpen::Placed);
    assert_eq!(shown(&w.manager, cx).as_deref(), Some(CHIEF_ID));
    assert!(w.manager.read_with(cx, |m, _| m.dock_panel).is_some());
    // The tray's way of opening the Chief never makes a dock panel.
    let t = world(cx, "codex");
    t.manager.update(cx, |m, cx| m.open_chief_panel(cx));
    cx.run_until_parked();
    assert!(t.manager.read_with(cx, |m, _| m.dock_panel).is_none());
    assert!(
        t.manager
            .read_with(cx, |m, cx| m.floating_shows(CHIEF_ID, cx))
    );
}

#[gpui::test]
fn a_hidden_mono_keeps_its_seat_while_its_dock_panel_is_open(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = placed_dock(&s, cx);
    let has_seat = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            dock.read(cx)
                .presentation()
                .seats
                .iter()
                .any(|x| x.id == SeatId::Mono(s.id.clone()))
        })
    };
    s.manager.update(cx, |m, cx| {
        m.roster.get_mut(&s.id).unwrap().hidden = true;
        m.open_chat(&s.id).unwrap().update(cx, |chat, cx| {
            chat.finish_for_test("boom");
            cx.notify();
        });
        cx.notify();
    });
    cx.run_until_parked();
    assert!(has_seat(cx), "failed and unseen: a temporary seat");
    // Opening the panel clears the dot, yet the seat stays while the panel is open.
    open_at(&s.manager, &s.id, dock_at(100.), cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    assert!(has_seat(cx), "its panel is open");
    s.manager.update(cx, |m, cx| m.hide_dock_panel(cx));
    cx.run_until_parked();
    assert!(!has_seat(cx), "closed and handled: the seat goes");
}

/// A context that draws `handle`'s window once.
fn drawn(handle: gpui::AnyWindowHandle, cx: &mut TestAppContext) -> gpui::VisualTestContext {
    let mut visual = gpui::VisualTestContext::from_window(handle, cx);
    visual.run_until_parked();
    visual.refresh().unwrap();
    visual
}

#[gpui::test]
fn the_dock_panel_has_no_mono_rail_and_the_tray_panel_still_has_one(cx: &mut TestAppContext) {
    // Issue 6: the dock panel used to repeat the Monos the dock already shows.
    let s = setup(cx);
    let other = new_mono(cx, &s.manager);
    cx.run_until_parked();
    let tray = float_on(cx, &s.manager, &s.id);
    assert_eq!(
        open_at(&s.manager, &other, dock_at(100.), cx),
        DockOpen::Placed
    );
    let dock_panel = s.manager.read_with(cx, |m, _| m.dock_panel).unwrap();
    assert_ne!(tray.window_id(), dock_panel.window_id());
    let mut tray_visual = drawn(tray.into(), cx);
    assert!(
        tray_visual.debug_bounds("floating-mono-rail").is_some(),
        "the tray panel keeps its rail"
    );
    let mut dock_visual = drawn(dock_panel.into(), cx);
    assert!(
        dock_visual.debug_bounds("floating-mono-rail").is_none(),
        "the dock panel has no rail"
    );
}

#[gpui::test]
fn the_panel_is_placed_on_the_display_of_the_dock(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = placed_dock(&s, cx);
    let secondary = gpui::DisplayId::new(7);
    dock.update(cx, |d, _| {
        d.set_geometry_on_for_test(
            Rect::new(1876., 300., 44., 96.),
            Rect::new(0., 38., 1920., 1042.),
            Edge::Right,
            secondary,
        )
    });
    click(&dock, &s.id, cx);
    // What the panel window receives, not only what the dock remembers.
    let asked = s
        .manager
        .read_with(cx, |m, _| m.last_dock_placement_for_test())
        .expect("the dock asked for a place");
    assert_eq!(asked.display, Some(secondary));
    assert_eq!(
        dock.read_with(cx, |d, _| d.panel_display_for_test()),
        Some(Some(secondary))
    );
}

/// A dock with a window on the test platform's display, as `sync` makes it.
fn dock_with_window(s: &Setup, cx: &mut TestAppContext) -> Entity<AgentDock> {
    let dock = placed_dock(s, cx);
    dock.update(cx, |d, cx| {
        d.set_platform_for_test(crate::agent_dock::edge_tests::FakeEdge::default().platform());
        d.set_window_display_for_test(gpui::DisplayId::new(999));
        d.sync_for_test(cx);
    });
    cx.run_until_parked();
    assert!(dock.read_with(cx, |d, _| d.has_window_for_test()));
    dock
}

#[gpui::test]
fn a_panel_that_rests_open_follows_the_dock_without_taking_focus(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_with_window(&s, cx);
    click(&dock, &s.id, cx);
    run_to_end(&dock, cx);
    let asked = s
        .manager
        .read_with(cx, |m, _| m.last_dock_placement_for_test());
    // The dock window is on another display than its plan now: the real sync reopens it.
    dock.update(cx, |d, cx| {
        d.set_window_display_for_test(gpui::DisplayId::new(999));
        d.sync_for_test(cx);
    });
    cx.run_until_parked();
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    assert!(
        dock.read_with(cx, |d, _| d.panel_place_for_test())
            .is_some()
    );
    assert_eq!(
        dock.read_with(cx, |d, _| d.panel_direction()),
        Some(Direction::Opening)
    );
    // Moved by the window-only path: never through the open path that focuses.
    let now = s
        .manager
        .read_with(cx, |m, _| m.last_dock_placement_for_test());
    assert_eq!(
        asked.map(|p| (p.display, p.panel.x, p.panel.y)),
        now.map(|p| (p.display, p.panel.x, p.panel.y))
    );
}

#[gpui::test]
fn a_panel_that_animates_is_hidden_when_the_dock_changes_display(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_with_window(&s, cx);
    click(&dock, &s.id, cx);
    assert_eq!(shown(&s.manager, cx).as_deref(), Some(s.id.as_str()));
    dock.update(cx, |d, cx| {
        d.set_window_display_for_test(gpui::DisplayId::new(999));
        d.sync_for_test(cx);
    });
    cx.run_until_parked();
    assert_eq!(shown(&s.manager, cx), None);
}

#[gpui::test]
fn a_panel_hidden_by_another_path_is_not_brought_back_by_the_move(cx: &mut TestAppContext) {
    let s = setup(cx);
    let dock = dock_with_window(&s, cx);
    click(&dock, &s.id, cx);
    run_to_end(&dock, cx);
    soft_hide(&s.manager, cx);
    dock.update(cx, |d, cx| {
        d.set_window_display_for_test(gpui::DisplayId::new(999));
        d.sync_for_test(cx);
    });
    cx.run_until_parked();
    assert_eq!(shown(&s.manager, cx), None);
}
