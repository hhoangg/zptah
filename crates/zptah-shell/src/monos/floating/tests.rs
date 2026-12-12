use super::*;
use crate::monos::tests::setup;
use crate::transcript::{TranscriptView, follow_tests::long_conversation};
use gpui::{AnyWindowHandle, TestAppContext, VisualTestContext, WindowHandle};
use std::time::Instant;

/// A Mono's chat with a long markdown conversation that ends on a message with a
/// `.mov` attachment, so a bottom-pinned layout has something to get wrong.
pub(crate) fn fill_chat(
    cx: &mut TestAppContext,
    manager: &Entity<Monos>,
    id: &str,
) -> Entity<TranscriptView> {
    cx.update(|cx| manager.update(cx, |m, cx| m.ensure_chat_for(id, cx)));
    cx.run_until_parked();
    cx.update(|cx| {
        manager.update(cx, |m, cx| {
            let chat = m.chat_for(id).unwrap();
            chat.update(cx, |chat, cx| {
                chat.summary.has_messages = true;
                chat.transcript
                    .update(cx, |t, cx| t.patch(0, long_conversation(), cx));
                chat.transcript.clone()
            })
        })
    })
}
/// A new Mono that lives in the floating panel only.
pub(crate) fn new_mono(cx: &mut TestAppContext, manager: &Entity<Monos>) -> String {
    cx.update(|cx| manager.update(cx, |m, cx| m.create_floating(Vec::new(), cx)))
}
/// A Mono whose saved conversation is `rows`, written the way the app stores it. Its
/// chat is not open: the first `ensure_chat_for` loads it from the store.
pub(crate) fn mono_with_history(
    cx: &mut TestAppContext,
    manager: &Entity<Monos>,
    store: &crate::runtime::Database,
    project: &str,
    rows: &[monocode_core::transcript::Row],
) -> String {
    let id = new_mono(cx, manager);
    // Creating a Mono opens its chat at once; this one must open from the saved history.
    cx.run_until_parked();
    cx.update(|cx| {
        manager.update(cx, |m, _| {
            m.drop_chat_for_test(&id);
        })
    });
    let session = {
        let mut db = crate::runtime::locked(store).unwrap();
        let session = db.create("claude", project).unwrap();
        db.write_rows(session.id, 0, rows).unwrap();
        session.id
    };
    cx.update(|cx| {
        manager.update(cx, |m, _| {
            m.roster.get_mut(&id).unwrap().session_id = Some(session)
        })
    });
    id
}
/// A floating panel opened on `id`.
pub(crate) fn float_on(
    cx: &mut TestAppContext,
    manager: &Entity<Monos>,
    id: &str,
) -> WindowHandle<Floating> {
    cx.update(|cx| manager.update(cx, |m, cx| m.open_floating(id.to_owned(), cx)));
    cx.run_until_parked();
    cx.update(|cx| {
        manager
            .read(cx)
            .floating
            .last()
            .unwrap()
            .downcast::<Floating>()
            .unwrap()
    })
}
pub(crate) fn pick(cx: &mut TestAppContext, floating: WindowHandle<Floating>, id: &str) {
    floating
        .update(cx, |f, w, cx| f.select(id.to_owned(), w, cx))
        .unwrap();
    cx.run_until_parked();
}
fn draw(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    transcript: &Entity<TranscriptView>,
    clock: &mut Instant,
) {
    // One window draws at a time, 16 ms apart on a clock the test owns.
    *clock += std::time::Duration::from_millis(16);
    transcript.read_with(cx, |t, _| t.set_reflow_clock(*clock));
    window.update(cx, |_, w, _| w.refresh()).unwrap();
    cx.run_until_parked();
}
/// Steps `frames` frames, the main window then the floating panel. The panel shows
/// `transcript` pinned to its bottom and still; with `placeholder` set, the main
/// window shows the placeholder in its place and never draws the transcript.
pub(crate) fn step_frames(
    cx: &mut TestAppContext,
    main: AnyWindowHandle,
    floating: WindowHandle<Floating>,
    transcript: &Entity<TranscriptView>,
    placeholder: Option<bool>,
    frames: usize,
) -> crate::transcript::Pinned {
    let mut clock = Instant::now();
    let panel = floating.window_id();
    let mut last = None;
    for frame in 0..frames {
        draw(cx, main, transcript, &mut clock);
        if let Some(expected) = placeholder {
            let visual = &mut VisualTestContext::from_window(main, cx);
            assert_eq!(
                visual.debug_bounds("floating-placeholder").is_some(),
                expected,
                "frame {frame}: the main window's placeholder"
            );
        }
        draw(cx, floating.into(), transcript, &mut clock);
        let (host, now) = transcript.read_with(cx, |t, _| (t.host(), t.pinned()));
        assert_eq!(host, Some(panel), "frame {frame}: the panel draws the chat");
        assert!(now.following, "frame {frame}: the panel lost the end");
        assert_eq!(now.follow_offset, 0., "frame {frame}: follow offset");
        assert_eq!(now.glide, 0., "frame {frame}: a row glides");
        assert!(now.max.y > px(1.), "frame {frame}: nothing to scroll");
        assert_eq!(now.offset.y, -now.max.y, "frame {frame}: not at the bottom");
        if frame > 1 {
            assert_eq!(last, Some(now), "frame {frame}: the layout moved");
        }
        last = Some(now);
    }
    last.unwrap()
}

#[gpui::test]
fn a_file_link_in_the_floating_chat_previews_in_the_workspace_window(cx: &mut TestAppContext) {
    let s = setup(cx);
    let report = std::path::PathBuf::from(&s.project).join("report.md");
    std::fs::write(&report, "# Report\n").unwrap();
    let visual = &mut VisualTestContext::from_window(s.window.into(), cx);
    visual.run_until_parked();
    visual.refresh().unwrap();
    cx.update(|cx| {
        s.manager
            .update(cx, |m, cx| m.open_floating(s.id.clone(), cx))
    });
    cx.run_until_parked();
    let floating = cx.update(|cx| {
        let manager = s.manager.read(cx);
        assert!(
            manager.parent_window.is_some(),
            "the workspace window is known"
        );
        manager.floating[0].downcast::<Floating>().unwrap()
    });
    // The panel has no file viewer of its own: the click is forwarded to the workspace.
    floating
        .update(cx, |view, _, cx| {
            view.preview_path(&report.to_string_lossy(), cx)
        })
        .unwrap();
    cx.run_until_parked();
    let shown = s
        .window
        .update(cx, |shell, _, cx| shell.document_preview_path(cx))
        .unwrap();
    assert_eq!(shown.as_deref(), Some(report.as_path()));
    let _ = std::fs::remove_file(report);
}

#[gpui::test]
fn switching_the_panel_to_the_mono_the_main_window_shows_pins_it_and_hands_over(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let main: AnyWindowHandle = s.window.into();
    let transcript = fill_chat(cx, &s.manager, &s.id);
    let other = cx.update(|cx| {
        s.manager
            .update(cx, |m, cx| m.create_floating(Vec::new(), cx))
    });
    let floating = float_on(cx, &s.manager, &other);
    // Before the switch the main window draws it at its own width.
    let mut clock = Instant::now();
    draw(cx, main, &transcript, &mut clock);
    assert_eq!(
        transcript.read_with(cx, |t, _| t.host()),
        Some(main.window_id())
    );
    pick(cx, floating, &s.id);
    step_frames(cx, main, floating, &transcript, Some(true), 8);
}

#[gpui::test]
fn switching_the_panel_to_a_mono_nobody_else_shows_pins_it(cx: &mut TestAppContext) {
    let s = setup(cx);
    let main: AnyWindowHandle = s.window.into();
    let (a, b) = cx.update(|cx| {
        s.manager.update(cx, |m, cx| {
            (
                m.create_floating(Vec::new(), cx),
                m.create_floating(Vec::new(), cx),
            )
        })
    });
    let transcript = fill_chat(cx, &s.manager, &b);
    let floating = float_on(cx, &s.manager, &a);
    pick(cx, floating, &b);
    step_frames(cx, main, floating, &transcript, None, 8);
}

#[gpui::test]
fn a_chat_scrolled_up_keeps_its_place_across_a_switch_and_otherwise_opens_at_the_end(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    let main: AnyWindowHandle = s.window.into();
    let (a, b) = cx.update(|cx| {
        s.manager.update(cx, |m, cx| {
            (
                m.create_floating(Vec::new(), cx),
                m.create_floating(Vec::new(), cx),
            )
        })
    });
    let transcript = fill_chat(cx, &s.manager, &b);
    let floating = float_on(cx, &s.manager, &a);
    pick(cx, floating, &b);
    step_frames(cx, main, floating, &transcript, None, 4);
    // Scrolled up, the reader's place survives leaving and coming back.
    transcript.update(cx, |t, _| t.read_from(20));
    let mut clock = Instant::now();
    draw(cx, floating.into(), &transcript, &mut clock);
    let before = transcript.read_with(cx, |t, _| t.pinned());
    assert!(!before.following);
    // A real place inside the rows: not clamped to the end, not the start.
    assert_eq!(before.top, (20, 0.));
    assert!(
        -before.offset.y < before.max.y,
        "scrolled away from the end"
    );
    pick(cx, floating, &a);
    pick(cx, floating, &b);
    for _ in 0..4 {
        draw(cx, floating.into(), &transcript, &mut clock);
        let after = transcript.read_with(cx, |t, _| t.pinned());
        assert!(!after.following, "the saved reading position was dropped");
        assert_eq!(after.top, before.top);
        assert_eq!(after.offset, before.offset);
    }
}

/// The real open path: the chat is not loaded, so `ensure_chat_for` reads the saved
/// history from the store, installs its bounded window and the panel draws it.
#[gpui::test]
fn opening_a_mono_with_a_long_saved_history_in_the_panel_lands_pinned_at_the_bottom(
    cx: &mut TestAppContext,
) {
    use crate::transcript::follow_tests::{bullet_answer, saved_history};
    for rows in [
        saved_history(30, bullet_answer),
        saved_history(30, |topic| format!("A short answer about {topic}.")),
    ] {
        let s = crate::monos::tests::setup_with(cx, true);
        let main: AnyWindowHandle = s.window.into();
        let a = new_mono(cx, &s.manager);
        let b = mono_with_history(cx, &s.manager, &s.store, &s.project, &rows);
        let floating = float_on(cx, &s.manager, &a);
        // Nothing of B is loaded before the switch.
        cx.update(|cx| assert!(s.manager.read(cx).chat_for(&b).is_none()));
        pick(cx, floating, &b);
        let chat = cx.update(|cx| s.manager.read(cx).chat_for(&b).unwrap());
        let transcript = chat.read_with(cx, |chat, _| chat.transcript.clone());
        transcript.read_with(cx, |t, _| {
            // The store may split a message into rows; none of the history is dropped.
            assert!(
                t.source_len_for_test() >= rows.len(),
                "the whole history is the source"
            );
            assert!(
                t.history_start_for_test() > 0,
                "only the recent turns are displayed"
            );
        });
        step_frames(cx, main, floating, &transcript, None, 8);
        // A Mono's chat is never evicted, so there is no reload to unpin it.
        assert!(!chat.update(cx, |chat, cx| chat.unload_history(cx)));
        step_frames(cx, main, floating, &transcript, None, 4);
    }
}
