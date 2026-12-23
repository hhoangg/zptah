//! Phase 5 of the desktop peers feature: starting new work through a Mono of another desktop.
//! The executor side (a `peer.start` stored under a fresh id, queued at its Mono, the Mono's bound
//! `sessions.start` re-checking the peer, the sweep, creating a Mono) and the primary side (propose
//! refusals, the card, Send through a scripted link). The clock is a number and the links are
//! scripts, so nothing here sleeps.
use super::chief_command_tests::{TEXT, confirm, open_mono_chat, outbox, proposal};
use super::chief_start_tests::{START, bound_start};
use super::chief_tests::{World, world, world_with};
use super::peer_exec::{PeerAccess, PeerAccessOverride, SweepScope};
use super::peer_primary_tests::{
    Fleet, T0, answer, chief_call, down, fleet, poll, sent, set_clock, state_of, up,
};
use super::*;
use gpui::TestAppContext;
use monocode_core::mobile::{
    DeviceKind, Permission, audit,
    host::Device,
    peer_access::PeerDenylist,
    peer_link::{
        LinkState,
        client::CallResult,
        executor::{SourceMono, SourceProject, StaticData},
    },
    peer_wire::{
        self, CreateMono, ExecutorSnapshot, ProjectRef, RosterMono, RosterResult, StartSend,
    },
    policy::{Code, Denial, PeerFlags},
};
use monocode_core::mono::chief::{self as core_chief, ProposalKind, ProposalState, Route, Surface};
use monocode_core::mono::peer_commands::{CLOCK_WINDOW_MS, MONO_CREATE_CAP, PeerCommand};
use serde_json::{Value, json};

const PEER: &str = "22222222-2222-2222-2222-222222222222";
const NOW: u64 = 1_700_000_000_000;
const STARTS: PeerFlags = PeerFlags {
    enabled: true,
    accept_peer_commands: false,
    accept_peer_starts: true,
    accept_peer_direct: false,
};

fn project_id(w: &World) -> String {
    crate::shell::Shell::mobile_project_id(&w.project)
}

/// A confirmed peer row with `control`, commands off and starts as asked, the world's project and
/// Mono as its selection. `fingerprint` is unique per test, so audit lines can be told apart.
fn row(w: &World, fingerprint: &str, starts: bool, create: bool) -> Device {
    Device {
        id: format!("row-{PEER}"),
        name: "Studio".into(),
        fingerprint: fingerprint.into(),
        push: None,
        kind: DeviceKind::Peer,
        permission: Permission::Control,
        projects: Some(vec![project_id(w)]),
        monos: Some(vec!["mono-one".into()]),
        server_device_id: Some(PEER.into()),
        created_at: Some(1),
        last_seen: None,
        accept_commands: false,
        read_sessions: false,
        accept_starts: starts,
        accept_mono_create: create,
        created_monos: Vec::new(),
        accept_direct: false,
    }
}

/// This executor's data: the Mono covers the project, which resolves to the world's folder.
fn data(w: &World) -> StaticData {
    StaticData {
        monos: vec![SourceMono {
            id: "mono-one".into(),
            name: "Atlas".into(),
            status: "idle".into(),
            projects: vec![ProjectRef {
                id: project_id(w),
                name: "web".into(),
            }],
            owned_sessions: vec![w.owned],
            chat_available: true,
        }],
        sessions: Vec::new(),
        projects: vec![SourceProject {
            id: project_id(w),
            path: w.project.clone(),
            name: "web".into(),
        }],
    }
}

fn install(rows: Vec<Device>, flags: PeerFlags, deny: PeerDenylist, cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(PeerAccessOverride(PeerAccess { flags, rows, deny })));
}

fn request(w: &World, id: &str, at: u64) -> StartSend {
    StartSend {
        proposal_id: id.into(),
        project: project_id(w),
        instruction: START.into(),
        title: Some("Rate limit".into()),
        mono_id: Some("mono-one".into()),
        create_mono: None,
        created_at: at,
    }
}

fn create_request(w: &World, id: &str, name: &str, at: u64) -> StartSend {
    StartSend {
        mono_id: None,
        create_mono: Some(CreateMono { name: name.into() }),
        ..request(w, id, at)
    }
}

/// `peer.start` through the app's own handler, as the link serves it (the row, the flags and the
/// deny list are read from the installed access, as a call reads them from the host).
fn serve_start(
    w: &World,
    start: &StartSend,
    data: &StaticData,
    now: u64,
    cx: &mut TestAppContext,
) -> Result<Value, Denial> {
    use crate::shell::mobile_peer::{PeerIdentity, PeerRequest, serve};
    let access = cx.update(|cx| super::peer_exec::current(cx).expect("an installed access"));
    let request = PeerRequest {
        row: access.row(PEER).expect("the peer's row"),
        flags: access.flags,
        deny: access.deny.clone(),
        method: peer_wire::START.into(),
        params: serde_json::to_value(start).unwrap(),
    };
    let identity = PeerIdentity {
        desktop_id: "desk-1".into(),
        name: "Workstation".into(),
        version: "1".into(),
    };
    cx.update(|cx| serve(&request, data, &identity, &w.manager, now, cx))
}

fn commands(w: &World, cx: &mut TestAppContext) -> Vec<PeerCommand> {
    cx.update(|cx| w.manager.read(cx).roster.peer_commands.clone())
}

fn current_row(cx: &mut TestAppContext) -> Device {
    cx.update(|cx| super::peer_exec::current(cx).unwrap().row(PEER).unwrap())
}

fn refused(reason: &str) -> Value {
    json!({"refused": reason})
}

fn log_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("peer-start-audit-{}", mono::new_id()))
}

fn lines_of(dir: &std::path::Path, fingerprint: &str) -> Vec<Value> {
    let prefix: String = fingerprint.chars().take(8).collect();
    let mut lines: Vec<Value> = audit::read_recent(dir, 200)
        .into_iter()
        .filter(|line| line["fingerprint"] == prefix.as_str())
        .collect();
    lines.reverse();
    lines
}

fn mono_state(w: &World, id: &str, cx: &mut TestAppContext) -> ProposalState {
    cx.update(|cx| w.manager.read(cx).find_proposal(id).unwrap().state.clone())
}

// ---- Executor: peer.start ----

#[gpui::test]
fn an_accepted_start_is_stored_under_a_fresh_id_queued_at_its_mono_and_audited(
    cx: &mut TestAppContext,
) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let fp = mono::new_id();
    let w = world(cx, "claude");
    install(
        vec![row(&w, &fp, true, false)],
        STARTS,
        PeerDenylist::default(),
        cx,
    );
    let reply = serve_start(&w, &request(&w, "p_aaaaaaaa", NOW), &data(&w), NOW, cx).unwrap();
    assert_eq!(
        reply,
        json!({"state": "queuedAtMono", "monoId": "mono-one"})
    );
    let stored = commands(&w, cx);
    assert_eq!(stored.len(), 1);
    let p = &stored[0].proposal;
    assert_eq!(
        (stored[0].peer_id.as_str(), stored[0].remote_id.as_str()),
        (PEER, "p_aaaaaaaa")
    );
    assert_ne!(p.id, "p_aaaaaaaa", "a fresh local id");
    assert_eq!(p.surface, Surface::Peer);
    assert_eq!(p.state, ProposalState::QueuedAtMono);
    assert_eq!(p.route, Route::local("mono-one"));
    assert!(matches!(&p.kind, ProposalKind::Start { project, title }
        if *project == w.project && title.as_deref() == Some("Rate limit")));
    // The Chief's own history is untouched, and the Mono has the start message.
    cx.update(|cx| assert!(w.manager.read(cx).chief_proposals().is_empty()));
    let queue = outbox(&w, "mono-one", cx);
    let message = queue
        .iter()
        .find(|m| Some(&m.id) == p.outbox_id.as_ref())
        .expect("the start is in the Mono's outbox");
    assert!(message.internal);
    assert!(
        message.text.starts_with(core_chief::HEADER),
        "{}",
        message.text
    );
    assert!(
        message.text.contains("Start new work in project"),
        "{}",
        message.text
    );
    assert!(
        message
            .text
            .contains("From Studio, confirmed by the owner there")
    );
    assert!(message.text.contains(START) && message.text.contains(&p.id));
    // Saved with the roster and audited with ids and enums only.
    cx.run_until_parked();
    let saved = Roster::load(&locked(&w.store).unwrap()).unwrap();
    assert_eq!(saved.peer_commands.len(), 1);
    let events: Vec<String> = lines_of(&dir, &fp)
        .iter()
        .map(|l| l["event"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(events, ["peer_start_received", "peer_start_accepted"]);
    let text = serde_json::to_string(&lines_of(&dir, &fp)).unwrap();
    assert!(!text.contains(START), "the instruction is never logged");
    assert!(text.contains("p_aaaaaaaa") && text.contains(&p.id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_refused_start_is_audited_with_its_reason_and_stores_nothing(cx: &mut TestAppContext) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let fp = mono::new_id();
    let w = world(cx, "claude");
    install(
        vec![row(&w, &fp, true, false)],
        STARTS,
        PeerDenylist::default(),
        cx,
    );
    // A clock outside the window, and a project this desktop cannot resolve.
    let late = request(&w, "p_00000001", NOW - CLOCK_WINDOW_MS - 1);
    assert_eq!(
        serve_start(&w, &late, &data(&w), NOW, cx).unwrap(),
        refused("clock")
    );
    let mut no_path = data(&w);
    no_path.projects.clear();
    assert_eq!(
        serve_start(&w, &request(&w, "p_00000002", NOW), &no_path, NOW, cx).unwrap(),
        refused("unknownProject")
    );
    assert!(commands(&w, cx).is_empty());
    assert!(outbox(&w, "mono-one", cx).is_empty());
    let lines = lines_of(&dir, &fp);
    let refusals: Vec<(&str, &str)> = lines
        .iter()
        .filter(|l| l["event"] == "peer_start_refused")
        .map(|l| (l["method"].as_str().unwrap(), l["reason"].as_str().unwrap()))
        .collect();
    assert_eq!(
        refusals,
        [("peer.start", "clock"), ("peer.start", "unknownProject")]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_read_only_peer_and_a_row_without_starts_are_denied_before_the_handler(
    cx: &mut TestAppContext,
) {
    let fp = mono::new_id();
    let w = world(cx, "claude");
    let mut read = row(&w, &fp, true, true);
    read.permission = Permission::Read;
    install(vec![read], STARTS, PeerDenylist::default(), cx);
    let code = |result: Result<Value, Denial>| result.err().map(|d| d.code);
    assert_eq!(
        code(serve_start(
            &w,
            &request(&w, "p_00000001", NOW),
            &data(&w),
            NOW,
            cx
        )),
        Some(Code::ReadOnly)
    );
    install(
        vec![row(&w, &fp, false, false)],
        STARTS,
        PeerDenylist::default(),
        cx,
    );
    assert_eq!(
        code(serve_start(
            &w,
            &request(&w, "p_00000002", NOW),
            &data(&w),
            NOW,
            cx
        )),
        Some(Code::Disabled)
    );
    let master_off = PeerFlags {
        accept_peer_starts: false,
        accept_peer_direct: false,
        ..STARTS
    };
    install(
        vec![row(&w, &fp, true, false)],
        master_off,
        PeerDenylist::default(),
        cx,
    );
    assert_eq!(
        code(serve_start(
            &w,
            &request(&w, "p_00000003", NOW),
            &data(&w),
            NOW,
            cx
        )),
        Some(Code::Disabled)
    );
    assert!(commands(&w, cx).is_empty() && outbox(&w, "mono-one", cx).is_empty());
}

#[gpui::test]
fn a_replay_returns_the_first_answer_and_does_nothing_more(cx: &mut TestAppContext) {
    let fp = mono::new_id();
    let w = world(cx, "claude");
    install(
        vec![row(&w, &fp, true, false)],
        STARTS,
        PeerDenylist::default(),
        cx,
    );
    let first = serve_start(&w, &request(&w, "p_aaaaaaaa", NOW), &data(&w), NOW, cx).unwrap();
    let before = (commands(&w, cx), outbox(&w, "mono-one", cx).len());
    let mut again = request(&w, "p_aaaaaaaa", NOW + 1000);
    again.instruction = "Something else".into();
    assert_eq!(
        serve_start(&w, &again, &data(&w), NOW + 1000, cx).unwrap(),
        first
    );
    assert_eq!(commands(&w, cx), before.0);
    assert_eq!(outbox(&w, "mono-one", cx).len(), before.1);
}

#[gpui::test]
fn the_rate_cap_is_shared_between_commands_and_starts(cx: &mut TestAppContext) {
    let fp = mono::new_id();
    let w = world(cx, "claude");
    let mut both = row(&w, &fp, true, false);
    both.accept_commands = true;
    let flags = PeerFlags {
        accept_peer_commands: true,
        ..STARTS
    };
    install(vec![both.clone()], flags, PeerDenylist::default(), cx);
    // Ten commands and ten starts fill the cap of twenty in ten minutes.
    for n in 0..10 {
        let command = json!({
            "proposalId": format!("p_cmd{n:04}"), "monoId": "mono-one", "sessionId": w.owned,
            "instruction": TEXT, "createdAt": NOW
        });
        let at = NOW;
        let reply = w.manager.update(cx, |m, cx| {
            let send: peer_wire::CommandSend = serde_json::from_value(command).unwrap();
            m.peer_command_send(
                &send,
                &both,
                &flags,
                &PeerDenylist::default(),
                &command_data(&w),
                at,
                cx,
            )
        });
        assert_eq!(reply, peer_wire::SendReply::QueuedAtMono, "{n}");
        let started = serve_start(
            &w,
            &request(&w, &format!("p_st{n:05}"), NOW),
            &data(&w),
            NOW,
            cx,
        );
        assert_eq!(started.unwrap()["state"], "queuedAtMono", "{n}");
    }
    assert_eq!(commands(&w, cx).len(), 20);
    // The 21st, of either kind, is refused and not stored.
    assert_eq!(
        serve_start(&w, &request(&w, "p_st99999", NOW), &data(&w), NOW, cx).unwrap(),
        refused("rate")
    );
    let again = w.manager.update(cx, |m, cx| {
        let send = peer_wire::CommandSend {
            proposal_id: "p_cmd9999".into(),
            mono_id: "mono-one".into(),
            session_id: w.owned,
            instruction: TEXT.into(),
            created_at: NOW,
        };
        m.peer_command_send(
            &send,
            &both,
            &flags,
            &PeerDenylist::default(),
            &command_data(&w),
            NOW,
            cx,
        )
    });
    assert_eq!(
        again,
        peer_wire::SendReply::refused(peer_wire::Refusal::Rate)
    );
    assert_eq!(commands(&w, cx).len(), 20);
}

/// The data a command needs: the Mono owns the world's session, which lives in its project.
fn command_data(w: &World) -> StaticData {
    let mut data = data(w);
    data.sessions
        .push(monocode_core::mobile::peer_link::executor::SourceSession {
            id: w.owned,
            title: "owned session".into(),
            project_id: project_id(w),
            project: "web".into(),
            branch: None,
            busy: false,
            updated_at: 1,
        });
    data
}

// ---- Executor: the Mono's bound start ----

/// A start accepted from the peer, with the Mono's chat open and busy first, so the queued message
/// waits in the outbox instead of being started. Returns the local proposal id.
fn accepted(w: &World, fp: &str, cx: &mut TestAppContext) -> String {
    open_mono_chat(w, cx);
    install(
        vec![row(w, fp, true, false)],
        STARTS,
        PeerDenylist::default(),
        cx,
    );
    serve_start(w, &request(w, "p_aaaaaaaa", NOW), &data(w), NOW, cx).unwrap();
    commands(w, cx)[0].proposal.id.clone()
}

#[gpui::test]
fn a_start_goes_end_to_end_accepted_to_the_mono_then_started_and_sent(cx: &mut TestAppContext) {
    let fp = mono::new_id();
    // The Chief is off on this executor: the lookup still finds the start.
    let w = world_with(cx, "claude", |roster, _| roster.chief = None);
    cx.update(|cx| assert!(w.manager.read(cx).roster.chief.is_none()));
    let id = accepted(&w, &fp, cx);
    assert_eq!(mono_state(&w, &id, cx), ProposalState::QueuedAtMono);
    let reply = bound_start(
        &w,
        w.mono_chat,
        &w.project,
        &format!("Please: {START}"),
        &id,
        cx,
    )
    .unwrap();
    let session = reply["sessionId"].as_i64().expect("a session was started");
    cx.update(|cx| {
        let p = w.manager.read(cx).find_proposal(&id).unwrap().clone();
        assert_eq!(p.state, ProposalState::Sent);
        assert_eq!(p.session_id, Some(session));
        assert_eq!(p.surface, Surface::Peer);
    });
    // The record says sent, as the primary would read it with `peer.command.status`.
    assert_eq!(commands(&w, cx)[0].proposal.state, ProposalState::Sent);
    // Once only.
    let error = bound_start(&w, w.mono_chat, &w.project, START, &id, cx).unwrap_err();
    assert!(error.contains("already used"), "{error}");
}

#[gpui::test]
fn a_bound_start_must_carry_the_confirmed_text_and_the_stored_project(cx: &mut TestAppContext) {
    let fp = mono::new_id();
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    let error = bound_start(&w, w.mono_chat, &w.project, "Another text", &id, cx).unwrap_err();
    assert!(error.contains("unchanged"), "{error}");
    assert!(matches!(mono_state(&w, &id, cx), ProposalState::Refused(_)));
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    let error = bound_start(&w, w.mono_chat, "/elsewhere/other", START, &id, cx).unwrap_err();
    assert!(!error.is_empty());
    assert!(!matches!(mono_state(&w, &id, cx), ProposalState::Sent));
}

#[gpui::test]
fn the_bound_start_checks_the_peer_again_and_fails_the_start_when_it_lost_access(
    cx: &mut TestAppContext,
) {
    let fp = mono::new_id();
    for lost in [
        "row gone",
        "feature off",
        "read only",
        "starts row off",
        "starts master off",
        "commands only",
        "denied",
        "project left",
        "mono left",
    ] {
        let w = world(cx, "claude");
        let id = accepted(&w, &fp, cx);
        let mut access = PeerAccess {
            flags: STARTS,
            rows: vec![row(&w, &fp, true, false)],
            deny: PeerDenylist::default(),
        };
        match lost {
            "row gone" => access.rows.clear(),
            "feature off" => access.flags.enabled = false,
            "read only" => access.rows[0].permission = Permission::Read,
            "starts row off" => access.rows[0].accept_starts = false,
            "starts master off" => access.flags.accept_peer_starts = false,
            // Commands on, starts off: commands do not stand in for starts.
            "commands only" => {
                access.rows[0].accept_starts = false;
                access.rows[0].accept_commands = true;
                access.flags.accept_peer_starts = false;
                access.flags.accept_peer_commands = true;
            }
            "project left" => access.rows[0].projects = Some(vec!["not-this-project".into()]),
            "mono left" => access.rows[0].monos = Some(vec!["mono-elsewhere".into()]),
            _ => access.deny.add(&fp, 1),
        }
        cx.update(|cx| cx.set_global(PeerAccessOverride(access)));
        let error = bound_start(&w, w.mono_chat, &w.project, START, &id, cx).unwrap_err();
        assert!(error.contains("no longer allowed"), "{lost}: {error}");
        assert_eq!(
            mono_state(&w, &id, cx),
            ProposalState::Failed("revoked".into()),
            "{lost}"
        );
        // No session was started, and a later attempt is refused too.
        cx.update(|cx| {
            assert_eq!(
                w.manager
                    .read(cx)
                    .roster
                    .get("mono-one")
                    .unwrap()
                    .launches
                    .len(),
                1
            )
        });
        assert!(
            bound_start(&w, w.mono_chat, &w.project, START, &id, cx).is_err(),
            "{lost}"
        );
    }
}

#[gpui::test]
fn without_a_way_to_read_the_peer_the_bound_start_is_refused(cx: &mut TestAppContext) {
    let fp = mono::new_id();
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    // No host and no override: nothing can be admitted.
    cx.update(|cx| {
        cx.remove_global::<PeerAccessOverride>();
    });
    let error = bound_start(&w, w.mono_chat, &w.project, START, &id, cx).unwrap_err();
    assert!(error.contains("no longer allowed"), "{error}");
    assert_eq!(
        mono_state(&w, &id, cx),
        ProposalState::Failed("revoked".into())
    );
}

// ---- Executor: the sweeps ----

fn peer_scope<'a>(fp: &'a str) -> SweepScope<'a> {
    SweepScope::Peer {
        peer_id: PEER,
        fingerprint: fp,
    }
}

#[gpui::test]
fn the_revoke_sweep_removes_a_queued_start_and_the_later_start_is_refused(cx: &mut TestAppContext) {
    let fp = mono::new_id();
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    let outbox_id = commands(&w, cx)[0].proposal.outbox_id.clone().unwrap();
    assert!(outbox(&w, "mono-one", cx).iter().any(|m| m.id == outbox_id));
    assert_eq!(
        w.manager
            .update(cx, |m, cx| m.peer_revoke_sweep(peer_scope(&fp), cx)),
        1
    );
    assert!(!outbox(&w, "mono-one", cx).iter().any(|m| m.id == outbox_id));
    assert_eq!(
        mono_state(&w, &id, cx),
        ProposalState::Failed("revoked".into())
    );
    install(Vec::new(), STARTS, PeerDenylist::default(), cx);
    assert!(bound_start(&w, w.mono_chat, &w.project, START, &id, cx).is_err());
    // The feature switch sweeps starts too.
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    assert_eq!(
        w.manager
            .update(cx, |m, cx| m.peer_revoke_sweep(SweepScope::All, cx)),
        1
    );
    assert_eq!(
        mono_state(&w, &id, cx),
        ProposalState::Failed("revoked".into())
    );
}

#[gpui::test]
fn turning_a_start_switch_off_ends_pending_starts_at_once_and_only_starts(cx: &mut TestAppContext) {
    let fp = mono::new_id();
    for (what, expected_start, expected_command) in [
        (
            "row",
            ProposalState::Failed("revoked".into()),
            ProposalState::QueuedAtMono,
        ),
        (
            "master",
            ProposalState::Failed("revoked".into()),
            ProposalState::QueuedAtMono,
        ),
        (
            "commands row",
            ProposalState::QueuedAtMono,
            ProposalState::Failed("revoked".into()),
        ),
    ] {
        let w = world(cx, "claude");
        open_mono_chat(&w, cx);
        let mut both = row(&w, &fp, true, false);
        both.accept_commands = true;
        let flags = PeerFlags {
            accept_peer_commands: true,
            ..STARTS
        };
        install(vec![both.clone()], flags, PeerDenylist::default(), cx);
        serve_start_as(&w, &both, flags, "p_start001", cx);
        let command = w.manager.update(cx, |m, cx| {
            let send = peer_wire::CommandSend {
                proposal_id: "p_cmdaaaa1".into(),
                mono_id: "mono-one".into(),
                session_id: w.owned,
                instruction: TEXT.into(),
                created_at: NOW,
            };
            m.peer_command_send(
                &send,
                &both,
                &flags,
                &PeerDenylist::default(),
                &command_data(&w),
                NOW,
                cx,
            )
        });
        assert_eq!(command, peer_wire::SendReply::QueuedAtMono);
        // Nothing changed: nothing ends.
        assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 0);
        let mut access = PeerAccess {
            flags,
            rows: vec![both.clone()],
            deny: PeerDenylist::default(),
        };
        match what {
            "row" => access.rows[0].accept_starts = false,
            "master" => access.flags.accept_peer_starts = false,
            _ => access.rows[0].accept_commands = false,
        }
        cx.update(|cx| cx.set_global(PeerAccessOverride(access)));
        assert_eq!(
            w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)),
            1,
            "{what}"
        );
        let by_kind: Vec<ProposalState> = commands(&w, cx)
            .into_iter()
            .map(|c| c.proposal.state)
            .collect();
        assert_eq!(by_kind, [expected_start, expected_command], "{what}");
    }
}

fn serve_start_as(w: &World, row: &Device, flags: PeerFlags, id: &str, cx: &mut TestAppContext) {
    install(vec![row.clone()], flags, PeerDenylist::default(), cx);
    let reply = serve_start(w, &request(w, id, NOW), &data(w), NOW, cx).unwrap();
    assert_eq!(reply["state"], "queuedAtMono");
}

// ---- Executor: creating a Mono ----

#[gpui::test]
fn creating_a_mono_makes_a_default_mono_for_one_project_and_adds_it_to_the_selection(
    cx: &mut TestAppContext,
) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let fp = mono::new_id();
    let w = world(cx, "claude");
    install(
        vec![row(&w, &fp, true, true)],
        STARTS,
        PeerDenylist::default(),
        cx,
    );
    let before = cx.update(|cx| w.manager.read(cx).roster.monos.len());
    let name = "  Rate\u{200b} limiter\nteam ";
    let reply = serve_start(
        &w,
        &create_request(&w, "p_aaaaaaaa", name, NOW),
        &data(&w),
        NOW,
        cx,
    )
    .unwrap();
    let created = reply["monoId"]
        .as_str()
        .expect("the new Mono's id")
        .to_owned();
    assert_eq!(reply["state"], "queuedAtMono");
    assert_ne!(created, "mono-one");
    cx.update(|cx| {
        let monos = w.manager.read(cx);
        assert_eq!(monos.roster.monos.len(), before + 1);
        let mono = monos.roster.get(&created).unwrap();
        // One project, named after this desktop's project (never the primary's text), default
        // settings: no extra tools or permissions.
        assert_eq!(mono.projects, vec![w.project.clone()]);
        assert_eq!(mono.name, "web");
        assert!(mono.subsessions.is_none() && mono.browser.is_none());
        assert!(mono.launches.is_empty() && mono.documents.is_empty());
    });
    // The executor added it to the row (through the grant), and remembered it as created.
    let updated = current_row(cx);
    assert!(updated.monos.as_ref().unwrap().contains(&created));
    assert_eq!(updated.created_monos, vec![created.clone()]);
    assert_eq!(updated.projects, Some(vec![project_id(&w)]));
    assert!(updated.accept_starts && updated.accept_mono_create);
    // The start waits in the new Mono's outbox, routed through it.
    let stored = commands(&w, cx);
    assert_eq!(stored[0].proposal.route, Route::local(&created));
    assert!(
        outbox(&w, &created, cx)
            .iter()
            .any(|m| Some(&m.id) == stored[0].proposal.outbox_id.as_ref())
    );
    // A replay returns the same Mono and creates no second one.
    let again = serve_start(
        &w,
        &create_request(&w, "p_aaaaaaaa", name, NOW + 5),
        &data(&w),
        NOW + 5,
        cx,
    )
    .unwrap();
    assert_eq!(again["monoId"], created.as_str());
    cx.update(|cx| assert_eq!(w.manager.read(cx).roster.monos.len(), before + 1));
    // Audited: the Mono was created, then the start accepted.
    let events: Vec<String> = lines_of(&dir, &fp)
        .iter()
        .map(|l| l["event"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        events,
        [
            "peer_start_received",
            "peer_mono_created",
            "peer_start_accepted",
            "peer_start_received"
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn creating_a_mono_is_refused_without_the_flag_and_leaves_no_mono_behind(cx: &mut TestAppContext) {
    let fp = mono::new_id();
    let w = world(cx, "claude");
    install(
        vec![row(&w, &fp, true, false)],
        STARTS,
        PeerDenylist::default(),
        cx,
    );
    let before = cx.update(|cx| w.manager.read(cx).roster.monos.len());
    assert_eq!(
        serve_start(
            &w,
            &create_request(&w, "p_aaaaaaaa", "x", NOW),
            &data(&w),
            NOW,
            cx
        )
        .unwrap(),
        refused("createOff")
    );
    cx.update(|cx| assert_eq!(w.manager.read(cx).roster.monos.len(), before));
    assert!(commands(&w, cx).is_empty());
    assert!(current_row(cx).created_monos.is_empty());
}

#[gpui::test]
fn at_most_three_monos_are_created_per_peer_and_a_deleted_one_frees_a_slot(
    cx: &mut TestAppContext,
) {
    let fp = mono::new_id();
    let w = world(cx, "claude");
    install(
        vec![row(&w, &fp, true, true)],
        STARTS,
        PeerDenylist::default(),
        cx,
    );
    let mut created = Vec::new();
    for n in 0..MONO_CREATE_CAP {
        let reply = serve_start(
            &w,
            &create_request(&w, &format!("p_cre{n:05}"), "api", NOW),
            &data_with_created(&w, &created, cx),
            NOW,
            cx,
        )
        .unwrap();
        created.push(reply["monoId"].as_str().unwrap().to_owned());
    }
    assert_eq!(current_row(cx).created_monos, created);
    let fourth = create_request(&w, "p_cre99999", "api", NOW);
    assert_eq!(
        serve_start(&w, &fourth, &data_with_created(&w, &created, cx), NOW, cx).unwrap(),
        refused("monoCap")
    );
    // The roster tells the primary it may not create another.
    let roster = serve_roster(&w, &data_with_created(&w, &created, cx), cx);
    assert_eq!(roster["canCreateMono"], false);
    // The owner deletes one: a slot is free again.
    let gone = created.remove(1);
    w.manager
        .update(cx, |m, _| m.roster.monos.retain(|mono| mono.id != gone));
    let again = serve_start(
        &w,
        &create_request(&w, "p_cre88888", "api", NOW),
        &data_with_created(&w, &created, cx),
        NOW,
        cx,
    )
    .unwrap();
    assert_eq!(again["state"], "queuedAtMono");
}

/// The data of the executor with the Monos it created listed beside the world's own.
fn data_with_created(w: &World, created: &[String], cx: &mut TestAppContext) -> StaticData {
    let mut data = data(w);
    for id in created {
        let alive = cx.update(|cx| w.manager.read(cx).roster.get(id).is_some());
        if alive {
            data.monos.push(SourceMono {
                id: id.clone(),
                name: "api".into(),
                status: "idle".into(),
                projects: vec![ProjectRef {
                    id: project_id(w),
                    name: "web".into(),
                }],
                owned_sessions: Vec::new(),
                chat_available: true,
            });
        }
    }
    data
}

fn serve_roster(w: &World, data: &StaticData, cx: &mut TestAppContext) -> Value {
    use crate::shell::mobile_peer::{PeerIdentity, PeerRequest, serve};
    let access = cx.update(|cx| super::peer_exec::current(cx).unwrap());
    let request = PeerRequest {
        row: access.row(PEER).unwrap(),
        flags: access.flags,
        deny: access.deny.clone(),
        method: peer_wire::ROSTER.into(),
        params: json!({}),
    };
    let identity = PeerIdentity {
        desktop_id: "desk-1".into(),
        name: "Workstation".into(),
        version: "1".into(),
    };
    cx.update(|cx| serve(&request, data, &identity, &w.manager, NOW, cx))
        .unwrap()
}

#[gpui::test]
fn a_hostile_peer_cannot_widen_its_own_row_through_any_peer_method(cx: &mut TestAppContext) {
    use crate::shell::mobile_peer::{PeerIdentity, PeerRequest, serve};
    let fp = mono::new_id();
    let w = world(cx, "claude");
    let mut both = row(&w, &fp, true, false);
    both.accept_commands = true;
    let flags = PeerFlags {
        accept_peer_commands: true,
        ..STARTS
    };
    install(vec![both.clone()], flags, PeerDenylist::default(), cx);
    let before = (
        cx.update(|cx| super::peer_exec::current(cx).unwrap()),
        cx.update(|cx| w.manager.read(cx).roster.monos.len()),
    );
    let hostile = json!({
        "monoId": "mono-one", "project": project_id(&w), "projectId": project_id(&w),
        "proposalId": "p_hostile1", "sessionId": w.owned, "instruction": START, "createdAt": NOW,
        "monos": ["other", "*new"], "projects": ["other"], "permission": "control",
        "acceptStarts": true, "acceptMonoCreate": true, "acceptCommands": true,
        "createdMonos": ["other"], "createMono": {"name": "x"},
    });
    for entry in monocode_core::mobile::policy::PEER_METHODS {
        let request = PeerRequest {
            row: both.clone(),
            flags,
            deny: PeerDenylist::default(),
            method: entry.name.into(),
            params: hostile.clone(),
        };
        let identity = PeerIdentity {
            desktop_id: "desk-1".into(),
            name: "Workstation".into(),
            version: "1".into(),
        };
        let _ = cx.update(|cx| serve(&request, &data(&w), &identity, &w.manager, NOW, cx));
    }
    // A hostile `createMono` next to a `monoId` is refused as invalid, and nothing was created.
    let after = (
        cx.update(|cx| super::peer_exec::current(cx).unwrap()),
        cx.update(|cx| w.manager.read(cx).roster.monos.len()),
    );
    assert_eq!(
        before, after,
        "the row, the flags, the deny list and the Monos are unchanged"
    );
    assert_eq!(after.0.rows[0], both);
}

// ---- Primary ----

fn start_roster(can_start: bool, can_create: bool) -> RosterResult {
    RosterResult {
        monos: vec![RosterMono {
            mono_id: "m-build".into(),
            name: "Build".into(),
            status: "idle".into(),
            projects: vec![ProjectRef {
                id: "p1".into(),
                name: "api".into(),
            }],
            can_command: true,
            can_start,
            session_ids: vec![12],
        }],
        can_create_mono: can_create,
        projects: vec![
            ProjectRef {
                id: "p1".into(),
                name: "api".into(),
            },
            ProjectRef {
                id: "p9".into(),
                name: "ops".into(),
            },
        ],
        ..Default::default()
    }
}

fn bring_up_with(f: &Fleet, permission: Permission, roster: RosterResult, cx: &mut TestAppContext) {
    up(&f.exec[0], permission);
    poll(f, cx);
    answer(
        &f.exec[0],
        "peer.roster",
        CallResult::Ok(serde_json::to_value(roster).unwrap()),
    );
    poll(f, cx);
}

fn ready_start(cx: &mut TestAppContext) -> Fleet {
    let f = fleet(cx);
    bring_up_with(&f, Permission::Control, start_roster(true, true), cx);
    f
}

fn propose_start(f: &Fleet, extra: Value, cx: &mut TestAppContext) -> Result<Value, String> {
    let mut input =
        json!({"project": "api", "instruction": START, "desktop": "exec-1", "title": "Rate limit"});
    for (key, value) in extra.as_object().unwrap() {
        input[key] = value.clone();
    }
    chief_call(f, "chief.proposeStart", input, cx)
}

fn proposed_start(f: &Fleet, extra: Value, cx: &mut TestAppContext) -> String {
    propose_start(f, extra, cx).unwrap()["proposalId"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[gpui::test]
fn a_remote_start_is_routed_through_the_mono_that_covers_the_project(cx: &mut TestAppContext) {
    let f = ready_start(cx);
    let out = propose_start(&f, json!({}), cx).unwrap();
    assert_eq!(out["status"], "awaitingOwner");
    assert_eq!(out["desktopId"], "exec-1");
    let id = out["proposalId"].as_str().unwrap();
    let p = proposal(&f.w, id, cx);
    assert_eq!(p.route, Route::remote("m-build", "exec-1"));
    assert_eq!(p.route.local_mono(), None);
    assert_eq!(p.surface, Surface::Desktop);
    assert!(matches!(&p.kind, ProposalKind::Start { project, title }
        if project == "p1" && title.as_deref() == Some("Rate limit")));
    assert_eq!(p.project, "api");
    // The project by its id works too, and nothing reached any link or local Mono.
    propose_start(&f, json!({"project": "p1"}), cx).unwrap();
    assert!(sent(&f.exec[0], "peer.start").is_empty());
    cx.update(|cx| {
        assert!(
            f.w.manager
                .read(cx)
                .roster
                .monos
                .iter()
                .all(|m| m.outbox.is_empty())
        );
    });
}

#[gpui::test]
fn a_remote_start_is_refused_at_propose_time_with_the_reason(cx: &mut TestAppContext) {
    // Offline: the link is not connected.
    let f = fleet(cx);
    bring_up_with(&f, Permission::Control, start_roster(true, true), cx);
    down(&f.exec[0]);
    poll(&f, cx);
    let error = propose_start(&f, json!({}), cx).unwrap_err();
    assert!(
        error.contains("offline") || error.contains("connected"),
        "{error}"
    );
    // Read only on that machine.
    let f = fleet(cx);
    bring_up_with(&f, Permission::Read, start_roster(true, true), cx);
    let error = propose_start(&f, json!({}), cx).unwrap_err();
    assert!(error.contains("read only"), "{error}");
    // No Mono takes starts (canStart false): refused, and a create is refused as well unless allowed.
    let f = fleet(cx);
    bring_up_with(&f, Permission::Control, start_roster(false, false), cx);
    let error = propose_start(&f, json!({}), cx).unwrap_err();
    assert!(error.contains("takes starts"), "{error}");
    let error = propose_start(&f, json!({"createMono": true}), cx).unwrap_err();
    assert!(error.contains("does not allow creating"), "{error}");
    // A project the desktop did not share, and a Mono that does not cover it.
    let f = ready_start(cx);
    let error = propose_start(&f, json!({"project": "secrets"}), cx).unwrap_err();
    assert!(error.contains("did not share"), "{error}");
    let error = propose_start(&f, json!({"mono": "m-other"}), cx).unwrap_err();
    assert!(error.contains("not one of the Monos"), "{error}");
    // Nothing was proposed by any refusal.
    cx.update(|cx| assert_eq!(f.w.manager.read(cx).chief_open_count(), 0));
    // The old refusal text is gone.
    assert!(!error.contains("not supported yet"));
}

#[gpui::test]
fn a_start_through_a_new_mono_needs_the_grant_and_no_covering_mono(cx: &mut TestAppContext) {
    let f = fleet(cx);
    bring_up_with(&f, Permission::Control, start_roster(true, true), cx);
    // The project p9 is shared but no Mono covers it: a new Mono may be asked for.
    let out = propose_start(&f, json!({"project": "ops", "createMono": true}), cx).unwrap();
    let id = out["proposalId"].as_str().unwrap();
    let p = proposal(&f.w, id, cx);
    assert!(p.route.is_remote_new_mono());
    assert_eq!(p.route, Route::remote_new_mono("exec-1"));
    // A Mono already covers p1: use it, not a new one. Both at once is refused.
    let error = propose_start(&f, json!({"createMono": true}), cx).unwrap_err();
    assert!(error.contains("already covers"), "{error}");
    let error = propose_start(
        &f,
        json!({"project": "ops", "createMono": true, "mono": "m-build"}),
        cx,
    )
    .unwrap_err();
    assert!(!error.is_empty());
    // Without the grant it is refused at propose time.
    let f = fleet(cx);
    bring_up_with(&f, Permission::Control, start_roster(true, false), cx);
    let error = propose_start(&f, json!({"project": "ops", "createMono": true}), cx).unwrap_err();
    assert!(error.contains("does not allow creating"), "{error}");
}

#[gpui::test]
fn the_card_names_the_machine_the_project_the_new_mono_and_the_full_text(cx: &mut TestAppContext) {
    let f = ready_start(cx);
    let id = proposed_start(&f, json!({}), cx);
    f.w.manager.update(cx, |m, cx| m.chief_sync_cards_now(cx));
    let card = |id: &str, cx: &mut TestAppContext| {
        cx.update(|cx| {
            f.w.manager
                .read(cx)
                .chief_chat()
                .unwrap()
                .read(cx)
                .transcript
                .read(cx)
                .chief_cards()
                .cards
                .get(id)
                .cloned()
                .expect("the card is known")
        })
    };
    let first = card(&id, cx);
    assert_eq!(
        first.route,
        "workstation / Build \u{2192} new session \u{b7} api"
    );
    assert_eq!(first.instruction, START);
    assert!(first.open && first.state == "Waiting for your Send");
    let created = proposed_start(&f, json!({"project": "ops", "createMono": true}), cx);
    f.w.manager.update(cx, |m, cx| m.chief_sync_cards_now(cx));
    let second = card(&created, cx);
    assert_eq!(
        second.route,
        "workstation / new Mono \u{2192} new session \u{b7} ops"
    );
    assert!(second.route.starts_with("workstation"));
}

#[gpui::test]
fn send_writes_one_peer_start_with_the_injected_clock_and_waits_queued_at_peer(
    cx: &mut TestAppContext,
) {
    let f = ready_start(cx);
    let id = proposed_start(&f, json!({}), cx);
    confirm(&f.w, &id, cx).unwrap();
    let p = proposal(&f.w, &id, cx);
    assert_eq!(p.state, ProposalState::QueuedAtPeer);
    assert_eq!(p.confirmed_at, Some(T0));
    let calls = sent(&f.exec[0], "peer.start");
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0],
        json!({
            "proposalId": id,
            "project": "p1",
            "instruction": START,
            "title": "Rate limit",
            "monoId": "m-build",
            "createdAt": T0,
        })
    );
    // Nothing went through the command method, and no local Mono got a message.
    assert!(sent(&f.exec[0], "peer.command.send").is_empty());
    cx.update(|cx| {
        assert!(
            f.w.manager
                .read(cx)
                .roster
                .monos
                .iter()
                .all(|m| m.outbox.is_empty())
        );
    });
    // Accepted: the executor tells which Mono it went through.
    answer(
        &f.exec[0],
        "peer.start",
        CallResult::Ok(json!({"state": "queuedAtMono", "monoId": "m-build"})),
    );
    poll(&f, cx);
    assert_eq!(state_of(&f, &id, cx), ProposalState::QueuedAtMono);
}

#[gpui::test]
fn a_start_through_a_new_mono_sends_a_create_request_and_learns_the_monos_id(
    cx: &mut TestAppContext,
) {
    let f = ready_start(cx);
    let id = proposed_start(&f, json!({"project": "ops", "createMono": true}), cx);
    confirm(&f.w, &id, cx).unwrap();
    let calls = sent(&f.exec[0], "peer.start");
    assert_eq!(calls[0]["createMono"], json!({"name": "ops"}));
    assert!(calls[0].get("monoId").is_none());
    assert_eq!(calls[0]["project"], "p9");
    answer(
        &f.exec[0],
        "peer.start",
        CallResult::Ok(json!({"state": "queuedAtMono", "monoId": "newmono-1"})),
    );
    poll(&f, cx);
    let p = proposal(&f.w, &id, cx);
    assert_eq!(p.state, ProposalState::QueuedAtMono);
    // The route now names the real Mono, still on that desktop.
    assert_eq!(p.route, Route::remote("newmono-1", "exec-1"));
}

#[gpui::test]
fn each_answer_to_a_start_maps_to_the_right_state(cx: &mut TestAppContext) {
    let f = ready_start(cx);
    let cases: Vec<(CallResult, ProposalState)> = vec![
        (
            CallResult::Ok(json!({"state": "queuedAtMono", "monoId": "m-build"})),
            ProposalState::QueuedAtMono,
        ),
        (
            CallResult::Ok(json!({"refused": "startsOff"})),
            ProposalState::Refused("startsOff".into()),
        ),
        (
            CallResult::Ok(json!({"refused": "createOff"})),
            ProposalState::Refused("createOff".into()),
        ),
        (
            CallResult::Ok(json!({"refused": "monoCap"})),
            ProposalState::Refused("monoCap".into()),
        ),
        (
            CallResult::Ok(json!({"refused": "unknownProject"})),
            ProposalState::Refused("unknownProject".into()),
        ),
        (
            CallResult::Failed {
                error: "No access".into(),
                code: Some("revoked".into()),
            },
            ProposalState::Refused("revoked".into()),
        ),
        (CallResult::Lost, ProposalState::Unknown),
        (CallResult::Timeout, ProposalState::Unknown),
        (
            CallResult::Ok(json!({"unexpected": 1})),
            ProposalState::Unknown,
        ),
    ];
    for (result, expected) in cases {
        let id = proposed_start(&f, json!({}), cx);
        confirm(&f.w, &id, cx).unwrap();
        assert_eq!(state_of(&f, &id, cx), ProposalState::QueuedAtPeer);
        answer(&f.exec[0], "peer.start", result.clone());
        poll(&f, cx);
        assert_eq!(state_of(&f, &id, cx), expected, "{result:?}");
    }
}

#[gpui::test]
fn an_offline_send_of_a_start_is_refused_offline_and_nothing_is_queued(cx: &mut TestAppContext) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let f = ready_start(cx);
    let id = proposed_start(&f, json!({}), cx);
    down(&f.exec[0]);
    poll(&f, cx);
    confirm(&f.w, &id, cx).unwrap();
    assert_eq!(
        state_of(&f, &id, cx),
        ProposalState::Refused("offline".into())
    );
    assert!(sent(&f.exec[0], "peer.start").is_empty());
    cx.update(|cx| {
        assert!(
            f.w.manager
                .read(cx)
                .roster
                .monos
                .iter()
                .all(|m| m.outbox.is_empty())
        );
    });
    // The link goes down between the click and the write: the same refusal.
    let f = ready_start(cx);
    let id = proposed_start(&f, json!({}), cx);
    f.exec[0].borrow_mut().state = LinkState::Offline;
    confirm(&f.w, &id, cx).unwrap();
    assert_eq!(
        state_of(&f, &id, cx),
        ProposalState::Refused("offline".into())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_lost_answer_is_unknown_then_resolved_by_status_and_never_sent_again(cx: &mut TestAppContext) {
    let f = ready_start(cx);
    let id = proposed_start(&f, json!({}), cx);
    confirm(&f.w, &id, cx).unwrap();
    answer(&f.exec[0], "peer.start", CallResult::Lost);
    poll(&f, cx);
    assert_eq!(state_of(&f, &id, cx), ProposalState::Unknown);
    // The tick asks the executor what became of it, with the same id.
    set_clock(&f, T0 + 20_000, cx);
    f.w.manager.update(cx, |m, cx| {
        let now = m.peer_now();
        m.peer_tick(now, cx);
    });
    let asked = sent(&f.exec[0], "peer.command.status");
    assert_eq!(asked, vec![json!({"proposalId": id})]);
    answer(
        &f.exec[0],
        "peer.command.status",
        CallResult::Ok(json!({"state": "sent"})),
    );
    poll(&f, cx);
    assert_eq!(state_of(&f, &id, cx), ProposalState::Sent);
    // The start itself was written exactly once.
    assert_eq!(sent(&f.exec[0], "peer.start").len(), 1);
}

#[gpui::test]
fn the_web_cannot_send_a_remote_start_and_nothing_is_written(cx: &mut TestAppContext) {
    let f = ready_start(cx);
    f.w.manager
        .update(cx, |m, cx| m.update_chief(|c| c.allow_web_send = true, cx));
    let id = proposed_start(&f, json!({}), cx);
    let error =
        f.w.manager
            .update(cx, |m, cx| m.chief_confirm(&id, Surface::Web, None, cx))
            .unwrap_err();
    assert!(error.contains("needs_desktop"), "{error}");
    assert!(sent(&f.exec[0], "peer.start").is_empty());
    assert_eq!(state_of(&f, &id, cx), ProposalState::AwaitingOwner);
    // The web view of the proposal is read only: it names the kind and the desktop.
    let web = cx.update(|cx| f.w.manager.read(cx).chief_web_proposals(cx));
    let card = web.iter().find(|p| p["id"] == id.as_str()).unwrap();
    assert_eq!(card["kind"], "start");
    assert_eq!(card["route"]["desktopId"], "exec-1");
}

#[gpui::test]
fn a_changed_snapshot_or_a_read_only_link_at_send_time_refuses_and_keeps_the_card(
    cx: &mut TestAppContext,
) {
    let f = ready_start(cx);
    let id = proposed_start(&f, json!({}), cx);
    // The desktop turned starts off meanwhile: the next roster says so.
    f.w.manager.update(cx, |m, cx| {
        m.peer.hub.links.set_snapshot(
            "exec-1",
            ExecutorSnapshot::new(T0, start_roster(false, false)),
        );
        let _ = cx;
    });
    let error = confirm(&f.w, &id, cx).unwrap_err();
    assert!(error.contains("changed"), "{error}");
    assert_eq!(state_of(&f, &id, cx), ProposalState::AwaitingOwner);
    assert!(sent(&f.exec[0], "peer.start").is_empty());
    // A link that is read only now refuses too.
    let f = ready_start(cx);
    let id = proposed_start(&f, json!({}), cx);
    f.exec[0].borrow_mut().permission = Some(Permission::Read);
    let error = confirm(&f.w, &id, cx).unwrap_err();
    assert!(error.contains("read only"), "{error}");
    assert_eq!(state_of(&f, &id, cx), ProposalState::AwaitingOwner);
}

#[gpui::test]
fn open_remote_starts_count_against_the_cap_of_five(cx: &mut TestAppContext) {
    let f = ready_start(cx);
    for _ in 0..5 {
        proposed_start(&f, json!({}), cx);
    }
    let error = propose_start(&f, json!({}), cx).unwrap_err();
    assert!(error.contains("5") && error.contains("waiting"), "{error}");
}

#[gpui::test]
fn the_primary_audits_the_start_with_the_peer_id_and_the_kind(cx: &mut TestAppContext) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let f = ready_start(cx);
    let id = proposed_start(&f, json!({}), cx);
    confirm(&f.w, &id, cx).unwrap();
    answer(
        &f.exec[0],
        "peer.start",
        CallResult::Ok(json!({"refused": "startsOff"})),
    );
    poll(&f, cx);
    let lines = audit::read_recent(&dir, 200);
    let line = lines
        .iter()
        .find(|l| l["event"] == "peer_start_refused")
        .expect("the refusal is audited");
    assert_eq!(line["transport"], "peer");
    assert_eq!(line["method"], "peer.start");
    assert_eq!(line["reason"], "startsOff");
    assert_eq!(line["commandId"], id.as_str());
    assert_eq!(line["deviceId"], "peer-1");
    let text = serde_json::to_string(&lines).unwrap();
    assert!(!text.contains(START), "the instruction is never logged");
    // The Chief's own log carries the proposal with its route (the machine id) and kind.
    let chief_log = cx.update(|cx| f.w.manager.read(cx).chief_log_path());
    let logged = std::fs::read_to_string(chief_log).unwrap();
    assert!(logged.contains("\"desktopId\":\"exec-1\"") && logged.contains("\"type\":\"start\""));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn chief_desktops_says_whether_a_start_or_a_new_mono_is_possible(cx: &mut TestAppContext) {
    let f = ready_start(cx);
    let out = chief_call(&f, "chief.desktops", json!({}), cx).unwrap();
    let first = &out["desktops"][0];
    assert_eq!(first["canStart"], true);
    assert_eq!(first["canCreateMono"], true);
    let f = fleet(cx);
    bring_up_with(&f, Permission::Control, start_roster(false, false), cx);
    let out = chief_call(&f, "chief.desktops", json!({}), cx).unwrap();
    assert_eq!(out["desktops"][0]["canStart"], false);
    assert_eq!(out["desktops"][0]["canCreateMono"], false);
}

#[gpui::test]
fn a_remote_start_never_resolves_to_a_local_mono_or_the_reserved_id(cx: &mut TestAppContext) {
    let f = ready_start(cx);
    // The route of a created Mono is the reserved id on that desktop; no local Mono has it.
    let route = Route::remote_new_mono("exec-1");
    assert!(route.local_mono().is_none() && route.remote_desktop() == Some("exec-1"));
    cx.update(|cx| {
        assert!(
            f.w.manager
                .read(cx)
                .roster
                .get(core_chief::NEW_MONO_ID)
                .is_none()
        )
    });
    // A Mono that names the reserved id in a roster is dropped from the snapshot.
    let mut listed = start_roster(true, true);
    listed.monos[0].mono_id = core_chief::NEW_MONO_ID.into();
    assert!(ExecutorSnapshot::new(T0, listed).monos.is_empty());
}
