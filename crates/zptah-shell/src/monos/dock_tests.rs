//! The Agent Dock controller against a real `Monos`: the failed seeding and the
//! window lifecycle. No sleeps: everything advances through `run_until_parked`.
use super::chief_tests::{World, world};
use super::*;
use crate::agent_dock::AgentDock;
use crate::agent_dock::model::SeatId;
use crate::agent_dock::settings::DockPrefs;
use crate::agent_dock::status::{Badge, DockState};
use gpui::TestAppContext;

fn on() -> DockPrefs {
    DockPrefs {
        agent_dock: true,
        ..DockPrefs::default()
    }
}

fn start(w: &World, prefs: DockPrefs, cx: &mut TestAppContext) -> Entity<AgentDock> {
    w.manager.update(cx, |m, _| m.prefs.dock = prefs);
    let monos = w.manager.clone();
    let dock = cx.update(|cx| cx.new(|cx| AgentDock::new(&monos, cx)));
    // The preference stores it too; opening a panel clears the failed dot through it.
    w.manager.update(cx, |m, _| m.dock = Some(dock.clone()));
    cx.run_until_parked();
    dock
}

fn mono_seat(dock: &Entity<AgentDock>, id: &str, cx: &mut TestAppContext) -> (DockState, Badge) {
    cx.update(|cx| {
        let seat = dock
            .read(cx)
            .presentation()
            .seats
            .iter()
            .find(|s| s.id == SeatId::Mono(id.into()))
            .cloned()
            .expect("the seat exists");
        (seat.state, seat.badge)
    })
}

#[gpui::test]
fn a_report_that_failed_before_the_dock_started_shows_the_red_dot(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let id = w.mono.clone();
    w.manager.update(cx, |m, _| {
        let key = m
            .roster
            .get(&id)
            .and_then(|x| x.session_id)
            .expect("the Mono has its session")
            .to_string();
        m.failed_reports.insert(key)
    });
    let dock = start(&w, on(), cx);
    assert_eq!(
        mono_seat(&dock, &id, cx),
        (DockState::Failed, Badge::RedDot),
        "the controller seeded the report counter to 1"
    );
}

#[gpui::test]
fn opening_the_seat_clears_the_dot_and_a_new_failure_brings_it_back(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let id = w.mono.clone();
    w.manager.update(cx, |m, _| {
        let key = m
            .roster
            .get(&id)
            .and_then(|x| x.session_id)
            .expect("the Mono has its session")
            .to_string();
        m.failed_reports.insert(key)
    });
    let dock = start(&w, on(), cx);
    dock.update(cx, |d, cx| {
        d.act(
            crate::agent_dock::view::DockAction::OpenPanel(SeatId::Mono(id.clone())),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(mono_seat(&dock, &id, cx).0, DockState::Idle);
    // The report posts, then another one fails.
    w.manager.update(cx, |m, cx| {
        m.failed_reports.clear();
        cx.notify();
    });
    cx.run_until_parked();
    w.manager.update(cx, |m, cx| {
        let key = m
            .roster
            .get(&id)
            .and_then(|x| x.session_id)
            .expect("the Mono has its session")
            .to_string();
        m.failed_reports.insert(key);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(
        mono_seat(&dock, &id, cx),
        (DockState::Failed, Badge::RedDot)
    );
}

#[gpui::test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the dock window layer exists on macOS only"
)]
fn the_dock_window_follows_the_preference_and_leaves_the_pulse_exclusion(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let dock = start(&w, on(), cx);
    let handle = dock.read_with(cx, |d, _| d.window()).expect("a window");
    let id = handle.window_id();
    assert!(cx.update(|cx| crate::pulse::is_excluded(id, cx)));
    // Chief and the Mono: two seats.
    assert_eq!(dock.read_with(cx, |d, _| d.presentation().seats.len()), 2);
    w.manager.update(cx, |m, cx| {
        m.prefs.dock = DockPrefs::default();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(dock.read_with(cx, |d, _| d.window()).is_none());
    assert!(!cx.update(|cx| crate::pulse::is_excluded(id, cx)));
}

#[gpui::test]
fn no_seats_and_no_dock_when_the_monos_are_off(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let dock = start(&w, on(), cx);
    w.manager.update(cx, |m, cx| {
        m.prefs.monos = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(dock.read_with(cx, |d, _| d.presentation().is_empty()));
    assert!(dock.read_with(cx, |d, _| d.window()).is_none());
}

#[gpui::test]
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the dock window layer exists on macOS only"
)]
fn clicking_a_seat_keeps_the_one_dock_window(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let dock = start(&w, on(), cx);
    let handle = dock.read_with(cx, |d, _| d.window()).expect("a window");
    let mut visual = gpui::VisualTestContext::from_window(handle.into(), cx);
    visual.run_until_parked();
    let selector: &'static str = Box::leak(format!("dock-seat-{}", w.mono).into_boxed_str());
    let seat = visual.debug_bounds(selector).expect("the seat is drawn");
    visual.simulate_click(seat.center(), Default::default());
    visual.run_until_parked();
    let after = dock.read_with(cx, |d, _| d.window()).expect("a window");
    assert_eq!(after.window_id(), handle.window_id(), "no second window");
    assert!(cx.update(|cx| crate::pulse::is_excluded(handle.window_id(), cx)));
}

#[gpui::test]
fn the_acknowledgment_works_while_no_window_is_open(cx: &mut TestAppContext) {
    // With the dock off no window exists on any platform; closing it must not
    // forget the snapshot the acknowledgment reads.
    let w = world(cx, "codex");
    let id = w.mono.clone();
    w.manager.update(cx, |m, _| {
        let key = m
            .roster
            .get(&id)
            .and_then(|x| x.session_id)
            .expect("the Mono has its session")
            .to_string();
        m.failed_reports.insert(key)
    });
    let dock = start(&w, DockPrefs::default(), cx);
    assert_eq!(mono_seat(&dock, &id, cx).0, DockState::Failed);
    dock.update(cx, |d, cx| {
        d.act(
            crate::agent_dock::view::DockAction::OpenPanel(SeatId::Mono(id.clone())),
            cx,
        )
    });
    cx.run_until_parked();
    assert_eq!(mono_seat(&dock, &id, cx).0, DockState::Idle);
}

#[gpui::test]
fn a_dock_started_by_the_preference_follows_the_main_window_display(cx: &mut TestAppContext) {
    let w = world(cx, "codex");
    let main = gpui::DisplayId::new(7);
    // Inside one update, so no render can bind the window and set it again.
    let seen = w.manager.update(cx, |m, cx| {
        m.set_dock_main_display_for_test(Some(main));
        let mut prefs = m.prefs.clone();
        prefs.dock.agent_dock = true;
        m.set_preferences(prefs, cx);
        let dock = m
            .dock
            .clone()
            .expect("the preference started the controller");
        dock.read(cx).main_display()
    });
    assert_eq!(seen, Some(main));
}

mod hidden_edge {
    use super::*;
    use crate::agent_dock::autohide::{Phase, TUCK_DELAY};
    use crate::agent_dock::edge_tests::{FRAME, FakeEdge, INSIDE, OUTSIDE};
    use crate::agent_dock::edge_watch::REVEAL_DWELL;
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    fn tucked(cx: &mut TestAppContext) -> (Entity<AgentDock>, FakeEdge) {
        tucked_with_pointer(None, cx)
    }

    /// Tucked while the system says the pointer is `pointer` (inside or not).
    fn tucked_with_pointer(
        pointer: Option<bool>,
        cx: &mut TestAppContext,
    ) -> (Entity<AgentDock>, FakeEdge) {
        let w = world(cx, "codex");
        let dock = start(&w, on(), cx);
        let fake = FakeEdge::default();
        fake.pointer.set(pointer);
        let platform = fake.platform();
        dock.update(cx, |d, cx| d.tuck_for_test(platform, cx));
        cx.run_until_parked();
        (dock, fake)
    }

    fn phase(dock: &Entity<AgentDock>, cx: &mut TestAppContext) -> Phase {
        dock.read_with(cx, |d, _| d.autohide_phase())
    }

    /// Steps the clock in frames, as the display would.
    fn run_for(total: Duration, cx: &mut TestAppContext) {
        let mut left = total;
        while !left.is_zero() {
            let step = left.min(FRAME);
            cx.executor().advance_clock(step);
            cx.run_until_parked();
            left -= step;
        }
    }

    #[gpui::test]
    fn a_tucked_dock_is_hidden_and_watched(cx: &mut TestAppContext) {
        let (dock, fake) = tucked(cx);
        assert_eq!(phase(&dock, cx), Phase::Tucked);
        assert_eq!(fake.installs.get(), 1);
        assert!(dock.read_with(cx, |d, _| d.edge_armed_for_test()));
        assert!(dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        assert!(!dock.read_with(cx, |d, _| d.dock_visible_for_test()));
    }

    /// A world whose dock tucks by the leave delay and the spring, on the
    /// executor clock, on a platform that hides a tucked dock iff `hides`.
    fn tucking(hides: bool, cx: &mut TestAppContext) -> (Entity<AgentDock>, FakeEdge) {
        let w = world(cx, "codex");
        let dock = start(&w, on(), cx);
        let fake = FakeEdge::default();
        fake.hides.set(hides);
        let platform = fake.platform();
        dock.update(cx, |d, cx| d.tuck_animated_for_test(platform, cx));
        cx.run_until_parked();
        (dock, fake)
    }

    #[gpui::test]
    fn on_macos_the_dock_goes_the_frame_it_slides_out_and_never_draws_a_strip(
        cx: &mut TestAppContext,
    ) {
        let (dock, fake) = tucking(true, cx);
        let mut first_out = None;
        for frame in 0..600 {
            run_for(FRAME, cx);
            let (progress, hidden, strip) = dock.read_with(cx, |d, _| {
                (
                    d.progress_for_test(),
                    d.edge_hidden_for_test(),
                    d.strip_for_test(),
                )
            });
            assert!(!strip, "no strip frame is ever drawn (frame {frame})");
            if first_out.is_none() && progress >= 1. {
                first_out = Some(frame);
                assert_eq!(phase(&dock, cx), Phase::Tucking, "still settling");
                assert!(hidden, "ordered out on the frame the slide ends");
                assert!(!dock.read_with(cx, |d, _| d.dock_visible_for_test()));
                assert_eq!(fake.installs.get(), 1);
            } else if first_out.is_none() {
                assert!(!hidden, "visible while it slides (frame {frame})");
            } else {
                assert!(hidden, "stays hidden through the settle");
            }
        }
        assert!(first_out.is_some(), "the dock slid out");
        assert_eq!(phase(&dock, cx), Phase::Tucked);
    }

    #[gpui::test]
    fn on_a_platform_that_does_not_hide_the_dock_keeps_its_strip_and_is_never_ordered_out(
        cx: &mut TestAppContext,
    ) {
        let (dock, fake) = tucking(false, cx);
        let mut drawn_at_one = false;
        for _ in 0..600 {
            run_for(FRAME, cx);
            assert!(dock.read_with(cx, |d, _| d.strip_for_test()));
            assert!(!dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
            drawn_at_one |= dock.read_with(cx, |d, _| d.progress_for_test()) >= 1.;
        }
        assert!(drawn_at_one);
        assert_eq!(phase(&dock, cx), Phase::Tucked);
        assert!(dock.read_with(cx, |d, _| d.dock_visible_for_test()));
        assert_eq!(fake.installs.get(), 0);
    }

    #[gpui::test]
    fn a_dock_hidden_on_macos_slides_back_in_on_reveal(cx: &mut TestAppContext) {
        let (dock, fake) = tucking(true, cx);
        run_for(Duration::from_secs(3), cx);
        assert_eq!(phase(&dock, cx), Phase::Tucked);
        assert!(dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        fake.feed(INSIDE.0, INSIDE.1);
        cx.run_until_parked();
        run_for(REVEAL_DWELL + Duration::from_millis(32), cx);
        assert_ne!(phase(&dock, cx), Phase::Tucked);
        assert!(!dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        assert!(dock.read_with(cx, |d, _| d.dock_visible_for_test()));
        assert!(!dock.read_with(cx, |d, _| d.strip_for_test()), "slides in");
        assert!(dock.read_with(cx, |d, _| d.progress_for_test()) < 1.);
    }

    #[gpui::test]
    fn on_macos_a_watch_that_cannot_install_leaves_the_strip_and_a_visible_dock(
        cx: &mut TestAppContext,
    ) {
        let w = world(cx, "codex");
        let dock = start(&w, on(), cx);
        let fake = FakeEdge::default();
        fake.fail_watch.set(true);
        let platform = fake.platform();
        dock.update(cx, |d, cx| d.tuck_animated_for_test(platform, cx));
        cx.run_until_parked();
        for _ in 0..300 {
            run_for(FRAME, cx);
        }
        assert_eq!(phase(&dock, cx), Phase::Tucked);
        assert!(dock.read_with(cx, |d, _| d.strip_for_test()), "fallback");
        assert!(!dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        assert!(dock.read_with(cx, |d, _| d.dock_visible_for_test()));
        assert_eq!(fake.installs.get(), 0);
    }

    #[gpui::test]
    fn a_failed_install_is_not_retried_on_every_spring_step(cx: &mut TestAppContext) {
        let w = world(cx, "codex");
        let dock = start(&w, on(), cx);
        let fake = FakeEdge::default();
        fake.fail_watch.set(true);
        let platform = fake.platform();
        dock.update(cx, |d, cx| d.tuck_animated_for_test(platform, cx));
        cx.run_until_parked();
        for _ in 0..300 {
            run_for(FRAME, cx);
        }
        // One attempt over the whole settle, not one per spring step.
        assert_eq!(fake.attempts.get(), 1, "the failure is remembered");
        // Nothing was installed: a later change of the zone (the key) is what
        // tries again.
        fake.fail_watch.set(false);
        run_for(Duration::from_secs(1), cx);
        assert_eq!(fake.installs.get(), 0, "no retry for the same key");
        assert_eq!(fake.attempts.get(), 1);
        fake.layout.set((
            crate::agent_dock::placement::Rect::new(0., -180., 1440., 900.),
            1080.,
        ));
        dock.update(cx, |d, cx| d.edge_sync(cx));
        assert_eq!(fake.installs.get(), 1, "a new key tries again");
        assert!(dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
    }

    #[gpui::test]
    fn a_rearm_that_fails_after_a_layout_change_pushes_the_strip_pose(cx: &mut TestAppContext) {
        let w = world(cx, "codex");
        let dock = start(&w, on(), cx);
        let fake = FakeEdge::default();
        let platform = fake.platform();
        dock.update(cx, |d, cx| d.tuck_animated_for_test(platform, cx));
        cx.run_until_parked();
        for _ in 0..300 {
            run_for(FRAME, cx);
        }
        assert!(dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        assert!(!dock.read_with(cx, |d, _| d.strip_for_test()));
        let before = dock.read_with(cx, |d, _| d.pushed_poses_for_test().len());
        // The layout changes and the new watch cannot be installed.
        fake.fail_watch.set(true);
        fake.layout.set((
            crate::agent_dock::placement::Rect::new(0., -180., 1440., 900.),
            1080.,
        ));
        fake.fire_screens();
        cx.run_until_parked();
        assert!(!dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        assert!(dock.read_with(cx, |d, _| d.dock_visible_for_test()));
        let pushed = dock.read_with(cx, |d, _| d.pushed_poses_for_test());
        assert_eq!(pushed.len(), before + 1, "the flip pushed the pose");
        assert!(
            pushed.last().unwrap().strip,
            "the pushed pose has the strip"
        );
    }

    #[gpui::test]
    fn pointer_moves_outside_the_zone_wake_nothing(cx: &mut TestAppContext) {
        let (dock, fake) = tucked(cx);
        let notified = Rc::new(Cell::new(0));
        let seen = notified.clone();
        let _sub = cx.update(|cx| cx.observe(&dock, move |_, _| seen.set(seen.get() + 1)));
        for i in 0..20_000 {
            fake.feed(f64::from(i % 1400), f64::from(i % 900));
        }
        cx.run_until_parked();
        // No timer is pending either: the clock can run on and nothing happens.
        run_for(Duration::from_secs(3), cx);
        assert_eq!(notified.get(), 0, "no notify, no redraw");
        assert_eq!(phase(&dock, cx), Phase::Tucked);
        assert!(dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
    }

    #[gpui::test]
    fn the_dock_comes_back_only_after_the_dwell_and_leaving_cancels_it(cx: &mut TestAppContext) {
        let (dock, fake) = tucked(cx);
        fake.feed(INSIDE.0, INSIDE.1);
        cx.run_until_parked();
        run_for(REVEAL_DWELL - Duration::from_millis(1), cx);
        assert_eq!(phase(&dock, cx), Phase::Tucked, "199 ms: not yet");
        // Leaving before it elapses cancels it, whatever the old timer does.
        fake.feed(OUTSIDE.0, OUTSIDE.1);
        cx.run_until_parked();
        run_for(Duration::from_secs(2), cx);
        assert_eq!(phase(&dock, cx), Phase::Tucked);
        assert!(dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        // A sweep that re-enters later starts over.
        fake.feed(INSIDE.0, INSIDE.1);
        cx.run_until_parked();
        run_for(REVEAL_DWELL - Duration::from_millis(1), cx);
        assert_eq!(phase(&dock, cx), Phase::Tucked);
        run_for(Duration::from_millis(2), cx);
        assert_ne!(phase(&dock, cx), Phase::Tucked, "200 ms: it reveals");
        assert!(!dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        assert!(dock.read_with(cx, |d, _| d.dock_visible_for_test()));
        assert!(!dock.read_with(cx, |d, _| d.edge_armed_for_test()));
        assert_eq!(fake.removals.get(), 1, "the monitors are removed");
    }

    #[gpui::test]
    fn a_dock_the_pointer_never_reaches_tucks_again(cx: &mut TestAppContext) {
        let (dock, fake) = tucked(cx);
        fake.feed(INSIDE.0, INSIDE.1);
        cx.run_until_parked();
        run_for(REVEAL_DWELL + Duration::from_millis(32), cx);
        assert_ne!(phase(&dock, cx), Phase::Tucked);
        // No hover ever comes from the window and the system says the pointer
        // is away: the normal leave delay applies.
        fake.pointer.set(Some(false));
        run_for(Duration::from_secs(3) + TUCK_DELAY, cx);
        assert_eq!(phase(&dock, cx), Phase::Tucked);
        assert!(dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        assert_eq!(fake.installs.get(), 2, "watched again");
        assert_eq!(fake.removals.get(), 1);
    }

    #[gpui::test]
    fn a_revealed_dock_under_a_resting_pointer_stays_until_it_leaves(cx: &mut TestAppContext) {
        let (dock, fake) = tucked(cx);
        fake.feed(INSIDE.0, INSIDE.1);
        cx.run_until_parked();
        run_for(REVEAL_DWELL + Duration::from_millis(32), cx);
        // The window got no hover (the pointer does not move) but it is over the dock.
        fake.pointer.set(Some(true));
        run_for(Duration::from_secs(5) + TUCK_DELAY, cx);
        assert_eq!(
            phase(&dock, cx),
            Phase::Shown,
            "not tucked under the pointer"
        );
        assert!(dock.read_with(cx, |d, _| d.dock_visible_for_test()));
        assert_eq!(fake.installs.get(), 1);
        // It leaves: the next check tucks the dock.
        fake.pointer.set(Some(false));
        run_for(Duration::from_secs(5) + TUCK_DELAY, cx);
        assert_eq!(phase(&dock, cx), Phase::Tucked);
        assert_eq!(fake.installs.get(), 2);
    }

    #[gpui::test]
    fn watching_with_the_pointer_already_in_the_zone_starts_a_dwell(cx: &mut TestAppContext) {
        let (dock, fake) = tucked_with_pointer(Some(true), cx);
        run_for(REVEAL_DWELL - Duration::from_millis(1), cx);
        assert_eq!(phase(&dock, cx), Phase::Tucked, "199 ms: not yet");
        run_for(Duration::from_millis(2), cx);
        assert_ne!(
            phase(&dock, cx),
            Phase::Tucked,
            "resting at the edge brings it back"
        );
        assert_eq!(fake.removals.get(), 1);
    }

    #[gpui::test]
    fn a_display_layout_change_rebuilds_the_watch(cx: &mut TestAppContext) {
        let (dock, fake) = tucked(cx);
        assert_eq!(fake.installs.get(), 1);
        // The same call again changes nothing.
        dock.update(cx, |d, cx| d.edge_sync(cx));
        assert_eq!(fake.installs.get(), 1);
        // The displays were rearranged: the zone's global place moved.
        fake.layout.set((
            crate::agent_dock::placement::Rect::new(0., -180., 1440., 900.),
            1080.,
        ));
        dock.update(cx, |d, cx| d.edge_sync(cx));
        assert_eq!(fake.installs.get(), 2, "converted again");
        assert_eq!(fake.removals.get(), 1, "the old monitors are gone");
        assert!(dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        // The zone is now at AppKit y 360..=960: the old place does not enter.
        fake.feed(INSIDE.0, INSIDE.1);
        cx.run_until_parked();
        run_for(REVEAL_DWELL + Duration::from_millis(32), cx);
        assert_eq!(phase(&dock, cx), Phase::Tucked, "the old zone is dead");
        // A move into the new zone enters, and the dwell reveals the dock.
        fake.feed(INSIDE.0, 500.);
        cx.run_until_parked();
        run_for(REVEAL_DWELL + Duration::from_millis(32), cx);
        assert_ne!(phase(&dock, cx), Phase::Tucked, "the new zone reveals");
    }

    #[gpui::test]
    fn the_screen_parameters_notification_rebuilds_the_watch(cx: &mut TestAppContext) {
        let (dock, fake) = tucked(cx);
        assert_eq!(fake.installs.get(), 1);
        // A rearrangement GPUI's display observer never reports: only the system
        // notification tells. No `edge_sync` call from the test.
        fake.layout.set((
            crate::agent_dock::placement::Rect::new(0., -180., 1440., 900.),
            1080.,
        ));
        fake.fire_screens();
        cx.run_until_parked();
        assert_eq!(fake.installs.get(), 2, "converted again");
        assert_eq!(fake.removals.get(), 1);
        assert!(dock.read_with(cx, |d, _| d.edge_hidden_for_test()));
        // A notification with nothing changed keeps the watch.
        fake.fire_screens();
        cx.run_until_parked();
        assert_eq!(fake.installs.get(), 2);
    }

    #[gpui::test]
    fn closing_the_dock_removes_its_monitors_and_a_reopened_window_is_born_hidden(
        cx: &mut TestAppContext,
    ) {
        let (dock, fake) = tucked(cx);
        assert_eq!(fake.removals.get(), 0);
        dock.update(cx, |d, cx| d.close_for_test(cx));
        assert_eq!(fake.removals.get(), 1);
        assert!(!dock.read_with(cx, |d, _| d.edge_armed_for_test()));
        // Still hidden: the next window opens with `show: false`, never as the strip.
        assert!(!dock.read_with(cx, |d, _| d.dock_visible_for_test()));
    }
}
