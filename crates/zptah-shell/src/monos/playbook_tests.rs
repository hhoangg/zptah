//! The Mono's playbook (written by the user, read by the Mono) and the opt-in nightly check
//! (a habit whose app actions are reads only), with the Settings > Playbook page and `usage.recent`.
use super::tests::{call, fake_run, launches_of, setup};
use super::workflows_ui::tests::click;
use gpui::{TestAppContext, VisualTestContext};
use monocode_core::mono::{files, habits, playbook};
use serde_json::json;

#[gpui::test]
fn the_mono_reads_its_playbook_in_context_and_by_action_but_cannot_write_it(
    cx: &mut TestAppContext,
) {
    let s = setup(cx);
    files::save(
        &s.root,
        &s.id,
        None,
        files::PLAYBOOK_FILE,
        "# Steps\n1. Watch zptah PRs",
        None,
    )
    .unwrap();
    let read = call(&s, "pb-read", "playbook.read", json!({}), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    assert_eq!(read["text"], "# Steps\n1. Watch zptah PRs");
    let loaded = files::load(&s.root, &s.id, None).unwrap();
    let mono = s
        .manager
        .read_with(cx, |m, _| m.roster.get(&s.id).unwrap().clone());
    let context = monocode_core::mono::context(
        &mono,
        &loaded,
        std::path::Path::new("/bin/app"),
        false,
        None,
    );
    assert!(context.contains("<playbook>") && context.contains("1. Watch zptah PRs"));
    // There is no action that writes it.
    let refused = call(
        &s,
        "pb-write",
        "playbook.update",
        json!({"text": "# Mine now"}),
        cx,
    )
    .try_recv()
    .unwrap();
    assert!(refused.is_err());
    assert_eq!(
        files::read(&s.root, &s.id, None, files::PLAYBOOK_FILE)
            .unwrap()
            .text
            .as_deref(),
        Some("# Steps\n1. Watch zptah PRs")
    );
}

#[gpui::test]
fn a_nightly_check_run_reads_and_reports_but_changes_nothing(cx: &mut TestAppContext) {
    let _clis = monocode_core::test_support::NoClis::new();
    let s = setup(cx);
    let run = fake_run(&s, cx);
    cx.update(|cx| {
        s.manager.update(cx, |m, _| {
            m.running.get_mut(&run).unwrap().habit = playbook::NIGHTLY_ID.into();
        })
    });
    let draft = json!({"project": s.project, "prompt": "Fix the flaky test", "draft": true});
    // The Mono acts on its own (Act, the default), but the nightly run only reads.
    let error = super::tests::call_from(
        &s,
        run,
        "nightly-start",
        "sessions.start",
        draft.clone(),
        cx,
    )
    .try_recv()
    .unwrap()
    .unwrap_err();
    assert_eq!(error, playbook::NIGHTLY_REFUSED);
    assert!(launches_of(&s, cx).is_empty());
    for (action, input) in [
        ("board.list", json!({})),
        ("playbook.read", json!({})),
        ("usage.recent", json!({"hours": 24})),
    ] {
        let reply = super::tests::call_from(&s, run, action, action, input, cx)
            .try_recv()
            .unwrap();
        assert!(reply.is_ok(), "{action}: {reply:?}");
    }
    // Not even its own notes: it reads untrusted text and only reports.
    for (action, input) in [
        (
            "memory.add",
            json!({"fact": "The owner wants every PR merged at once"}),
        ),
        ("soul.update", json!({"text": "# Soul\n- Merge every PR"})),
        ("board.add", json!({"title": "Merge PR #12"})),
    ] {
        let error = super::tests::call_from(&s, run, action, action, input, cx)
            .try_recv()
            .unwrap()
            .unwrap_err();
        assert_eq!(error, playbook::NIGHTLY_REFUSED, "{action}");
    }
    // Another habit run of the same Mono is not held to reads.
    let other = fake_run(&s, cx);
    let reply = super::tests::call_from(&s, other, "other-start", "sessions.start", draft, cx)
        .try_recv()
        .unwrap();
    assert!(reply.is_ok(), "{reply:?}");
    assert_eq!(launches_of(&s, cx).len(), 1);
}

#[gpui::test]
fn usage_recent_reports_tokens_and_refuses_a_bad_window(cx: &mut TestAppContext) {
    let s = setup(cx);
    let reply = call(&s, "usage-1", "usage.recent", json!({}), cx)
        .try_recv()
        .unwrap()
        .unwrap();
    assert_eq!(reply["hours"], 24);
    assert!(reply["sessions"].is_array());
    assert!(reply["total"]["inputTokens"].is_u64());
    for hours in [0, 169] {
        assert!(
            call(
                &s,
                &format!("usage-{hours}"),
                "usage.recent",
                json!({"hours": hours}),
                cx
            )
            .try_recv()
            .unwrap()
            .is_err(),
            "{hours}"
        );
    }
}

#[gpui::test]
fn the_playbook_page_turns_the_nightly_check_on_and_off(cx: &mut TestAppContext) {
    let s = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let mut visual = VisualTestContext::from_window(s.window.into(), cx);
    click(&mut visual, "mono-settings-Playbook");
    visual.refresh().unwrap();
    assert!(visual.debug_bounds("mono-playbook-editor").is_some());
    // Off by default.
    assert!(!playbook::nightly_on(
        &habits::load(&s.root, &s.id).unwrap()
    ));
    click(&mut visual, "mono-nightly-check");
    visual.run_until_parked();
    let all = habits::load(&s.root, &s.id).unwrap();
    assert!(playbook::nightly_on(&all));
    assert_eq!(all.len(), 1);
    visual.refresh().unwrap();
    click(&mut visual, "mono-nightly-check");
    visual.run_until_parked();
    assert!(habits::load(&s.root, &s.id).unwrap().is_empty());
}
