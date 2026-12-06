//! The Cloud workspaces dialog with `gh` and `sbx` faked: both backends' rows, orphans, the
//! estimated cost, Stop and Delete (a hibernating sandbox included), and a missing `sbx`.
use super::*;
use crate::cloud_mark::Tone;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use monocode_core::{
    cloud_sessions::workspaces::{WorkspaceOverview, WorkspaceState},
    codespaces::GhOutput,
    sandboxes::SbxOutput,
};
use serde_json::Value;
use std::sync::{Arc, Mutex, atomic::Ordering};

pub(crate) use crate::cloud_fixtures::*;

fn open(w: &World, cx: &mut TestAppContext) -> WindowHandle<CloudWorkspacesDialog> {
    let env = Env {
        api: Some(w.api.clone()),
        store: w.store.clone(),
    };
    let project = w.checkout.path();
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), |_, cx| {
            cx.new(|cx| CloudWorkspacesDialog::new(project, "Alpha".into(), env, cx))
        })
        .unwrap()
    });
    cx.run_until_parked();
    window
}

fn view(
    window: &WindowHandle<CloudWorkspacesDialog>,
    cx: &mut TestAppContext,
) -> WorkspaceOverview {
    window
        .read_with(cx, |d, _| d.view().cloned().expect("loaded"))
        .unwrap()
}

fn act(
    window: &WindowHandle<CloudWorkspacesDialog>,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut CloudWorkspacesDialog, &mut Context<CloudWorkspacesDialog>),
) {
    window.update(cx, |d, _, cx| f(d, cx)).unwrap();
    cx.run_until_parked();
}

/// Everything the dialog emitted, in order.
fn record(
    window: &WindowHandle<CloudWorkspacesDialog>,
    cx: &mut TestAppContext,
) -> Arc<Mutex<Vec<String>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let entity = window.entity(cx).unwrap();
    cx.update(|cx| {
        cx.subscribe(&entity, move |_, event: &Event, _| {
            log.lock().unwrap().push(match event {
                Event::Close => "close".to_owned(),
                Event::Act {
                    target,
                    action,
                    confirmed,
                    acknowledged,
                } => format!(
                    "act {action:?} {} {confirmed:?} ack={acknowledged}",
                    target.cloud.name
                ),
                Event::Stopped(cloud) => format!("stopped {}", cloud.name),
                Event::Deleted { cloud, removed } => format!("deleted {} {removed:?}", cloud.name),
            })
        })
        .detach();
    });
    seen
}

fn draw(
    window: &WindowHandle<CloudWorkspacesDialog>,
    cx: &mut TestAppContext,
) -> VisualTestContext {
    let mut visual = VisualTestContext::from_window((*window).into(), cx);
    visual.refresh().unwrap();
    visual.run_until_parked();
    visual
}

/// `debug_bounds` of a selector built at run time.
fn bounds(visual: &mut VisualTestContext, selector: &str) -> Option<gpui::Bounds<gpui::Pixels>> {
    visual.debug_bounds(Box::leak(selector.to_owned().into_boxed_str()))
}

// ---------------------------------------------------------------------------- tests

#[gpui::test]
fn it_lists_a_row_per_workspace_of_both_backends_and_highlights_orphans(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let loaded = view(&window, cx);
    assert_eq!(loaded.rows.len(), 4, "{:?}", loaded.rows);
    assert_eq!(loaded.repo.as_deref(), Some("acme/alpha"));

    let mut visual = draw(&window, cx);
    for name in [USED, LOST, SBX_USED, SBX_LOST] {
        for part in ["row", "state", "cost"] {
            let selector = format!("cloud-ws-{part}-{name}");
            assert!(bounds(&mut visual, &selector).is_some(), "{selector}");
        }
    }
    // Only a workspace nobody uses is marked as an orphan.
    assert!(bounds(&mut visual, &format!("cloud-ws-orphan-{LOST}")).is_some());
    assert!(bounds(&mut visual, &format!("cloud-ws-orphan-{SBX_LOST}")).is_some());
    assert!(bounds(&mut visual, &format!("cloud-ws-orphan-{USED}")).is_none());
    assert!(bounds(&mut visual, &format!("cloud-ws-orphan-{SBX_USED}")).is_none());
    // Open in browser exists for the codespaces only.
    assert!(bounds(&mut visual, &format!("cloud-ws-browser-{USED}")).is_some());
    assert!(bounds(&mut visual, &format!("cloud-ws-browser-{SBX_USED}")).is_none());
    assert!(bounds(&mut visual, "cloud-workspaces-summary").is_some());
    assert!(bounds(&mut visual, "cloud-workspaces-estimate").is_some());
}

#[gpui::test]
fn the_rows_carry_the_state_the_age_the_sessions_and_the_estimated_cost(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let loaded = view(&window, cx);
    let row = |name: &str| loaded.rows.iter().find(|r| r.cloud.name == name).unwrap();

    let used = row(USED);
    assert_eq!(used.state, WorkspaceState::Running);
    assert_eq!(
        model::detail_line(used),
        "fix/login \u{b7} basicLinux32gb \u{b7} 2 cores"
    );
    assert_eq!(
        model::age_line(used, loaded.loaded_ms)
            .unwrap()
            .split(" \u{b7} ")
            .next(),
        Some("Created 3h 0m ago")
    );
    assert_eq!(model::uses_line(used).1, model::Use::Sessions);
    // 3 h x 2 cores x $0.09
    assert_eq!(
        model::cost_line(used),
        "Est. \u{2248} $0.54 so far (at most 3h 0m running) \u{b7} \u{2248} $0.18/h while it runs"
    );

    let sandbox = row(SBX_USED);
    assert_eq!(model::detail_line(sandbox), "Medium \u{b7} 4 vCPU / 8g");
    // 2 h x $0.28
    assert_eq!(
        model::cost_line(sandbox),
        "Est. \u{2248} $0.56 so far (at most 2h 0m running) \u{b7} \u{2248} $0.28/h while it runs"
    );

    let lost = row(LOST);
    assert_eq!(lost.state, WorkspaceState::Stopped);
    assert_eq!(model::uses_line(lost).1, model::Use::Orphan);
    assert_eq!(
        model::cost_line(lost),
        "Est. Not running, so no compute cost \u{b7} \u{2248} $0.36/h when it runs \u{b7} storage may still be billed"
    );

    let hibernating = row(SBX_LOST);
    assert_eq!(hibernating.state, WorkspaceState::Hibernating);
    assert_eq!(model::state_tone(hibernating.state), Tone::Busy);
    let sum = model::summary(&loaded);
    assert_eq!((sum.total, sum.running, sum.orphans), (4, 3, 2));
    // used codespace 0.18 + used sandbox 0.28 + hibernating Small 0.14
    assert!((sum.burn - 0.60).abs() < 1e-9, "{}", sum.burn);
    assert_eq!(
        model::summary_line(&sum),
        "4 workspaces \u{b7} 3 running \u{b7} est. $0.60/h while they run \u{b7} 2 with no session"
    );
}

#[gpui::test]
fn opening_only_reads_and_reopening_within_the_cache_asks_nobody(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    draw(&window, cx);
    assert_eq!(w.sbx.verbs(), ["ls"]);
    assert_eq!(w.gh.count("codespace list"), 1);
    assert_eq!(
        w.gh.count("codespace stop") + w.gh.count("codespace delete"),
        0
    );
    // A second dialog opened soon after reads the cache.
    let second = open(&w, cx);
    assert_eq!(view(&second, cx).rows.len(), 4);
    assert_eq!((w.sbx.verbs().len(), w.gh.count("codespace list")), (1, 1));
    // Refresh asks again, and keeps the rows while it runs.
    act(&second, cx, |d, cx| d.refresh(cx));
    assert_eq!((w.sbx.verbs().len(), w.gh.count("codespace list")), (2, 2));
    assert!(!second.read_with(cx, |d, _| d.is_loading()).unwrap());
}

#[gpui::test]
fn without_sbx_the_codespaces_still_list_and_the_notice_says_why(cx: &mut TestAppContext) {
    let w = world();
    *w.sbx.ls_reply.lock().unwrap() =
        Some(Err("Docker Sandboxes CLI (sbx) is not installed".into()));
    let window = open(&w, cx);
    let loaded = view(&window, cx);
    assert_eq!(loaded.rows.len(), 2);
    let notes = model::notices(&loaded);
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].id, "cloud-workspaces-sbx");
    assert!(notes[0].text.contains("sbx") && notes[0].text.contains("not installed"));
    assert!(!notes[0].problem, "a missing optional CLI is not an alert");
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, "cloud-workspaces-sbx").is_some());
    assert!(bounds(&mut visual, &format!("cloud-ws-row-{USED}")).is_some());
    assert!(bounds(&mut visual, &format!("cloud-ws-row-{SBX_USED}")).is_none());
}

#[gpui::test]
fn a_signed_out_sbx_and_gh_name_the_command_that_fixes_them(cx: &mut TestAppContext) {
    let w = world();
    *w.sbx.ls_reply.lock().unwrap() = Some(Ok(SbxOutput {
        success: false,
        stdout: String::new(),
        stderr: "not logged in: run `sbx login`".into(),
    }));
    *w.gh.auth.lock().unwrap() = Ok(GhOutput {
        success: false,
        stdout: String::new(),
        stderr: "You are not logged into any GitHub hosts.".into(),
    });
    let window = open(&w, cx);
    let loaded = view(&window, cx);
    assert!(loaded.rows.is_empty());
    assert_eq!(
        w.gh.count("codespace list"),
        0,
        "never list while signed out"
    );
    let notes = model::notices(&loaded);
    let fixes: Vec<_> = notes.iter().map(|n| n.fix.as_deref()).collect();
    assert_eq!(fixes, [Some("gh auth login"), Some("sbx login")]);
    assert!(notes.iter().all(|n| n.problem));
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, "cloud-workspaces-gh").is_some());
    assert!(bounds(&mut visual, "cloud-workspaces-sbx").is_some());
    assert!(bounds(&mut visual, "cloud-workspaces-summary").is_some());
}

#[gpui::test]
fn stop_goes_through_the_app_api_and_the_row_is_read_again(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let events = record(&window, cx);
    act(&window, cx, |d, cx| {
        d.run(
            target(CloudRef::codespace(USED)),
            Action::Stop,
            vec![],
            false,
            LiveBusy::default(),
            cx,
        )
    });
    assert_eq!(w.gh.count("codespace stop -c octo-used"), 1);
    assert_eq!(*events.lock().unwrap(), ["stopped octo-used"]);
    // The list was read again (the stop forgot the cached one).
    assert_eq!(w.gh.count("codespace list"), 2);

    act(&window, cx, |d, cx| {
        d.run(
            target(CloudRef::sandbox(SBX_USED)),
            Action::Stop,
            vec![],
            false,
            LiveBusy::default(),
            cx,
        )
    });
    assert!(w.sbx.verbs().contains(&"stop".to_owned()));
}

#[gpui::test]
fn stop_is_offered_only_for_a_workspace_that_is_up(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let loaded = view(&window, cx);
    for (name, stop) in [
        (USED, true),
        (SBX_USED, true),
        (LOST, false),
        (SBX_LOST, false),
    ] {
        let row = loaded.rows.iter().find(|r| r.cloud.name == name).unwrap();
        let offers = model::offers(row);
        assert_eq!(offers.stop, stop, "{name}");
        assert!(offers.delete, "{name}");
        assert_eq!(offers.browser, row.has_web, "{name}");
    }
}

/// Presses the control `selector` and lets what it starts finish.
fn click(visual: &mut VisualTestContext, selector: &str) {
    let at = bounds(visual, selector)
        .unwrap_or_else(|| panic!("no {selector}"))
        .center();
    visual.simulate_click(at, Default::default());
    visual.run_until_parked();
}

/// What the Delete confirmation of `cloud` shows now, as the dialog read it.
fn prompt_of(
    window: &WindowHandle<CloudWorkspacesDialog>,
    cx: &mut TestAppContext,
    cloud: &CloudRef,
) -> Vec<String> {
    let loaded = view(window, cx);
    let row = loaded
        .rows
        .iter()
        .find(|r| &r.cloud == cloud)
        .unwrap()
        .clone();
    window
        .read_with(cx, |d, _| {
            model::delete_prompt(&row, d.preview().expect("the workspace was read"))
        })
        .unwrap()
}

#[gpui::test]
fn delete_reads_what_would_be_lost_asks_first_and_sends_back_what_was_shown(
    cx: &mut TestAppContext,
) {
    let w = world();
    // The codespace holds uncommitted changes GitHub reports.
    w.gh.git.lock().unwrap().insert(USED.into(), (true, false));
    let window = open(&w, cx);
    let events = record(&window, cx);
    let used = target(CloudRef::codespace(USED));
    act(&window, cx, |d, cx| d.ask_to_delete(&used, cx));
    assert!(
        window
            .read_with(cx, |d, _| d.asks_to_delete(&used))
            .unwrap()
    );
    assert_eq!(
        w.gh.count("codespace view -c octo-used --json gitStatus"),
        1,
        "the workspace was asked"
    );
    assert_eq!(w.gh.count("codespace delete"), 0, "asking deletes nothing");

    let prompt = prompt_of(&window, cx, &used.cloud);
    assert!(prompt[0].contains("cannot be undone") && prompt[0].contains("codespace"));
    assert!(
        prompt
            .iter()
            .any(|l| l.contains("1 zptah session on it will be removed"))
    );
    assert!(prompt.iter().any(|l| l == "What would be lost:"));
    assert!(
        prompt
            .iter()
            .any(|l| l.contains("changes that were not committed"))
    );

    // Delete is not armed until the user says they understood what is lost.
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, &format!("cloud-ws-confirm-{USED}")).is_some());
    assert!(bounds(&mut visual, &format!("cloud-ws-acknowledge-{USED}")).is_some());
    click(&mut visual, &format!("cloud-ws-confirm-delete-{USED}"));
    assert!(
        events.lock().unwrap().is_empty(),
        "a disarmed Delete does nothing"
    );
    click(&mut visual, &format!("cloud-ws-acknowledge-{USED}"));
    assert!(window.read_with(&visual, |d, _| d.acknowledged()).unwrap());
    click(&mut visual, &format!("cloud-ws-confirm-delete-{USED}"));
    // What the user was shown travels with the confirmation.
    assert_eq!(
        *events.lock().unwrap(),
        ["act Delete octo-used [\"It has changes that were not committed.\"] ack=true"]
    );
    assert_eq!(
        w.gh.count("codespace delete"),
        0,
        "the shell runs it, not the dialog"
    );
}

#[gpui::test]
fn escape_leaves_the_confirmation_and_deletes_nothing(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let events = record(&window, cx);
    let used = target(CloudRef::codespace(USED));
    act(&window, cx, |d, cx| d.ask_to_delete(&used, cx));
    act(&window, cx, |d, cx| {
        assert!(d.cancel_confirm(cx));
        assert!(!d.cancel_confirm(cx));
    });
    assert!(
        !window
            .read_with(cx, |d, _| d.asks_to_delete(&used))
            .unwrap()
    );
    assert_eq!(w.gh.count("codespace delete"), 0);
    assert!(events.lock().unwrap().is_empty());
}

#[gpui::test]
fn a_clean_codespace_of_this_app_needs_no_acknowledgement_but_a_sandbox_always_does(
    cx: &mut TestAppContext,
) {
    let w = world();
    let window = open(&w, cx);
    let events = record(&window, cx);
    let used = target(CloudRef::codespace(USED));
    act(&window, cx, |d, cx| d.ask_to_delete(&used, cx));
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, &format!("cloud-ws-acknowledge-{USED}")).is_none());
    click(&mut visual, &format!("cloud-ws-confirm-delete-{USED}"));
    assert_eq!(
        *events.lock().unwrap(),
        ["act Delete octo-used [] ack=false"]
    );

    // A sandbox cannot be read without starting it: the user has to say they understood.
    let sandbox = target(CloudRef::sandbox(SBX_USED));
    act(&window, cx, |d, cx| {
        d.cancel_confirm(cx);
        d.ask_to_delete(&sandbox, cx)
    });
    let prompt = prompt_of(&window, cx, &sandbox.cloud);
    assert!(
        prompt
            .iter()
            .any(|l| l.contains("cannot look inside a sandbox")),
        "{prompt:?}"
    );
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, &format!("cloud-ws-acknowledge-{SBX_USED}")).is_some());
    events.lock().unwrap().clear();
    click(&mut visual, &format!("cloud-ws-confirm-delete-{SBX_USED}"));
    assert!(events.lock().unwrap().is_empty());
    click(&mut visual, &format!("cloud-ws-acknowledge-{SBX_USED}"));
    click(&mut visual, &format!("cloud-ws-confirm-delete-{SBX_USED}"));
    assert_eq!(
        *events.lock().unwrap(),
        [format!("act Delete {SBX_USED} [] ack=true")]
    );
    assert!(
        w.sbx.verbs().iter().all(|v| v == "ls"),
        "nothing was started"
    );
}

#[gpui::test]
fn a_workspace_this_app_did_not_create_is_not_an_orphan_and_deleting_it_is_guarded(
    cx: &mut TestAppContext,
) {
    const BY_HAND: &str = "octo-by-hand";
    const ELSEWHERE: &str = "monoptah-elsewhere-999999";
    let w = world();
    let mut list: Vec<Value> = serde_json::from_str(&w.gh.list.lock().unwrap()).unwrap();
    list.push(codespace(
        BY_HAND,
        "basicLinux32gb",
        "Available",
        hours_ago(5.0),
    ));
    *w.gh.list.lock().unwrap() = Value::Array(list).to_string();
    w.sbx.boxes.lock().unwrap().push(Bx {
        id: "sbx_other",
        name: ELSEWHERE,
        state: "running".into(),
        cpus: 2,
        memory_mib: 4096,
        created: hours_ago(1.0),
    });
    let window = open(&w, cx);
    let events = record(&window, cx);
    let loaded = view(&window, cx);
    for name in [BY_HAND, ELSEWHERE] {
        let row = loaded.rows.iter().find(|r| r.cloud.name == name).unwrap();
        assert!(!row.ours && !row.orphan(), "{name}");
        let (text, usage) = model::uses_line(row);
        assert_eq!(usage, model::Use::Foreign);
        assert!(text.starts_with("Not created by this app"), "{text}");
    }
    let sum = model::summary(&loaded);
    assert_eq!((sum.orphans, sum.foreign), (2, 2));
    assert!(model::summary_line(&sum).ends_with("2 not created by this app"));
    let mut visual = draw(&window, cx);
    for name in [BY_HAND, ELSEWHERE] {
        assert!(bounds(&mut visual, &format!("cloud-ws-foreign-{name}")).is_some());
        assert!(bounds(&mut visual, &format!("cloud-ws-orphan-{name}")).is_none());
    }

    // Delete says it is not this app's, and nothing happens until the user acknowledges it,
    // although nothing is known to be lost.
    let hand = target(CloudRef::codespace(BY_HAND));
    act(&window, cx, |d, cx| d.ask_to_delete(&hand, cx));
    let prompt = prompt_of(&window, cx, &hand.cloud);
    assert!(
        prompt[0].starts_with("zptah did not create") && prompt[0].contains(BY_HAND),
        "{prompt:?}"
    );
    assert!(prompt.iter().any(|l| l.contains("cannot see who uses it")));
    let mut visual = draw(&window, cx);
    click(&mut visual, &format!("cloud-ws-confirm-delete-{BY_HAND}"));
    assert!(events.lock().unwrap().is_empty());
    let label = window
        .read_with(&visual, |d, _| {
            model::acknowledgement_label(&view_row(d, BY_HAND), d.preview().expect("read"))
        })
        .unwrap();
    assert!(label.contains("not zptah"), "{label}");
    click(&mut visual, &format!("cloud-ws-acknowledge-{BY_HAND}"));
    click(&mut visual, &format!("cloud-ws-confirm-delete-{BY_HAND}"));
    assert_eq!(
        *events.lock().unwrap(),
        [format!("act Delete {BY_HAND} [] ack=true")]
    );
}

fn view_row(d: &CloudWorkspacesDialog, name: &str) -> WorkspaceRow {
    d.view()
        .unwrap()
        .rows
        .iter()
        .find(|r| r.cloud.name == name)
        .unwrap()
        .clone()
}

#[gpui::test]
fn delete_is_not_offered_when_what_would_be_lost_cannot_be_read(cx: &mut TestAppContext) {
    let w = world();
    w.gh.git_fails.store(true, Ordering::Relaxed);
    let window = open(&w, cx);
    let events = record(&window, cx);
    let used = target(CloudRef::codespace(USED));
    act(&window, cx, |d, cx| d.ask_to_delete(&used, cx));
    assert!(window.read_with(cx, |d, _| d.preview().is_none()).unwrap());
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, &format!("cloud-ws-preview-error-{USED}")).is_some());
    click(&mut visual, &format!("cloud-ws-confirm-delete-{USED}"));
    assert!(events.lock().unwrap().is_empty());
    assert_eq!(w.gh.count("codespace delete"), 0);
}

#[gpui::test]
fn a_session_moved_into_the_workspace_blocks_the_delete_in_the_dialog(cx: &mut TestAppContext) {
    use monocode_core::store::{CloudLocation, SessionLocation};
    let w = world();
    {
        let store = w.store.lock().unwrap();
        let local = store.create("claude", &w.checkout.path()).unwrap();
        store
            .set_cloud_location(
                local.id,
                &SessionLocation::Cloud(CloudLocation {
                    cloud: CloudRef::codespace(LOST),
                    environment_id: "env-moved".into(),
                    project_id: "p".into(),
                    host_session_id: "host-1".into(),
                    remote_cwd: "/workspaces/alpha".into(),
                    local_cwd: w.checkout.path(),
                    moved_at_row: 0,
                    pushed_branch: None,
                }),
            )
            .unwrap();
    }
    let window = open(&w, cx);
    let events = record(&window, cx);
    let loaded = view(&window, cx);
    let lost = loaded.rows.iter().find(|r| r.cloud.name == LOST).unwrap();
    assert!(!lost.orphan(), "a moved conversation uses it");
    assert!(lost.sessions.iter().any(|s| s.moved));
    let lost = target(CloudRef::codespace(LOST));
    act(&window, cx, |d, cx| d.ask_to_delete(&lost, cx));
    let prompt = prompt_of(&window, cx, &lost.cloud);
    assert!(
        prompt
            .iter()
            .any(|l| l.starts_with("Delete is refused:") && l.contains("moved into it")),
        "{prompt:?}"
    );
    let mut visual = draw(&window, cx);
    click(&mut visual, &format!("cloud-ws-confirm-delete-{LOST}"));
    assert!(events.lock().unwrap().is_empty(), "never armed");
}

#[gpui::test]
fn work_that_appeared_after_the_confirmation_refuses_the_delete_and_the_row_says_so(
    cx: &mut TestAppContext,
) {
    let w = world();
    let window = open(&w, cx);
    let used = target(CloudRef::codespace(USED));
    act(&window, cx, |d, cx| d.ask_to_delete(&used, cx));
    let confirmed = window
        .read_with(cx, |d, _| d.confirmed_lines())
        .unwrap()
        .expect("clean: armed at once");
    assert!(confirmed.is_empty());
    // Uncommitted work appears while the confirmation is open.
    w.gh.git.lock().unwrap().insert(USED.into(), (true, false));
    act(&window, cx, |d, cx| {
        d.run(
            used.clone(),
            Action::Delete,
            confirmed,
            false,
            LiveBusy::default(),
            cx,
        )
    });
    assert_eq!(w.gh.count("codespace delete"), 0);
    let error = window
        .read_with(cx, |d, _| d.error_of(&used).map(str::to_owned))
        .unwrap()
        .expect("the refusal is shown on the row");
    assert!(
        error.contains("not shown") && error.contains("not committed"),
        "{error}"
    );
}

#[gpui::test]
fn the_dialog_cannot_be_closed_while_a_delete_runs(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let events = record(&window, cx);
    let mut visual = draw(&window, cx);
    window
        .update(&mut visual, |d, window, cx| {
            window.focus(&d.focus.clone(), cx);
            d.run(
                target(CloudRef::codespace(USED)),
                Action::Delete,
                vec![],
                false,
                LiveBusy::default(),
                cx,
            );
            assert!(d.working());
        })
        .unwrap();
    // The delete is still running: Escape does not close the dialog.
    visual.simulate_keystrokes("escape");
    assert!(
        !events.lock().unwrap().contains(&"close".to_owned()),
        "{:?}",
        events.lock().unwrap()
    );
    visual.run_until_parked();
    assert_eq!(
        *events.lock().unwrap(),
        [format!("deleted {USED} [{}]", w.used_session)]
    );
    // Done: Escape closes it again.
    assert!(!window.read_with(&visual, |d, _| d.working()).unwrap());
    visual.simulate_keystrokes("escape");
    assert!(events.lock().unwrap().contains(&"close".to_owned()));
}

#[gpui::test]
fn deleting_a_codespace_forgets_its_sessions_and_reports_their_ids(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let events = record(&window, cx);
    act(&window, cx, |d, cx| {
        d.run(
            target(CloudRef::codespace(USED)),
            Action::Delete,
            vec![],
            false,
            LiveBusy::default(),
            cx,
        )
    });
    assert_eq!(w.gh.count("codespace delete -c octo-used --force"), 1);
    assert_eq!(
        *events.lock().unwrap(),
        [format!("deleted octo-used [{}]", w.used_session)]
    );
    // The session is gone from the store like after any delete, and the row from the list.
    assert!(
        w.store
            .lock()
            .unwrap()
            .remote_session(w.used_session)
            .unwrap()
            .is_none()
    );
    let loaded = view(&window, cx);
    assert!(
        loaded.rows.iter().all(|r| r.cloud.name != USED),
        "{:?}",
        loaded.rows
    );
}

#[gpui::test]
fn deleting_a_running_sandbox_stops_it_first(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let events = record(&window, cx);
    act(&window, cx, |d, cx| {
        d.run(
            target(CloudRef::sandbox(SBX_USED)),
            Action::Delete,
            vec![],
            false,
            LiveBusy::default(),
            cx,
        )
    });
    let verbs = w.sbx.verbs();
    let stop = verbs.iter().position(|v| v == "stop").expect("stopped");
    let rm = verbs.iter().position(|v| v == "rm").expect("removed");
    assert!(stop < rm, "{verbs:?}");
    assert!(w.sbx.gone("sbx_001a"));
    assert_eq!(
        *events.lock().unwrap(),
        [format!("deleted {SBX_USED} [{}]", w.sandbox_session)]
    );
}

#[gpui::test]
fn a_hibernating_sandbox_can_be_deleted_once_it_has_stopped(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let events = record(&window, cx);
    // It is not offered Stop, but Delete waits for it to be stopped and then removes it.
    let hibernating = CloudRef::sandbox(SBX_LOST);
    // Its archived session goes with it.
    let archived = w.api.cloud().session_ids_on(&hibernating);
    assert_eq!(archived.len(), 1);
    let loaded = view(&window, cx);
    let row = loaded.rows.iter().find(|r| r.cloud == hibernating).unwrap();
    assert!(!model::offers(row).stop && model::offers(row).delete);
    act(&window, cx, |d, cx| {
        d.run(
            target(hibernating.clone()),
            Action::Delete,
            vec![],
            false,
            LiveBusy::default(),
            cx,
        )
    });
    assert!(w.sbx.gone("sbx_001b"));
    assert!(
        !w.sbx.verbs().contains(&"stop".to_owned()),
        "already going down"
    );
    assert_eq!(
        *events.lock().unwrap(),
        [format!("deleted {SBX_LOST} {archived:?}")]
    );
}

#[gpui::test]
fn a_working_session_blocks_the_delete_and_the_row_says_so(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    let events = record(&window, cx);
    let busy = LiveBusy {
        sessions: [w.used_session].into(),
        ..LiveBusy::default()
    };
    act(&window, cx, |d, cx| {
        d.run(
            target(CloudRef::codespace(USED)),
            Action::Delete,
            vec![],
            false,
            busy,
            cx,
        )
    });
    assert_eq!(w.gh.count("codespace delete"), 0);
    assert!(events.lock().unwrap().is_empty());
    let error = window
        .read_with(cx, |d, _| {
            d.error_of(&target(CloudRef::codespace(USED)))
                .map(str::to_owned)
        })
        .unwrap()
        .expect("the refusal is shown on the row");
    assert!(error.contains("sessions are working on it"), "{error}");
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, &format!("cloud-ws-error-{USED}")).is_some());
    // The session and the workspace are untouched.
    assert!(
        w.store
            .lock()
            .unwrap()
            .remote_session(w.used_session)
            .unwrap()
            .is_some()
    );
}

#[gpui::test]
fn a_docker_account_that_cannot_be_listed_is_named_in_its_notice(_cx: &mut TestAppContext) {
    use monocode_core::{cloud_sessions::workspaces::SandboxProblem, sandboxes::Prerequisites};
    let overview = WorkspaceOverview {
        project: "/p".into(),
        repo: None,
        loaded_ms: 0,
        rows: vec![],
        gh: None,
        codespaces_error: None,
        sandbox_problems: vec![SandboxProblem {
            account: Some("Docker account octo".into()),
            problem: Prerequisites::DockerAccount(
                "Docker rejected the token. Choose another in Cloud settings.".into(),
            ),
        }],
        stop_unread: vec![],
    };
    let notes = model::notices(&overview);
    let sbx = notes
        .iter()
        .find(|n| n.id == "cloud-workspaces-sbx")
        .unwrap();
    assert!(sbx.text.contains("for Docker account octo"), "{}", sbx.text);
    assert!(sbx.problem && sbx.fix.is_none(), "not `sbx login`");
}

#[gpui::test]
fn the_estimate_helpers_read_as_the_dialog_words_them(_cx: &mut TestAppContext) {
    assert_eq!(model::age_text(45), "45s");
    assert_eq!(model::age_text(12 * 60), "12m");
    assert_eq!(model::age_text(3 * 3600 + 12 * 60), "3h 12m");
    assert_eq!(model::age_text(2 * 86_400 + 4 * 3600), "2d 4h");
    assert_eq!(model::money(0.0), "<$0.01");
    assert_eq!(model::money(0.56), "$0.56");
    assert_eq!(model::money(1234.4), "$1234");
    assert!(model::ESTIMATE_NOTE.contains("estimates"));
    assert_eq!(
        model::summary_line(&model::Summary::default()),
        model::NO_WORKSPACES
    );
}

#[gpui::test]
fn stop_asks_first_when_a_session_works_on_the_row_or_the_workspace_is_not_ours(
    cx: &mut TestAppContext,
) {
    const BY_HAND: &str = "octo-by-hand";
    let w = world();
    let mut list: Vec<Value> = serde_json::from_str(&w.gh.list.lock().unwrap()).unwrap();
    list.push(codespace(
        BY_HAND,
        "basicLinux32gb",
        "Available",
        hours_ago(5.0),
    ));
    *w.gh.list.lock().unwrap() = Value::Array(list).to_string();
    let window = open(&w, cx);
    let events = record(&window, cx);
    let loaded = view(&window, cx);
    let row = |name: &str| loaded.rows.iter().find(|r| r.cloud.name == name).unwrap();

    // The rule: ours and idle stops at once; a working session or a foreign workspace asks.
    assert!(!model::stop_asks(row(USED)));
    let mut working = row(USED).clone();
    working.sessions[0].busy = true;
    assert!(model::stop_asks(&working));
    assert!(model::stop_asks(row(BY_HAND)));
    let prompt = model::stop_prompt(&working);
    assert!(
        prompt
            .iter()
            .any(|l| l.contains("working on it right now") && l.contains("interrupts that turn")),
        "{prompt:?}"
    );
    let prompt = model::stop_prompt(row(BY_HAND));
    assert!(
        prompt[0].starts_with("zptah did not create") && prompt[0].contains(BY_HAND),
        "{prompt:?}"
    );
    assert!(prompt.last().unwrap().starts_with("Stop codespace"));

    // A workspace of this app that nothing works on stops with one click.
    let mut visual = draw(&window, cx);
    click(&mut visual, &format!("cloud-ws-stop-{USED}"));
    assert_eq!(*events.lock().unwrap(), ["act Stop octo-used [] ack=false"]);
    events.lock().unwrap().clear();

    // A foreign one asks: the click emits nothing until the user confirms.
    let hand = target(CloudRef::codespace(BY_HAND));
    click(&mut visual, &format!("cloud-ws-stop-{BY_HAND}"));
    assert!(events.lock().unwrap().is_empty(), "asked, did not act");
    assert!(
        window
            .read_with(&visual, |d, _| d.asks_to_stop(&hand))
            .unwrap()
    );
    assert!(bounds(&mut visual, &format!("cloud-ws-confirm-stop-{BY_HAND}")).is_some());
    // Cancel leaves it as it was (and Escape does the same).
    click(&mut visual, &format!("cloud-ws-cancel-stop-{BY_HAND}"));
    assert!(
        !window
            .read_with(&visual, |d, _| d.asks_to_stop(&hand))
            .unwrap()
    );
    assert!(events.lock().unwrap().is_empty());
    click(&mut visual, &format!("cloud-ws-stop-{BY_HAND}"));
    act(&window, cx, |d, cx| assert!(d.cancel_confirm(cx)));
    assert!(!window.read_with(cx, |d, _| d.asks_to_stop(&hand)).unwrap());
    // Confirmed, it acts.
    let mut visual = draw(&window, cx);
    click(&mut visual, &format!("cloud-ws-stop-{BY_HAND}"));
    click(
        &mut visual,
        &format!("cloud-ws-confirm-stop-button-{BY_HAND}"),
    );
    assert_eq!(
        *events.lock().unwrap(),
        ["act Stop octo-by-hand [] ack=false"]
    );
    assert_eq!(w.gh.count("codespace stop"), 0, "the shell runs it");
}

#[gpui::test]
fn the_warning_of_a_stop_is_shown_not_dropped(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    // The shell says a session of the workspace is mid-turn: the stop goes on and warns.
    let busy = LiveBusy {
        sessions: [w.used_session].into(),
        ..LiveBusy::default()
    };
    act(&window, cx, |d, cx| {
        d.run(
            target(CloudRef::codespace(USED)),
            Action::Stop,
            vec![],
            false,
            busy,
            cx,
        )
    });
    assert_eq!(w.gh.count("codespace stop -c octo-used"), 1);
    let warnings = window.read_with(cx, |d, _| d.warnings()).unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].starts_with(
            "octo-used: Sessions that were working on this codespace were interrupted"
        ),
        "{warnings:?}"
    );
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, "cloud-ws-warning-0").is_some());
    // The next action on the same workspace clears it.
    act(&window, cx, |d, cx| {
        d.run(
            target(CloudRef::codespace(USED)),
            Action::Stop,
            vec![],
            false,
            LiveBusy::default(),
            cx,
        )
    });
    assert!(
        window
            .read_with(cx, |d, _| d.warnings().is_empty())
            .unwrap()
    );
}

#[gpui::test]
fn deleting_a_workspace_this_app_did_not_create_needs_the_acknowledgement_in_the_call_too(
    cx: &mut TestAppContext,
) {
    const BY_HAND: &str = "octo-by-hand";
    let w = world();
    let mut list: Vec<Value> = serde_json::from_str(&w.gh.list.lock().unwrap()).unwrap();
    list.push(codespace(
        BY_HAND,
        "basicLinux32gb",
        "Available",
        hours_ago(5.0),
    ));
    *w.gh.list.lock().unwrap() = Value::Array(list).to_string();
    let window = open(&w, cx);
    let hand = target(CloudRef::codespace(BY_HAND));
    // `confirmed: []` without the acknowledgement (a caller that skipped the dialog's checkbox).
    act(&window, cx, |d, cx| {
        d.run(
            hand.clone(),
            Action::Delete,
            vec![],
            false,
            LiveBusy::default(),
            cx,
        )
    });
    assert_eq!(w.gh.count("codespace delete"), 0);
    let error = window
        .read_with(cx, |d, _| d.error_of(&hand).map(str::to_owned))
        .unwrap()
        .expect("the refusal is shown on the row");
    assert!(error.contains("did not create"), "{error}");
    act(&window, cx, |d, cx| {
        d.run(
            hand.clone(),
            Action::Delete,
            vec![],
            true,
            LiveBusy::default(),
            cx,
        )
    });
    assert_eq!(w.gh.count("codespace delete -c octo-by-hand --force"), 1);
}

#[gpui::test]
fn the_delete_prompt_of_a_codespace_says_the_git_state_is_as_github_last_reported(
    cx: &mut TestAppContext,
) {
    let w = world();
    let window = open(&w, cx);
    let used = target(CloudRef::codespace(USED));
    act(&window, cx, |d, cx| d.ask_to_delete(&used, cx));
    // A clean report is still only GitHub's last word.
    let prompt = prompt_of(&window, cx, &used.cloud);
    assert!(
        prompt
            .iter()
            .any(|l| l.contains("as GitHub last reported it")),
        "{prompt:?}"
    );
    // A sandbox has no git state to report, so it does not say so.
    let sandbox = target(CloudRef::sandbox(SBX_USED));
    act(&window, cx, |d, cx| d.ask_to_delete(&sandbox, cx));
    let prompt = prompt_of(&window, cx, &sandbox.cloud);
    assert!(!prompt.iter().any(|l| l.contains("GitHub")), "{prompt:?}");
}

#[gpui::test]
fn a_refresh_asked_for_while_a_load_runs_is_kept_and_read_after_it(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    assert_eq!(w.gh.count("codespace list"), 1);
    // An action finished while a load was in flight: two refreshes in a row.
    act(&window, cx, |d, cx| {
        d.refresh(cx);
        assert!(d.is_loading());
        d.refresh(cx);
    });
    // The first (stale) result was dropped for a second read, not shown and then left alone.
    assert_eq!(w.gh.count("codespace list"), 3);
    assert!(!window.read_with(cx, |d, _| d.is_loading()).unwrap());
    assert!(window.read_with(cx, |d, _| d.view().is_some()).unwrap());
}

// --------------------------------------------------- a Stop is followed and its result told

fn ls_calls(w: &World) -> usize {
    w.sbx.verbs().iter().filter(|v| *v == "ls").count()
}

fn set_box(w: &World, id: &str, state: &str) {
    w.sbx
        .boxes
        .lock()
        .unwrap()
        .iter_mut()
        .find(|b| b.id == id)
        .unwrap()
        .state = state.into();
}

fn stop_sandbox(window: &WindowHandle<CloudWorkspacesDialog>, cx: &mut TestAppContext) {
    act(window, cx, |d, cx| {
        d.run(
            target(CloudRef::sandbox(SBX_USED)),
            Action::Stop,
            vec![],
            false,
            LiveBusy::default(),
            cx,
        )
    });
}

fn report_of(
    window: &WindowHandle<CloudWorkspacesDialog>,
    cx: &mut TestAppContext,
) -> Option<(String, Tone)> {
    window
        .read_with(cx, |d, _| {
            model::stop_line(&view_row(d, SBX_USED), monocode_core::time::now_ms())
        })
        .unwrap()
}

#[gpui::test]
fn a_stopped_sandbox_says_stopping_then_stopped_by_itself_and_then_stops_asking(
    cx: &mut TestAppContext,
) {
    let w = world();
    let window = open(&w, cx);
    stop_sandbox(&window, cx);

    // The row says what the listing says, and that the stop was accepted: not a bare "Running".
    let row = window.read_with(cx, |d, _| view_row(d, SBX_USED)).unwrap();
    assert_eq!(row.state, WorkspaceState::Stopping);
    let (text, tone) = report_of(&window, cx).expect("a stop is being followed");
    assert!(text.starts_with("Stopping"), "{text}");
    assert_eq!(tone, Tone::Busy);
    let mut visual = draw(&window, cx);
    assert!(
        bounds(&mut visual, &format!("cloud-ws-stop-report-{SBX_USED}")).is_some(),
        "the line is on screen"
    );

    // Nobody presses Refresh: the dialog reads again by itself while it is stopping.
    let before = ls_calls(&w);
    set_box(&w, "sbx_001a", "stopped");
    cx.executor().advance_clock(model::STOP_POLL);
    cx.run_until_parked();
    assert!(ls_calls(&w) > before, "it read the listing again");
    let (text, tone) = report_of(&window, cx).expect("the result is told");
    assert_eq!(text, "Stopped");
    assert_eq!(tone, Tone::Idle);
    assert_eq!(
        window
            .read_with(cx, |d, _| view_row(d, SBX_USED).state)
            .unwrap(),
        WorkspaceState::Stopped
    );

    // Settled: no more reads on a timer, however long the dialog stays open.
    let settled = ls_calls(&w);
    cx.executor().advance_clock(model::STOP_POLL * 20);
    cx.run_until_parked();
    assert_eq!(ls_calls(&w), settled);
    // Only listings were read, and the stop went out once. Nothing was deleted.
    let verbs = w.sbx.verbs();
    assert_eq!(
        verbs.iter().filter(|v| *v == "stop").count(),
        1,
        "{verbs:?}"
    );
    assert!(!verbs.contains(&"rm".to_owned()), "{verbs:?}");
}

#[gpui::test]
fn a_stop_that_is_slow_keeps_being_read_on_a_slower_timer(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    stop_sandbox(&window, cx);
    // The listing keeps saying stopping.
    let before = ls_calls(&w);
    cx.executor().advance_clock(model::STOP_POLL);
    cx.run_until_parked();
    assert!(
        ls_calls(&w) > before,
        "quick polls while it is expected to finish"
    );
    // The cadence rule itself: quick while stopping, slow once it takes longer than expected,
    // none when settled.
    use monocode_core::cloud_sessions::stopping::StopReport::*;
    assert_eq!(
        model::stop_poll([Stopping].into_iter(), false),
        Some(model::STOP_POLL)
    );
    assert_eq!(
        model::stop_poll([TakingLong].into_iter(), false),
        Some(model::STOP_POLL_SLOW)
    );
    assert_eq!(
        model::stop_poll([TakingLong, Stopping].into_iter(), false),
        Some(model::STOP_POLL)
    );
    assert_eq!(
        model::stop_poll([Stopped, StillRunning("x".into())].into_iter(), false),
        None
    );
    assert_eq!(model::stop_poll(std::iter::empty(), false), None);
}

#[gpui::test]
fn the_words_for_a_stop_that_is_slow_or_came_back_say_so_in_plain_text(cx: &mut TestAppContext) {
    use monocode_core::cloud_sessions::stopping::StopReport;
    let w = world();
    let window = open(&w, cx);
    let mut row = window.read_with(cx, |d, _| view_row(d, SBX_USED)).unwrap();
    let now = 1_800_000_000_000_u64;
    row.stopping_since_ms = Some(now - 11 * 60_000);

    row.stop = Some(StopReport::TakingLong);
    let (text, tone) = model::stop_line(&row, now).unwrap();
    assert!(
        text.starts_with("Taking longer than expected") && text.contains("11m"),
        "{text}"
    );
    assert_eq!(tone, Tone::Bad);

    row.stop = Some(StopReport::StillRunning("fake reason".into()));
    let (text, tone) = model::stop_line(&row, now).unwrap();
    assert_eq!(text, "Still running: fake reason");
    assert_eq!(tone, Tone::Bad);

    row.stop = None;
    assert!(model::stop_line(&row, now).is_none());

    // It is drawn too, with a row that reports a stop that came back.
    window
        .update(cx, |d, _, cx| {
            cx.notify();
            let view = d.view.as_mut().unwrap();
            let r = view
                .rows
                .iter_mut()
                .find(|r| r.cloud.name == SBX_USED)
                .unwrap();
            r.stop = Some(StopReport::StillRunning("fake reason".into()));
        })
        .unwrap();
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, &format!("cloud-ws-stop-report-{SBX_USED}")).is_some());
    // Stop is offered again: it is running.
    assert!(
        model::offers(
            &window
                .read_with(&visual, |d, _| view_row(d, SBX_USED))
                .unwrap()
        )
        .stop
    );
}

#[gpui::test]
fn the_follow_tick_asks_only_sbx_and_a_slow_stop_is_read_on_the_slow_timer(
    cx: &mut TestAppContext,
) {
    use monocode_core::cloud_sessions::stopping::StopReport;
    let w = world();
    let window = open(&w, cx);
    // A stop that is taking longer than expected is on view (the report is injected: the core
    // clock is the real one).
    window
        .update(cx, |d, _, cx| {
            d.view
                .as_mut()
                .unwrap()
                .rows
                .iter_mut()
                .find(|r| r.cloud.name == SBX_USED)
                .unwrap()
                .stop = Some(StopReport::TakingLong);
            d.follow_stops(cx);
        })
        .unwrap();
    let (gh_before, ls_before) = (w.gh.count("codespace list"), ls_calls(&w));
    // Not at the quick cadence...
    cx.executor().advance_clock(model::STOP_POLL);
    cx.run_until_parked();
    assert_eq!(ls_calls(&w), ls_before, "the slow timer has not fired yet");
    // ...but at the slow one, and then without `gh`: the sandbox listing alone.
    cx.executor()
        .advance_clock(model::STOP_POLL_SLOW - model::STOP_POLL);
    cx.run_until_parked();
    assert_eq!(ls_calls(&w), ls_before + 1);
    assert_eq!(
        w.gh.count("codespace list"),
        gh_before,
        "the tick does not list codespaces"
    );
}

#[gpui::test]
fn a_stop_that_cannot_be_read_is_said_in_the_dialog_and_is_read_again(cx: &mut TestAppContext) {
    use monocode_core::cloud_sessions::stopping::UnreadStop;
    let w = world();
    let window = open(&w, cx);
    window
        .update(cx, |d, _, cx| {
            d.view.as_mut().unwrap().stop_unread = vec![UnreadStop {
                cloud: CloudRef::sandbox(SBX_USED),
                text: format!("Could not read the state of {SBX_USED}: fake problem"),
            }];
            d.follow_stops(cx);
            cx.notify();
        })
        .unwrap();
    let mut visual = draw(&window, cx);
    assert!(
        bounds(&mut visual, &format!("cloud-ws-stop-unread-{SBX_USED}")).is_some(),
        "the line is on screen"
    );
    let before = ls_calls(&w);
    cx.executor().advance_clock(model::STOP_POLL_SLOW);
    cx.run_until_parked();
    assert!(ls_calls(&w) > before, "asked again, slowly");
}

#[gpui::test]
fn a_codespace_stop_is_never_followed_or_polled(cx: &mut TestAppContext) {
    let w = world();
    let window = open(&w, cx);
    act(&window, cx, |d, cx| {
        d.run(
            target(CloudRef::codespace(USED)),
            Action::Stop,
            vec![],
            false,
            LiveBusy::default(),
            cx,
        )
    });
    assert_eq!(w.gh.count("codespace stop -c octo-used"), 1);
    let row = window.read_with(cx, |d, _| view_row(d, USED)).unwrap();
    assert_eq!(row.stop, None);
    assert!(report_line_absent(&window, cx));
    let (gh_before, ls_before) = (w.gh.count("codespace list"), ls_calls(&w));
    cx.executor().advance_clock(model::STOP_POLL_SLOW * 3);
    cx.run_until_parked();
    // The world's hibernating sandbox is nobody's Stop of this app: no timer for it either.
    assert_eq!(
        (w.gh.count("codespace list"), ls_calls(&w)),
        (gh_before, ls_before)
    );
}

fn report_line_absent(
    window: &WindowHandle<CloudWorkspacesDialog>,
    cx: &mut TestAppContext,
) -> bool {
    let mut visual = draw(window, cx);
    bounds(&mut visual, &format!("cloud-ws-stop-report-{USED}")).is_none()
}

#[gpui::test]
fn a_still_running_line_has_a_dismiss_that_removes_it(cx: &mut TestAppContext) {
    use monocode_core::cloud_sessions::stopping::StopReport;
    let w = world();
    let window = open(&w, cx);
    window
        .update(cx, |d, _, cx| {
            cx.notify();
            let view = d.view.as_mut().unwrap();
            for row in view.rows.iter_mut() {
                row.stop = match row.cloud.name.as_str() {
                    SBX_USED => Some(StopReport::StillRunning("fake reason".into())),
                    SBX_LOST => Some(StopReport::Stopping),
                    _ => None,
                };
            }
        })
        .unwrap();
    let mut visual = draw(&window, cx);
    assert!(bounds(&mut visual, &format!("cloud-ws-stop-report-{SBX_USED}")).is_some());
    // Only a settled "Still running" can be dismissed, not a stop on its way.
    assert!(bounds(&mut visual, &format!("cloud-ws-dismiss-stop-{SBX_USED}")).is_some());
    assert!(bounds(&mut visual, &format!("cloud-ws-dismiss-stop-{SBX_LOST}")).is_none());

    click(&mut visual, &format!("cloud-ws-dismiss-stop-{SBX_USED}"));
    let row = window
        .read_with(&visual, |d, _| view_row(d, SBX_USED))
        .unwrap();
    assert_eq!(row.stop, None);
    visual.refresh().unwrap();
    assert!(bounds(&mut visual, &format!("cloud-ws-stop-report-{SBX_USED}")).is_none());
    // The Stop of the other row is untouched.
    let other = window
        .read_with(&visual, |d, _| view_row(d, SBX_LOST))
        .unwrap();
    assert_eq!(other.stop, Some(StopReport::Stopping));
}
