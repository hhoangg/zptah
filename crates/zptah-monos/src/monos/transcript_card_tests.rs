//! Transcript tests that draw the real Mono cards (`cards::launch` and `cards::render`, installed
//! through the `MonoCards` global). They live in the Monos layer because the transcript cannot
//! name it; the helpers come from the transcript's own tests.
use crate::transcript::follow_tests::{bubble_top, render, row};
use crate::transcript::{Body, LaunchView, TranscriptView};
use gpui::{AppContext as _, Bounds, TestAppContext, WindowBounds, WindowOptions, point, px, size};
use monocode_core::tool::{ToolCall, ToolState};
use std::{collections::HashMap, time::Instant};

/// The follow-tests chat window, with the Mono cards installed first.
fn chat(cx: &mut TestAppContext) -> gpui::WindowHandle<TranscriptView> {
    cx.update(super::cards::install);
    crate::transcript::follow_tests::chat(cx)
}

#[gpui::test]
fn a_document_and_final_reply_preserve_position_then_glide_up_without_reversing(
    cx: &mut TestAppContext,
) {
    let window = chat(cx);
    window
        .update(cx, |view, _, cx| {
            view.patch(0, vec![row("user", "Write a document")], cx);
            view.streaming(true, cx);
            view.patch(1, vec![row("assistant", "")], cx);
        })
        .unwrap();
    render(window, cx);
    let before = window
        .update(cx, |view, window, _| {
            view.follow.reset();
            view.entrances.clear();
            bubble_top(window)
        })
        .unwrap();
    window
        .update(cx, |view, _, cx| {
            view.patch(
                2,
                vec![row(
                    "mono-card",
                    r#"{"id":"doc","type":"document","documentId":"d","title":"The document"}"#,
                )],
                cx,
            );
        })
        .unwrap();
    render(window, cx);
    let entering = window
        .update(cx, |view, window, _| {
            assert!(view.follow.offset > 0.);
            bubble_top(window)
        })
        .unwrap();
    assert!(
        (before - entering).abs() < 3.,
        "adding the card starts at the current painted position: {before} -> {entering}"
    );
    window
        .update(cx, |view, _, cx| {
            let reply = "Here is another paragraph about the finished document.\n\n".repeat(100);
            view.patch(3, vec![row("assistant", &reply)], cx);
            view.streaming(false, cx);
            view.entrances.clear();
            view.follow.last_frame = None;
        })
        .unwrap();
    render(window, cx);
    let mut previous = window
        .update(cx, |view, _, _| {
            assert!(
                view.follow.offset > 2000.,
                "keep the full reveal distance even beyond the 80-row measurement window"
            );
            view.follow.offset
        })
        .unwrap();
    for _ in 0..20 {
        window
            .update(cx, |view, _, _| {
                view.follow.last_frame =
                    Some(Instant::now() - std::time::Duration::from_millis(16));
            })
            .unwrap();
        render(window, cx);
        let next = window.update(cx, |view, _, _| view.follow.offset).unwrap();
        assert!(
            next >= 0. && next <= previous,
            "reveal reversed direction: {previous} -> {next}"
        );
        previous = next;
    }
}

#[gpui::test]
fn a_launch_card_marks_a_session_that_runs_in_the_cloud(cx: &mut TestAppContext) {
    use monocode_core::cloud_sessions::{CloudBackendKind, CloudState};
    let window = chat(cx);
    let receipt = |id: i64| {
        let mut tool = ToolCall::new(&format!("launch-{id}"), "exec_command");
        tool.input = serde_json::json!({
            "cmd": "'/Applications/zptah.app/Contents/MacOS/monocode-gpui' app sessions.start --json '{}'"
        })
        .to_string();
        tool.output =
            serde_json::json!({"ok": true, "result": {"sessionId": id, "accepted": true}})
                .to_string();
        tool.state = ToolState::Completed;
        row("tool", &serde_json::to_string(&tool).unwrap())
    };
    let view = |title: &str, cloud| LaunchView {
        title: title.into(),
        state: "done",
        harness: "claude".into(),
        cwd: "/repo".into(),
        cloud,
    };
    window
        .update(cx, |transcript, _, cx| {
            transcript.set_launches(
                HashMap::from([
                    (
                        776,
                        view(
                            "In the cloud",
                            Some(crate::cloud_mark::CloudBadge {
                                kind: CloudBackendKind::Codespaces,
                                instance: "octo-abc".into(),
                                indicator: crate::cloud_mark::indicator(Some(
                                    CloudState::Available,
                                )),
                            }),
                        ),
                    ),
                    (777, view("On this Mac", None)),
                ]),
                cx,
            );
            transcript.patch(
                0,
                vec![
                    row("user", "Start two"),
                    receipt(776),
                    receipt(777),
                    row("assistant", "Started both."),
                ],
                cx,
            );
        })
        .unwrap();
    render(window, cx);
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    assert!(visual.debug_bounds("mono-launch-card-776").is_some());
    assert!(visual.debug_bounds("mono-launch-card-777").is_some());
    assert!(visual.debug_bounds("mono-launch-card-cloud-776").is_some());
    assert!(visual.debug_bounds("mono-launch-card-cloud-777").is_none());
}

#[gpui::test]
fn a_notification_continuing_a_turn_does_not_move_the_chat(cx: &mut TestAppContext) {
    let window = chat(cx);
    let mut tool = ToolCall::new("launch", "exec_command");
    tool.input = serde_json::json!({
        "cmd": "'/Applications/zptah.app/Contents/MacOS/monocode-gpui' app sessions.start --json '{}'"
    }).to_string();
    tool.output =
        serde_json::json!({"ok": true, "result": {"sessionId": 776, "accepted": true}}).to_string();
    tool.state = ToolState::Completed;
    window
        .update(cx, |view, _, cx| {
            view.set_launches(
                HashMap::from([(
                    776,
                    LaunchView {
                        title: "Luna test".into(),
                        state: "done",
                        harness: "codex".into(),
                        cwd: "/repo".into(),
                        cloud: None,
                    },
                )]),
                cx,
            );
            view.patch(
                0,
                vec![
                    row("user", "Wait for Luna"),
                    row("tool", &serde_json::to_string(&tool).unwrap()),
                    row("assistant", "Waiting for Luna's reply."),
                ],
                cx,
            );
        })
        .unwrap();
    render(window, cx);
    let before = gpui::VisualTestContext::from_window(window.into(), cx)
        .debug_bounds("mono-launch-card-776")
        .expect("a native launch receipt renders its session card");
    window
        .update(cx, |view, _, cx| {
            assert_eq!(view.follow.offset, 0.);
            view.streaming(true, cx);
        })
        .unwrap();
    render(window, cx);
    let waiting = gpui::VisualTestContext::from_window(window.into(), cx)
        .debug_bounds("mono-launch-card-776")
        .expect("the card stays visible before the notification prompt is stored");
    assert!((waiting.top() - before.top()).abs() < px(0.25));
    window
        .update(cx, |view, _, cx| {
            view.patch(
                3,
                vec![row("mono-system", "Luna replied"), row("assistant", "")],
                cx,
            );
        })
        .unwrap();
    render(window, cx);
    let notified = gpui::VisualTestContext::from_window(window.into(), cx)
        .debug_bounds("mono-launch-card-776")
        .expect("the session card remains above the notification's reply");
    assert!((notified.top() - before.top()).abs() < px(0.25));
    window.update(cx, |view, _, _| {
        assert!(view.follow.offset.abs() < 0.25,
            "a hidden notification and replacement footer have no new height, but introduced {}px of movement", view.follow.offset);
    }).unwrap();
    window
        .update(cx, |view, _, cx| {
            view.patch(
                4,
                vec![
                    row("assistant", "I'll check the result."),
                    row("tool", "{}"),
                    row("assistant", "Luna is ready for your test."),
                ],
                cx,
            );
            view.streaming(false, cx);
            let launch = view
                .rows
                .iter()
                .position(|row| matches!(row.body, Body::Launch(776)))
                .unwrap();
            let reply = view
                .rows
                .iter()
                .position(|row| row.key.0 == 6 && matches!(row.body, Body::Markdown(_)))
                .unwrap();
            assert!(
                launch < reply,
                "the completion reply follows the original launch card"
            );
            assert_eq!(
                view.rows
                    .iter()
                    .filter(|row| matches!(row.body, Body::Launch(776)))
                    .count(),
                1
            );
            assert!(
                !view
                    .rows
                    .iter()
                    .any(|row| row.key.0 == 4 && matches!(row.body, Body::Markdown(_)))
            );
        })
        .unwrap();
    // Measure the final spacing with the reply entrance settled.
    cx.update(|cx| cx.set_reduce_motion(true));
    render(window, cx);
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    let card = visual.debug_bounds("mono-launch-card-776").unwrap();
    let opening = visual.debug_bounds("mono-prose-2-16").unwrap();
    let answer = visual.debug_bounds("mono-prose-6-16").unwrap();
    let above = card.top() - opening.bottom();
    let below = answer.top() + px(12.) - card.bottom();
    assert_eq!(above, px(12.));
    assert_eq!(below, above, "the card sits equally far from both replies");
}

#[gpui::test]
fn mono_document_and_session_cards_are_one_line_like_react(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.update(super::cards::install);
    let start = serde_json::to_string(&ToolCall {
        id: "t".into(),
        name: "Bash".into(),
        input: r#"{"command":"monocode app sessions.start --json {}"}"#.into(),
        output: r#"{"ok":true,"result":{"sessionId":7,"accepted":true}}"#.into(),
        state: ToolState::Completed,
        panel: None,
        display: None,
    })
    .unwrap();
    let window = cx.update(|cx| {
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(900.), px(600.)),
                ))),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| {
                    let mut view = TranscriptView::new();
                    view.mono_mode("cat", 0xe86b5f, "MonoCat");
                    view.patch(
                        0,
                        vec![
                            row("user", "Start one and write it up"),
                            row("tool", &start),
                            row("assistant", "Started it."),
                            row(
                                "mono-card",
                                r#"{"id":"c","type":"document","documentId":"d","title":"Test Document"}"#,
                            ),
                        ],
                        cx,
                    );
                    view.set_launches(
                        HashMap::from([(
                            7,
                            LaunchView {
                                title: "Fix the composer".into(),
                                state: "working",
                                harness: "codex".into(),
                                cwd: "/tmp/project".into(),
                                cloud: None,
                            },
                        )]),
                        cx,
                    );
                    view
                })
            },
        )
        .unwrap()
    });
    let visual = &mut gpui::VisualTestContext::from_window(window.into(), cx);
    visual.run_until_parked();
    let document = visual.debug_bounds("mono-artifact-card").unwrap();
    let session = visual.debug_bounds("mono-launch-card-7").unwrap();
    // ArtifactCard: min-h-[38px] and w-fit; LaunchedSessionCard: py-1.5
    // around its project chip, both at most 24rem wide.
    assert_eq!(document.size.height, px(38.));
    assert!(document.size.width < px(384.));
    assert_eq!(session.size.height, px(40.));
    assert!(session.size.width <= px(384.));
}
