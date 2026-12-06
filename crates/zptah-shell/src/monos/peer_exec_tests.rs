//! The executor side of the desktop peers feature in the Monos manager: a command from a primary
//! desktop is validated, stored under a fresh local id and queued at its Mono; the Mono's bound
//! send finds it with the Chief off and admits the peer again; a revoke ends what was not sent.
//! No test sleeps: the clock is a parameter and the peer rows are a test override of the host.
use super::chief_command_tests::{TEXT, bound_send, open_mono_chat, outbox, propose, session_view};
use super::chief_tests::{World, world, world_with};
use super::peer_exec::{PeerAccess, PeerAccessOverride, SweepScope};
use super::*;
use gpui::TestAppContext;
use monocode_core::mobile::{
    DeviceKind, Permission, audit,
    host::Device,
    peer_access::PeerDenylist,
    peer_link::executor::{ExecutorData, SourceExchange, SourceMono, SourceSession, StaticData},
    peer_wire::{CommandSend, ProjectRef, SendReply},
    policy::PeerFlags,
};
use monocode_core::mono::chief::{self as core_chief, ProposalState, Route, Surface};
use monocode_core::mono::peer_commands::CLOCK_WINDOW_MS;
use serde_json::Value;

const PEER: &str = "22222222-2222-2222-2222-222222222222";
const OTHER_PEER: &str = "33333333-3333-3333-3333-333333333333";
const NOW: u64 = 1_700_000_000_000;
const ON: PeerFlags = PeerFlags {
    enabled: true,
    accept_peer_commands: true,
    accept_peer_starts: false,
    accept_peer_direct: false,
};

fn project_id(w: &World) -> String {
    crate::shell::Shell::mobile_project_id(&w.project)
}

/// A confirmed peer row with `control`, "Accept commands" as asked, and the world's Mono and
/// project as its selection. `fingerprint` is unique per test, so audit lines can be told apart.
fn row(
    w: &World,
    peer_id: &str,
    fingerprint: &str,
    permission: Permission,
    accept: bool,
) -> Device {
    Device {
        id: format!("row-{peer_id}"),
        name: "Studio".into(),
        fingerprint: fingerprint.into(),
        push: None,
        kind: DeviceKind::Peer,
        permission,
        projects: Some(vec![project_id(w)]),
        monos: Some(vec!["mono-one".into()]),
        server_device_id: Some(peer_id.into()),
        created_at: Some(1),
        last_seen: None,
        accept_commands: accept,
        read_sessions: false,
        accept_starts: false,
        accept_mono_create: false,
        created_monos: Vec::new(),
        accept_direct: false,
    }
}

fn control_row(w: &World, fingerprint: &str) -> Device {
    row(w, PEER, fingerprint, Permission::Control, true)
}

/// This executor's data: the Mono owns `w.owned`; `w.free` belongs to nobody.
fn data(w: &World) -> StaticData {
    let session = |id: i64, title: &str| SourceSession {
        id,
        title: title.into(),
        project_id: project_id(w),
        project: "web".into(),
        branch: Some("main".into()),
        busy: false,
        updated_at: 5,
    };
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
        sessions: vec![
            session(w.owned, "owned session"),
            session(w.free, "free session"),
        ],
        ..Default::default()
    }
}

fn request(w: &World, id: &str, created_at: u64) -> CommandSend {
    CommandSend {
        proposal_id: id.into(),
        mono_id: "mono-one".into(),
        session_id: w.owned,
        instruction: TEXT.into(),
        created_at,
    }
}

fn install(rows: Vec<Device>, flags: PeerFlags, cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(PeerAccessOverride(PeerAccess {
            flags,
            rows,
            deny: PeerDenylist::default(),
        }))
    });
}

#[allow(clippy::too_many_arguments)]
fn send_with(
    w: &World,
    request: &CommandSend,
    row: &Device,
    flags: PeerFlags,
    deny: &PeerDenylist,
    data: &StaticData,
    now: u64,
    cx: &mut TestAppContext,
) -> SendReply {
    w.manager.update(cx, |m, cx| {
        m.peer_command_send(request, row, &flags, deny, data, now, cx)
    })
}

fn send(w: &World, id: &str, row: &Device, cx: &mut TestAppContext) -> SendReply {
    send_with(
        w,
        &request(w, id, NOW),
        row,
        ON,
        &PeerDenylist::default(),
        &data(w),
        NOW,
        cx,
    )
}

fn commands(
    w: &World,
    cx: &mut TestAppContext,
) -> Vec<monocode_core::mono::peer_commands::PeerCommand> {
    cx.update(|cx| w.manager.read(cx).roster.peer_commands.clone())
}

fn refused(reason: &str) -> SendReply {
    SendReply::Refused(reason.into())
}

fn log_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("peer-audit-{}", mono::new_id()))
}

/// The audit lines of one peer, by the key fingerprint prefix, oldest first.
fn lines_of(dir: &std::path::Path, fingerprint: &str) -> Vec<Value> {
    let prefix: String = fingerprint.chars().take(8).collect();
    let mut lines: Vec<Value> = audit::read_recent(dir, 200)
        .into_iter()
        .filter(|line| line["fingerprint"] == prefix.as_str())
        .collect();
    lines.reverse();
    lines
}

fn fingerprint() -> String {
    mono::new_id()
}

// ---- peer.command.send ----

#[gpui::test]
fn an_accepted_command_is_stored_under_a_fresh_id_and_queued_at_its_mono(cx: &mut TestAppContext) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let fp = fingerprint();
    let w = world(cx, "claude");
    let row = control_row(&w, &fp);
    assert_eq!(send(&w, "p_aaaaaaaa", &row, cx), SendReply::QueuedAtMono);
    let stored = commands(&w, cx);
    assert_eq!(stored.len(), 1);
    let command = &stored[0];
    assert_eq!(
        (command.peer_id.as_str(), command.remote_id.as_str()),
        (PEER, "p_aaaaaaaa")
    );
    assert_ne!(command.proposal.id, "p_aaaaaaaa", "a fresh local id");
    assert_eq!(command.proposal.surface, Surface::Peer);
    assert_eq!(command.proposal.state, ProposalState::QueuedAtMono);
    assert_eq!(command.proposal.route, Route::local("mono-one"));
    assert_eq!(command.proposal.session_id, Some(w.owned));
    // The Chief's own history is untouched.
    cx.update(|cx| assert!(w.manager.read(cx).chief_proposals().is_empty()));
    // The Mono's message: the usual header, the source line and the local id.
    let queue = outbox(&w, "mono-one", cx);
    let message = queue
        .iter()
        .find(|m| Some(&m.id) == command.proposal.outbox_id.as_ref())
        .expect("the command is in the Mono's outbox");
    assert!(message.internal);
    assert!(
        message.text.starts_with(core_chief::HEADER),
        "{}",
        message.text
    );
    assert!(
        message
            .text
            .contains("From Studio, confirmed by the owner there"),
        "{}",
        message.text
    );
    assert!(message.text.contains(&command.proposal.id) && message.text.contains(TEXT));
    // Saved with the roster (the write runs on the background executor), and audited with ids only.
    cx.run_until_parked();
    let saved = Roster::load(&locked(&w.store).unwrap()).unwrap();
    assert_eq!(saved.peer_commands.len(), 1);
    let events: Vec<String> = lines_of(&dir, &fp)
        .iter()
        .map(|l| l["event"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(events, ["peer_command_received", "peer_command_accepted"]);
    let text = serde_json::to_string(&lines_of(&dir, &fp)).unwrap();
    assert!(!text.contains(TEXT), "the instruction is never logged");
    assert!(text.contains("p_aaaaaaaa") && text.contains(&command.proposal.id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_replay_returns_the_first_answer_and_does_nothing(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let row = control_row(&w, &fp);
    assert_eq!(send(&w, "p_aaaaaaaa", &row, cx), SendReply::QueuedAtMono);
    let before = (commands(&w, cx), outbox(&w, "mono-one", cx).len());
    // The same key again, even with other text and a later clock inside the window.
    let mut again = request(&w, "p_aaaaaaaa", NOW + 1000);
    again.instruction = "Something else".into();
    let reply = send_with(
        &w,
        &again,
        &row,
        ON,
        &PeerDenylist::default(),
        &data(&w),
        NOW + 1000,
        cx,
    );
    assert_eq!(reply, SendReply::QueuedAtMono);
    assert_eq!(commands(&w, cx), before.0);
    assert_eq!(outbox(&w, "mono-one", cx).len(), before.1);
}

#[gpui::test]
fn the_clock_window_follows_the_injected_clock(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let row = control_row(&w, &fp);
    let try_at = |id: &str, created: u64, now: u64, cx: &mut TestAppContext| {
        send_with(
            &w,
            &request(&w, id, created),
            &row,
            ON,
            &PeerDenylist::default(),
            &data(&w),
            now,
            cx,
        )
    };
    assert_eq!(
        try_at("p_00000001", NOW - CLOCK_WINDOW_MS - 1, NOW, cx),
        refused("clock")
    );
    assert_eq!(
        try_at("p_00000002", NOW + CLOCK_WINDOW_MS + 1, NOW, cx),
        refused("clock")
    );
    assert!(commands(&w, cx).is_empty());
    // On the edge it is still inside the window; moving the clock moves the window.
    assert_eq!(
        try_at("p_00000003", NOW - CLOCK_WINDOW_MS, NOW, cx),
        SendReply::QueuedAtMono
    );
    assert_eq!(
        try_at("p_00000004", NOW, NOW + CLOCK_WINDOW_MS + 1, cx),
        refused("clock")
    );
    assert_eq!(commands(&w, cx).len(), 1);
}

#[gpui::test]
fn a_command_outside_the_selection_or_not_owned_is_refused_and_nothing_is_stored(
    cx: &mut TestAppContext,
) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let mut other_mono = control_row(&w, &fp);
    other_mono.monos = Some(vec!["mono-elsewhere".into()]);
    assert_eq!(
        send(&w, "p_00000001", &other_mono, cx),
        refused("notSelected")
    );
    let mut other_project = control_row(&w, &fp);
    other_project.projects = Some(vec!["not-this-project".into()]);
    assert_eq!(
        send(&w, "p_00000002", &other_project, cx),
        refused("notSelected")
    );
    // Inside the selection but the session is nobody's, or the Mono does not exist here.
    let row = control_row(&w, &fp);
    let mut free = request(&w, "p_00000003", NOW);
    free.session_id = w.free;
    assert_eq!(
        send_with(
            &w,
            &free,
            &row,
            ON,
            &PeerDenylist::default(),
            &data(&w),
            NOW,
            cx
        ),
        refused("unknownSession")
    );
    let mut ghost_row = control_row(&w, &fp);
    ghost_row.monos = Some(vec!["mono-ghost".into()]);
    let mut ghost = request(&w, "p_00000004", NOW);
    ghost.mono_id = "mono-ghost".into();
    assert_eq!(
        send_with(
            &w,
            &ghost,
            &ghost_row,
            ON,
            &PeerDenylist::default(),
            &data(&w),
            NOW,
            cx
        ),
        refused("unknownMono")
    );
    assert!(commands(&w, cx).is_empty());
    assert!(outbox(&w, "mono-one", cx).is_empty());
}

#[gpui::test]
fn every_admission_check_refuses_with_its_reason_and_writes_an_audit_line(cx: &mut TestAppContext) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let fp = fingerprint();
    let w = world(cx, "claude");
    let go =
        |id: &str, row: &Device, flags: PeerFlags, deny: &PeerDenylist, cx: &mut TestAppContext| {
            send_with(
                &w,
                &request(&w, id, NOW),
                row,
                flags,
                deny,
                &data(&w),
                NOW,
                cx,
            )
        };
    let none = PeerDenylist::default();
    let reader = row(&w, PEER, &fp, Permission::Read, true);
    assert_eq!(
        go("p_00000001", &reader, ON, &none, cx),
        refused("readOnly")
    );
    let off = row(&w, PEER, &fp, Permission::Control, false);
    assert_eq!(
        go("p_00000002", &off, ON, &none, cx),
        refused("notAccepting")
    );
    let control = control_row(&w, &fp);
    let toggle_off = PeerFlags {
        enabled: true,
        accept_peer_commands: false,
        accept_peer_starts: false,
        accept_peer_direct: false,
    };
    assert_eq!(
        go("p_00000003", &control, toggle_off, &none, cx),
        refused("notAccepting")
    );
    assert_eq!(
        go("p_00000004", &control, PeerFlags::default(), &none, cx),
        refused("disabled")
    );
    let mut denied = PeerDenylist::default();
    denied.add(&fp, 1);
    assert_eq!(
        go("p_00000005", &control, ON, &denied, cx),
        refused("revoked")
    );
    assert_eq!(go("nope", &control, ON, &none, cx), refused("invalid"));
    let mut empty = request(&w, "p_00000006", NOW);
    empty.instruction = "   ".into();
    assert_eq!(
        send_with(&w, &empty, &control, ON, &none, &data(&w), NOW, cx),
        refused("invalid")
    );
    assert!(commands(&w, cx).is_empty());
    let refusals: Vec<String> = lines_of(&dir, &fp)
        .iter()
        .filter(|l| l["event"] == "peer_command_refused")
        .map(|l| l["outcome"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        refusals,
        [
            "denied:readOnly",
            "denied:notAccepting",
            "denied:notAccepting",
            "denied:disabled",
            "denied:revoked",
            "denied:invalid",
            "denied:invalid"
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn the_twenty_first_command_in_ten_minutes_is_refused_and_not_stored(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let row = control_row(&w, &fp);
    for n in 0..20 {
        let id = format!("p_{n:08x}");
        assert_eq!(send(&w, &id, &row, cx), SendReply::QueuedAtMono, "{id}");
    }
    assert_eq!(send(&w, "p_000000ff", &row, cx), refused("rate"));
    assert_eq!(commands(&w, cx).len(), 20);
    // Another peer has its own allowance.
    let other = Device {
        server_device_id: Some(OTHER_PEER.into()),
        ..control_row(&w, &fp)
    };
    assert_eq!(send(&w, "p_000000fe", &other, cx), SendReply::QueuedAtMono);
}

#[gpui::test]
fn a_local_proposal_and_a_peer_command_with_the_same_id_do_not_collide(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let local = propose(&w, w.owned, None, cx).unwrap()["proposalId"]
        .as_str()
        .unwrap()
        .to_owned();
    let row = control_row(&w, &fp);
    assert_eq!(send(&w, &local, &row, cx), SendReply::QueuedAtMono);
    let stored = commands(&w, cx);
    assert_eq!(stored[0].remote_id, local);
    assert_ne!(stored[0].proposal.id, local);
    cx.update(|cx| {
        let m = w.manager.read(cx);
        assert_eq!(m.chief_proposals().len(), 1);
        assert_eq!(m.chief_proposals()[0].id, local);
        assert_eq!(m.chief_proposals()[0].state, ProposalState::AwaitingOwner);
        assert_eq!(
            m.find_proposal(&stored[0].proposal.id).unwrap().surface,
            Surface::Peer
        );
        assert_eq!(m.find_proposal(&local).unwrap().surface, Surface::Desktop);
    });
}

#[gpui::test]
fn the_chief_cannot_cancel_edit_or_send_a_peer_command(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let row = control_row(&w, &fp);
    assert_eq!(send(&w, "p_aaaaaaaa", &row, cx), SendReply::QueuedAtMono);
    let id = commands(&w, cx)[0].proposal.id.clone();
    let cancel = w.manager.update(cx, |m, cx| m.chief_cancel(&id, cx));
    assert_eq!(cancel, Err("Remote commands are read only".to_owned()));
    let edit = w.manager.update(cx, |m, cx| m.chief_edit(&id, "x", cx));
    assert_eq!(edit, Err("Remote commands are read only".to_owned()));
    let send_now = w
        .manager
        .update(cx, |m, cx| m.chief_confirm(&id, Surface::Desktop, None, cx));
    assert_eq!(send_now, Err("Remote commands are read only".to_owned()));
    assert_eq!(
        commands(&w, cx)[0].proposal.state,
        ProposalState::QueuedAtMono
    );
}

// ---- The Mono's bound send ----

/// A command accepted from the peer, with the Mono's chat open and busy first (as in the Chief's
/// tests), so the queued message waits in the outbox instead of being started.
fn accepted(w: &World, fp: &str, cx: &mut TestAppContext) -> String {
    open_mono_chat(w, cx);
    let row = control_row(w, fp);
    install(vec![row.clone()], ON, cx);
    assert_eq!(send(w, "p_aaaaaaaa", &row, cx), SendReply::QueuedAtMono);
    commands(w, cx)[0].proposal.id.clone()
}

fn state_of(w: &World, id: &str, cx: &mut TestAppContext) -> ProposalState {
    cx.update(|cx| w.manager.read(cx).find_proposal(id).unwrap().state.clone())
}

#[gpui::test]
fn with_the_chief_off_a_bound_send_finds_the_command_and_passes_the_check(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world_with(cx, "claude", |roster, _| roster.chief = None);
    cx.update(|cx| assert!(w.manager.read(cx).roster.chief.is_none()));
    let view = session_view(&w, w.owned, cx);
    view.update(cx, |v, cx| v.load(cx));
    cx.run_until_parked();
    let id = accepted(&w, &fp, cx);
    let reply = bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).unwrap();
    assert_eq!(reply, serde_json::json!({"accepted": true}));
    assert_eq!(state_of(&w, &id, cx), ProposalState::Sent);
    cx.update(|cx| assert_eq!(view.read(cx).test_launched(), vec![TEXT.to_owned()]));
    // Once only, and the changed text of another send is refused.
    let error = bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).unwrap_err();
    assert!(error.contains("already used"), "{error}");
    // A proposal id nobody knows is refused.
    assert!(bound_send(&w, w.mono_chat, w.owned, TEXT, "p_00000000", cx).is_err());
}

#[gpui::test]
fn a_bound_send_that_does_not_match_the_peer_command_is_refused(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    let error = bound_send(&w, w.mono_chat, w.owned, "Another text", &id, cx).unwrap_err();
    assert!(error.contains("unchanged"), "{error}");
    assert!(matches!(state_of(&w, &id, cx), ProposalState::Refused(_)));
}

#[gpui::test]
fn the_bound_send_checks_the_peer_again_and_fails_the_command_when_it_lost_access(
    cx: &mut TestAppContext,
) {
    let fp = fingerprint();
    for lost in [
        "row gone",
        "feature off",
        "read only",
        "commands off",
        "denied",
    ] {
        let w = world(cx, "claude");
        let id = accepted(&w, &fp, cx);
        let mut access = PeerAccess {
            flags: ON,
            rows: vec![control_row(&w, &fp)],
            deny: PeerDenylist::default(),
        };
        match lost {
            "row gone" => access.rows.clear(),
            "feature off" => access.flags.enabled = false,
            "read only" => access.rows[0].permission = Permission::Read,
            "commands off" => access.rows[0].accept_commands = false,
            _ => access.deny.add(&fp, 1),
        }
        cx.update(|cx| cx.set_global(PeerAccessOverride(access)));
        let error = bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).unwrap_err();
        assert!(error.contains("no longer allowed"), "{lost}: {error}");
        assert_eq!(
            state_of(&w, &id, cx),
            ProposalState::Failed("revoked".into()),
            "{lost}"
        );
        // A later attempt is refused too.
        assert!(
            bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).is_err(),
            "{lost}"
        );
    }
}

#[gpui::test]
fn without_a_way_to_read_the_peer_the_bound_send_is_refused(cx: &mut TestAppContext) {
    // No host and no override: nothing can be admitted.
    let fp = fingerprint();
    let w = world(cx, "claude");
    open_mono_chat(&w, cx);
    let row = control_row(&w, &fp);
    assert_eq!(send(&w, "p_aaaaaaaa", &row, cx), SendReply::QueuedAtMono);
    let id = commands(&w, cx)[0].proposal.id.clone();
    assert!(bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).is_err());
    assert_eq!(
        state_of(&w, &id, cx),
        ProposalState::Failed("revoked".into())
    );
}

// ---- The store follows the Mono's queue ----

#[gpui::test]
fn a_lost_outbox_message_or_mono_fails_the_peer_command(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    let outbox_id = commands(&w, cx)[0].proposal.outbox_id.clone().unwrap();
    w.manager
        .update(cx, |m, cx| m.chief_outbox_lost(&outbox_id, "discarded", cx));
    assert_eq!(
        state_of(&w, &id, cx),
        ProposalState::Failed("discarded".into())
    );
    // The Mono deleted or reset.
    let row = control_row(&w, &fp);
    assert_eq!(send(&w, "p_bbbbbbbb", &row, cx), SendReply::QueuedAtMono);
    let second = commands(&w, cx)[1].proposal.id.clone();
    w.manager.update(cx, |m, cx| {
        m.chief_mono_lost("mono-one", false, "The Mono was deleted", cx)
    });
    assert_eq!(
        state_of(&w, &second, cx),
        ProposalState::Failed("The Mono was deleted".into())
    );
}

#[gpui::test]
fn a_reset_keeps_the_command_whose_message_is_still_queued(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    w.manager.update(cx, |m, cx| {
        m.chief_mono_lost("mono-one", true, "The Mono's conversation was reset", cx)
    });
    assert_eq!(state_of(&w, &id, cx), ProposalState::QueuedAtMono);
}

#[gpui::test]
fn on_load_a_queued_peer_command_whose_message_is_gone_becomes_interrupted(
    cx: &mut TestAppContext,
) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    w.manager.update(cx, |m, _| {
        m.roster.get_mut("mono-one").unwrap().outbox.clear();
    });
    w.manager.update(cx, |m, cx| m.chief_fix_interrupted(cx));
    assert_eq!(
        state_of(&w, &id, cx),
        ProposalState::Failed("interrupted".into())
    );
}

// ---- The revoke sweep ----

fn peer_scope<'a>(fp: &'a str) -> SweepScope<'a> {
    SweepScope::Peer {
        peer_id: PEER,
        fingerprint: fp,
    }
}

#[gpui::test]
fn a_revoke_removes_the_queued_message_fails_the_command_and_refuses_the_later_send(
    cx: &mut TestAppContext,
) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let fp = fingerprint();
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    let outbox_id = commands(&w, cx)[0].proposal.outbox_id.clone().unwrap();
    assert!(outbox(&w, "mono-one", cx).iter().any(|m| m.id == outbox_id));
    let ended = w
        .manager
        .update(cx, |m, cx| m.peer_revoke_sweep(peer_scope(&fp), cx));
    assert_eq!(ended, 1);
    assert!(!outbox(&w, "mono-one", cx).iter().any(|m| m.id == outbox_id));
    assert_eq!(
        state_of(&w, &id, cx),
        ProposalState::Failed("revoked".into())
    );
    // The row is gone in the host too: the Mono's later send is refused.
    install(Vec::new(), ON, cx);
    assert!(bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).is_err());
    // Saved, and audited with the count.
    let saved = Roster::load(&locked(&w.store).unwrap()).unwrap();
    assert_eq!(
        saved.peer_commands[0].proposal.state,
        ProposalState::Failed("revoked".into())
    );
    let sweep = lines_of(&dir, &fp)
        .into_iter()
        .find(|l| l["event"] == "peer_revoke_sweep" && l["deviceId"] == PEER)
        .expect("the sweep is audited");
    assert_eq!(sweep["count"], 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_revoke_removes_a_command_waiting_in_the_session_queue(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let view = session_view(&w, w.owned, cx);
    view.update(cx, |v, cx| v.load(cx));
    cx.run_until_parked();
    super::chief_command_tests::set_busy(&w, w.owned, true, cx);
    let id = accepted(&w, &fp, cx);
    bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).unwrap();
    assert_eq!(state_of(&w, &id, cx), ProposalState::QueuedInSession);
    let queued = commands(&w, cx)[0].proposal.follow_up_id.clone().unwrap();
    cx.update(|cx| assert_eq!(view.read(cx).test_queued_follow_ups(), vec![queued.clone()]));
    w.manager
        .update(cx, |m, cx| m.peer_revoke_sweep(peer_scope(&fp), cx));
    cx.update(|cx| assert!(view.read(cx).test_queued_follow_ups().is_empty()));
    assert_eq!(
        state_of(&w, &id, cx),
        ProposalState::Failed("revoked".into())
    );
}

#[gpui::test]
fn a_revoke_does_not_fail_a_command_the_provider_is_already_taking(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let view = session_view(&w, w.owned, cx);
    view.update(cx, |v, cx| v.load(cx));
    cx.run_until_parked();
    super::chief_command_tests::set_busy(&w, w.owned, true, cx);
    let id = accepted(&w, &fp, cx);
    bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).unwrap();
    let queued = commands(&w, cx)[0].proposal.follow_up_id.clone().unwrap();
    view.update(cx, |v, _| v.test_mark_sending(&queued));
    let ended = w
        .manager
        .update(cx, |m, cx| m.peer_revoke_sweep(peer_scope(&fp), cx));
    // Not claimed as revoked: it is on its way to the provider and resolves as sent.
    assert_eq!(ended, 0);
    assert_eq!(state_of(&w, &id, cx), ProposalState::Sent);
    // The live view's queue was not edited.
    cx.update(|cx| assert_eq!(view.read(cx).test_queued_follow_ups(), vec![queued.clone()]));
    // The resolution is saved.
    cx.run_until_parked();
    let saved = Roster::load(&locked(&w.store).unwrap()).unwrap();
    assert_eq!(saved.peer_commands[0].proposal.state, ProposalState::Sent);
}

#[gpui::test]
fn a_revoke_leaves_a_sent_command_as_history(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let view = session_view(&w, w.owned, cx);
    view.update(cx, |v, cx| v.load(cx));
    cx.run_until_parked();
    let id = accepted(&w, &fp, cx);
    bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).unwrap();
    assert_eq!(state_of(&w, &id, cx), ProposalState::Sent);
    let ended = w
        .manager
        .update(cx, |m, cx| m.peer_revoke_sweep(peer_scope(&fp), cx));
    assert_eq!(ended, 0);
    assert_eq!(state_of(&w, &id, cx), ProposalState::Sent);
}

#[gpui::test]
fn turning_the_feature_off_sweeps_every_peer(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let first = control_row(&w, &fp);
    let second = Device {
        server_device_id: Some(OTHER_PEER.into()),
        ..control_row(&w, &fp)
    };
    install(vec![first.clone(), second.clone()], ON, cx);
    assert_eq!(send(&w, "p_aaaaaaaa", &first, cx), SendReply::QueuedAtMono);
    assert_eq!(send(&w, "p_bbbbbbbb", &second, cx), SendReply::QueuedAtMono);
    let ended = w
        .manager
        .update(cx, |m, cx| m.peer_revoke_sweep(SweepScope::All, cx));
    assert_eq!(ended, 2);
    for command in commands(&w, cx) {
        assert_eq!(
            command.proposal.state,
            ProposalState::Failed("revoked".into())
        );
    }
    assert!(outbox(&w, "mono-one", cx).is_empty());
}

#[gpui::test]
fn the_timer_sweep_ends_only_the_commands_of_a_peer_no_longer_served(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let first = control_row(&w, &fp);
    let second = Device {
        server_device_id: Some(OTHER_PEER.into()),
        ..control_row(&w, &fp)
    };
    install(vec![first.clone(), second.clone()], ON, cx);
    assert_eq!(send(&w, "p_aaaaaaaa", &first, cx), SendReply::QueuedAtMono);
    assert_eq!(send(&w, "p_bbbbbbbb", &second, cx), SendReply::QueuedAtMono);
    // Nothing changed: nothing ends.
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 0);
    // The second peer's row disappeared (a server revoke seen through the grants refresh).
    install(vec![first.clone()], ON, cx);
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 1);
    let states: Vec<(String, ProposalState)> = commands(&w, cx)
        .into_iter()
        .map(|c| (c.peer_id, c.proposal.state))
        .collect();
    assert_eq!(
        states,
        [
            (PEER.to_owned(), ProposalState::QueuedAtMono),
            (
                OTHER_PEER.to_owned(),
                ProposalState::Failed("revoked".into())
            )
        ]
    );
    // The feature switched off: the rest ends.
    install(vec![first], PeerFlags::default(), cx);
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 1);
}

#[gpui::test]
fn the_timer_sweep_does_nothing_without_a_host(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let row = control_row(&w, &fp);
    assert_eq!(send(&w, "p_aaaaaaaa", &row, cx), SendReply::QueuedAtMono);
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 0);
    assert_eq!(
        commands(&w, cx)[0].proposal.state,
        ProposalState::QueuedAtMono
    );
}

// ---- The answers of the peer methods ----

use crate::shell::mobile_peer::{PeerIdentity, PeerRequest, serve};
use monocode_core::mobile::{
    peer_wire,
    policy::{self, Code, Denial},
};
use serde_json::json;

fn identity() -> PeerIdentity {
    PeerIdentity {
        desktop_id: "desk-1".into(),
        name: "Workstation".into(),
        version: "1.2.3".into(),
    }
}

fn serve_as(
    w: &World,
    row: &Device,
    method: &str,
    params: Value,
    data: &dyn ExecutorData,
    now: u64,
    cx: &mut TestAppContext,
) -> Result<Value, Denial> {
    let request = PeerRequest {
        row: row.clone(),
        flags: ON,
        deny: PeerDenylist::default(),
        method: method.into(),
        params,
    };
    cx.update(|cx| serve(&request, data, &identity(), &w.manager, now, cx))
}

fn code(result: Result<Value, Denial>) -> Option<Code> {
    result.err().map(|denial| denial.code)
}

/// The world's data with a second Mono and project outside the peer's selection, and a title
/// that carries an invisible character and a password.
fn wide_data(w: &World) -> StaticData {
    let mut data = data(w);
    data.sessions[0].title = "Fix\u{200b} the login password: hunter2".into();
    data.sessions[0].branch = Some("feature/login".into());
    data.monos.push(SourceMono {
        id: "mono-two".into(),
        name: "Borealis".into(),
        status: "busy".into(),
        projects: vec![ProjectRef {
            id: "other-project".into(),
            name: "elsewhere".into(),
        }],
        owned_sessions: vec![w.free, 9_999],
        chat_available: true,
    });
    data.sessions.push(SourceSession {
        id: 9_999,
        title: "Secret plans".into(),
        project_id: "other-project".into(),
        project: "elsewhere".into(),
        branch: None,
        busy: true,
        updated_at: 9,
    });
    data
}

#[gpui::test]
fn the_roster_and_the_status_show_only_the_selection_and_clean_text(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let row = control_row(&w, &fp);
    let data = wide_data(&w);
    let roster = serve_as(&w, &row, peer_wire::ROSTER, json!({}), &data, NOW, cx).unwrap();
    let monos = roster["monos"].as_array().unwrap();
    assert_eq!(monos.len(), 1);
    assert_eq!(monos[0]["monoId"], "mono-one");
    assert_eq!(monos[0]["canCommand"], true);
    assert_eq!(monos[0]["sessionIds"], json!([w.owned]));
    assert!(!roster.to_string().contains("Borealis"), "{roster}");
    let status = serve_as(&w, &row, peer_wire::STATUS, json!({}), &data, NOW, cx).unwrap();
    let rows = status["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{status}");
    assert_eq!(rows[0]["sessionId"], w.owned);
    assert_eq!(rows[0]["owners"], json!(["mono-one"]));
    let title = rows[0]["title"].as_str().unwrap();
    assert!(!title.contains('\u{200b}'), "{title}");
    assert!(!title.contains("hunter2"), "{title}");
    assert!(!status.to_string().contains("Secret plans"));
    // Asking for what is outside the selection is refused, not answered empty.
    for params in [
        json!({"monoId": "mono-two"}),
        json!({"project": "other-project"}),
    ] {
        assert_eq!(
            code(serve_as(
                &w,
                &row,
                peer_wire::STATUS,
                params,
                &data,
                NOW,
                cx
            )),
            Some(Code::NotSelected)
        );
    }
}

#[gpui::test]
fn hello_names_this_desktop_and_a_read_only_peer_may_read(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let reader = row(&w, PEER, &fp, Permission::Read, false);
    let hello = serve_as(
        &w,
        &reader,
        peer_wire::HELLO,
        json!({"proto": 1, "name": "Laptop"}),
        &data(&w),
        NOW,
        cx,
    )
    .unwrap();
    assert_eq!(hello["desktopId"], "desk-1");
    assert_eq!(hello["name"], "Workstation");
    assert_eq!(hello["version"], "1.2.3");
    let roster = serve_as(
        &w,
        &reader,
        peer_wire::ROSTER,
        json!({}),
        &data(&w),
        NOW,
        cx,
    )
    .unwrap();
    assert_eq!(roster["monos"][0]["canCommand"], false);
    let send = json!({
        "proposalId": "p_aaaaaaaa", "monoId": "mono-one", "sessionId": w.owned,
        "instruction": TEXT, "createdAt": NOW
    });
    assert_eq!(
        code(serve_as(
            &w,
            &reader,
            peer_wire::COMMAND_SEND,
            send,
            &data(&w),
            NOW,
            cx
        )),
        Some(Code::ReadOnly)
    );
    assert!(commands(&w, cx).is_empty());
}

#[gpui::test]
fn every_other_method_and_a_row_without_a_selection_is_denied(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let row = control_row(&w, &fp);
    for entry in policy::METHODS {
        assert_eq!(
            code(serve_as(
                &w,
                &row,
                entry.name,
                json!({}),
                &data(&w),
                NOW,
                cx
            )),
            Some(Code::Forbidden),
            "{}",
            entry.name
        );
    }
    assert!(policy::METHODS.iter().any(|e| e.name.starts_with("chief.")));
    assert_eq!(
        code(serve_as(
            &w,
            &row,
            "peer.nothing",
            json!({}),
            &data(&w),
            NOW,
            cx
        )),
        Some(Code::Forbidden)
    );
    let mut open = row.clone();
    open.projects = None;
    assert_eq!(
        code(serve_as(
            &w,
            &open,
            peer_wire::ROSTER,
            json!({}),
            &data(&w),
            NOW,
            cx
        )),
        Some(Code::NotSelected)
    );
}

#[gpui::test]
fn a_command_goes_through_the_handler_and_its_status_follows_the_record(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let row = control_row(&w, &fp);
    let params = json!({
        "proposalId": "p_aaaaaaaa", "monoId": "mono-one", "sessionId": w.owned,
        "instruction": TEXT, "createdAt": NOW
    });
    let sent = serve_as(
        &w,
        &row,
        peer_wire::COMMAND_SEND,
        params.clone(),
        &data(&w),
        NOW,
        cx,
    );
    assert_eq!(sent.unwrap(), json!({"state": "queuedAtMono"}));
    let status = |row: &Device, id: &str, cx: &mut TestAppContext| {
        serve_as(
            &w,
            row,
            peer_wire::COMMAND_STATUS,
            json!({"proposalId": id}),
            &data(&w),
            NOW,
            cx,
        )
        .unwrap()
    };
    assert_eq!(
        status(&row, "p_aaaaaaaa", cx),
        json!({"state": "queuedAtMono"})
    );
    assert_eq!(status(&row, "p_bbbbbbbb", cx), json!({"state": "notFound"}));
    // Another peer never sees this peer's record.
    let other = Device {
        server_device_id: Some(OTHER_PEER.into()),
        ..control_row(&w, &fp)
    };
    assert_eq!(
        status(&other, "p_aaaaaaaa", cx),
        json!({"state": "notFound"})
    );
    // A refusal is an answer, not a failure of the call.
    let late = json!({
        "proposalId": "p_cccccccc", "monoId": "mono-one", "sessionId": w.owned,
        "instruction": TEXT, "createdAt": NOW - CLOCK_WINDOW_MS - 5
    });
    assert_eq!(
        serve_as(&w, &row, peer_wire::COMMAND_SEND, late, &data(&w), NOW, cx).unwrap(),
        json!({"refused": "clock"})
    );
    // After a revoke the executor's record says so.
    w.manager
        .update(cx, |m, cx| m.peer_revoke_sweep(peer_scope(&fp), cx));
    assert_eq!(
        status(&row, "p_aaaaaaaa", cx),
        json!({"state": "failed", "reason": "revoked"})
    );
}

// ---- peer.readSession ----

/// The world's data plus the text of its sessions.
struct ReadData {
    base: StaticData,
    text: Vec<SourceExchange>,
}

impl ExecutorData for ReadData {
    fn monos(&self) -> Vec<SourceMono> {
        self.base.monos()
    }
    fn sessions(&self) -> Vec<SourceSession> {
        self.base.sessions()
    }
    fn exchanges(&self, _: i64, _: usize) -> Option<Vec<SourceExchange>> {
        Some(self.text.clone())
    }
}

fn exchange(n: usize) -> SourceExchange {
    SourceExchange {
        user: format!("question {n}"),
        assistant: format!("answer {n}"),
    }
}

fn read_data(w: &World, text: Vec<SourceExchange>) -> ReadData {
    ReadData {
        base: data(w),
        text,
    }
}

fn reader(w: &World, fingerprint: &str, permission: Permission) -> Device {
    Device {
        read_sessions: true,
        ..row(w, PEER, fingerprint, permission, false)
    }
}

fn read(
    w: &World,
    row: &Device,
    session: i64,
    data: &dyn ExecutorData,
    cx: &mut TestAppContext,
) -> Result<Value, Denial> {
    serve_as(
        w,
        row,
        peer_wire::READ_SESSION,
        json!({"sessionId": session}),
        data,
        NOW,
        cx,
    )
}

#[gpui::test]
fn read_session_returns_the_last_three_exchanges_cleaned_and_capped(cx: &mut TestAppContext) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let long = format!("start\u{200b} {}", "word ".repeat(2_000));
    let text = vec![
        exchange(1),
        SourceExchange {
            user: "my password: hunter2\nsecond line".into(),
            assistant: long,
        },
        exchange(3),
        exchange(4),
    ];
    // Read-only peers may read too: the grant is the row's, not the permission's.
    let row = reader(&w, &fp, Permission::Read);
    let out = read(&w, &row, w.owned, &read_data(&w, text), cx).unwrap();
    assert_eq!(out["sessionId"], w.owned);
    assert_eq!(out["title"], "owned session");
    assert_eq!(out["project"], "web");
    let list = out["exchanges"].as_array().unwrap();
    assert_eq!(list.len(), 3, "only the last three");
    let first = list[0]["user"].as_str().unwrap();
    assert!(!first.contains("hunter2"), "{first}");
    assert!(!first.contains('\n'), "one line");
    let big = list[0]["assistant"].as_str().unwrap();
    assert_eq!(big.chars().count(), 4000);
    assert!(!big.contains('\u{200b}'));
    assert_eq!(list[2]["user"], "question 4");
}

#[gpui::test]
fn read_session_is_denied_without_the_grant_or_outside_the_selection_and_leaks_nothing(
    cx: &mut TestAppContext,
) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let source = read_data(&w, vec![exchange(1)]);
    // No grant: its own refusal text, for read and control alike.
    for permission in [Permission::Read, Permission::Control] {
        let off = Device {
            read_sessions: false,
            ..reader(&w, &fp, permission)
        };
        let denial = read(&w, &off, w.owned, &source, cx).unwrap_err();
        assert_eq!(denial.code, Code::Disabled, "{permission:?}");
        assert_eq!(denial.error, policy::READ_SESSIONS_OFF);
    }
    let row = reader(&w, &fp, Permission::Control);
    // A session no selected Mono owns, a project outside the selection and a session that does
    // not exist are one and the same refusal.
    let free = read(&w, &row, w.free, &source, cx).unwrap_err();
    let missing = read(&w, &row, 424_242, &source, cx).unwrap_err();
    let mut other_project = row.clone();
    other_project.projects = Some(vec!["not-this-project".into()]);
    let outside = read(&w, &other_project, w.owned, &source, cx).unwrap_err();
    let mut other_mono = row.clone();
    other_mono.monos = Some(vec!["mono-elsewhere".into()]);
    let unselected = read(&w, &other_mono, w.owned, &source, cx).unwrap_err();
    for denial in [&free, &missing, &outside, &unselected] {
        assert_eq!(denial.code, Code::NotSelected);
        assert_eq!(denial.error, free.error);
    }
    assert_ne!(free.error, policy::READ_SESSIONS_OFF);
    // The feature switch still wins over the grant, and a bad request is refused.
    let request = PeerRequest {
        row: row.clone(),
        flags: PeerFlags {
            enabled: false,
            accept_peer_commands: true,
            ..Default::default()
        },
        deny: PeerDenylist::default(),
        method: peer_wire::READ_SESSION.into(),
        params: json!({"sessionId": w.owned}),
    };
    let off = cx.update(|cx| serve(&request, &source, &identity(), &w.manager, NOW, cx));
    assert_eq!(code(off), Some(Code::Disabled));
    let bad = serve_as(
        &w,
        &row,
        peer_wire::READ_SESSION,
        json!({"sessionId": "x"}),
        &source,
        NOW,
        cx,
    );
    assert!(bad.is_err());
}

#[gpui::test]
fn every_read_session_call_is_audited_with_ids_only(cx: &mut TestAppContext) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let fp = fingerprint();
    let w = world(cx, "claude");
    let source = read_data(
        &w,
        vec![SourceExchange {
            user: "private question text".into(),
            assistant: "private answer text".into(),
        }],
    );
    let row = reader(&w, &fp, Permission::Read);
    read(&w, &row, w.owned, &source, cx).unwrap();
    read(&w, &row, w.free, &source, cx).unwrap_err();
    let off = Device {
        read_sessions: false,
        ..row.clone()
    };
    read(&w, &off, w.owned, &source, cx).unwrap_err();
    let lines = lines_of(&dir, &fp);
    let events: Vec<&str> = lines.iter().map(|l| l["event"].as_str().unwrap()).collect();
    assert_eq!(
        events,
        [
            "peer_read_session",
            "peer_read_session_refused",
            "peer_read_session_refused"
        ]
    );
    let outcomes: Vec<&str> = lines
        .iter()
        .map(|l| l["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes[1], "denied:not_selected");
    assert_eq!(outcomes[2], "denied:disabled");
    let text = serde_json::to_string(&lines).unwrap();
    assert!(!text.contains("private"), "the text read is never logged");
    assert!(text.contains(&w.owned.to_string()));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Pushes ----

fn busy_data(w: &World, owned: bool, free: bool) -> StaticData {
    let mut data = data(w);
    data.sessions[0].busy = owned;
    data.sessions[1].busy = free;
    data
}

fn push_log(cx: &mut TestAppContext) -> peer_exec::PeerPushLog {
    let log = peer_exec::PeerPushLog::default();
    cx.update(|cx| cx.set_global(log.clone()));
    log
}

fn flips(w: &World, data: &StaticData, now: u64, cx: &mut TestAppContext) {
    w.manager
        .update(cx, |m, cx| m.peer_push_flips(data, now, cx));
}

fn pushed(log: &peer_exec::PeerPushLog) -> Vec<(String, Value)> {
    std::mem::take(&mut *log.0.borrow_mut())
}

#[gpui::test]
fn a_busy_flip_is_pushed_only_for_selected_sessions_to_confirmed_peers_and_once(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let log = push_log(cx);
    let selected = control_row(&w, &fingerprint());
    // A peer whose selection does not show the session, and one that is denied.
    let mut elsewhere = row(&w, OTHER_PEER, &fingerprint(), Permission::Read, false);
    elsewhere.monos = Some(vec!["mono-elsewhere".into()]);
    let third = "44444444-4444-4444-4444-444444444444";
    let denied = row(&w, third, &fingerprint(), Permission::Read, false);
    let mut deny = PeerDenylist::default();
    deny.add(&denied.fingerprint, NOW);
    cx.update(|cx| {
        cx.set_global(PeerAccessOverride(PeerAccess {
            flags: ON,
            rows: vec![selected.clone(), elsewhere, denied],
            deny,
        }))
    });
    // The first look only records the state.
    flips(&w, &busy_data(&w, false, false), NOW, cx);
    assert!(pushed(&log).is_empty());
    // The owned session turns busy: the selected peer hears it, nobody else.
    flips(&w, &busy_data(&w, true, false), NOW + 1, cx);
    let sent = pushed(&log);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, PEER);
    assert_eq!(
        sent[0].1,
        json!({"type": "push", "method": "peer.status.push",
               "params": {"sessionId": w.owned, "state": "busy"}})
    );
    assert!(sent[0].1.get("rid").is_none());
    // The same state again is not pushed; idle is.
    flips(&w, &busy_data(&w, true, false), NOW + 2, cx);
    assert!(pushed(&log).is_empty());
    flips(&w, &busy_data(&w, false, false), NOW + 3, cx);
    let sent = pushed(&log);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1["params"]["state"], "idle");
    // A session no selected Mono owns is never pushed, whoever is connected.
    flips(&w, &busy_data(&w, false, true), NOW + 4, cx);
    assert!(pushed(&log).is_empty());
}

#[gpui::test]
fn a_peer_that_is_revoked_or_off_gets_nothing_and_is_told_afresh_when_it_returns(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let log = push_log(cx);
    let row = control_row(&w, &fingerprint());
    install(vec![row.clone()], ON, cx);
    flips(&w, &busy_data(&w, false, false), NOW, cx);
    flips(&w, &busy_data(&w, true, false), NOW + 1, cx);
    assert_eq!(pushed(&log).len(), 1);
    // Revoked (row gone): the flip goes nowhere and the peer is forgotten.
    install(Vec::new(), ON, cx);
    flips(&w, &busy_data(&w, false, false), NOW + 2, cx);
    assert!(pushed(&log).is_empty());
    // The feature off: nothing either.
    install(
        vec![row.clone()],
        PeerFlags {
            enabled: false,
            accept_peer_commands: true,
            ..Default::default()
        },
        cx,
    );
    flips(&w, &busy_data(&w, true, false), NOW + 3, cx);
    assert!(pushed(&log).is_empty());
    // Back on: a changed state is pushed even though the same state was pushed before.
    install(vec![row], ON, cx);
    flips(&w, &busy_data(&w, false, false), NOW + 4, cx);
    let sent = pushed(&log);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].1["params"]["state"], "idle");
}

#[gpui::test]
fn a_command_that_changes_state_is_told_to_its_primary_once_per_state(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let log = push_log(cx);
    let row = control_row(&w, &fingerprint());
    install(vec![row.clone()], ON, cx);
    assert_eq!(send(&w, "p_aaaaaaaa", &row, cx), SendReply::QueuedAtMono);
    assert!(
        pushed(&log).is_empty(),
        "queuedAtMono is the answer of the send, not a notice"
    );
    let local = commands(&w, cx)[0].proposal.id.clone();
    let set = |state: ProposalState, cx: &mut TestAppContext| {
        w.manager.update(cx, |m, cx| {
            m.roster.peer_commands[0].proposal.state = state;
            m.peer_command_recorded(&local, cx);
        })
    };
    set(ProposalState::QueuedInSession, cx);
    set(ProposalState::QueuedInSession, cx);
    set(ProposalState::Sent, cx);
    let sent = pushed(&log);
    let states: Vec<&str> = sent
        .iter()
        .map(|(_, e)| e["params"]["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["queuedInSession", "sent"], "once per state");
    for (peer, envelope) in &sent {
        assert_eq!(peer, PEER);
        assert_eq!(envelope["method"], "peer.command.notice");
        assert_eq!(
            envelope["params"]["proposalId"], "p_aaaaaaaa",
            "the primary's id"
        );
        assert!(envelope.get("rid").is_none());
    }
    // A failure carries its reason; a peer that is gone is not told.
    install(Vec::new(), ON, cx);
    set(ProposalState::Failed("revoked".into()), cx);
    assert!(pushed(&log).is_empty());
}

// ---- The Chief's history lists remote commands ----

#[gpui::test]
fn chief_commands_lists_remote_commands_read_only_with_their_source_and_no_cap(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let row = control_row(&w, &fingerprint());
    install(vec![row.clone()], ON, cx);
    for n in 0..8 {
        assert_eq!(
            send(&w, &format!("p_{n:08x}"), &row, cx),
            SendReply::QueuedAtMono
        );
    }
    let own = propose(&w, w.owned, None, cx).unwrap()["proposalId"]
        .as_str()
        .unwrap()
        .to_owned();
    let out = super::chief_tests::call_world(
        &w,
        w.chief_chat,
        "chief.commands",
        json!({"limit": 50}),
        cx,
    )
    .unwrap();
    let list = out["proposals"].as_array().unwrap();
    assert_eq!(
        list.len(),
        9,
        "more than MAX_OPEN: remote commands are not counted"
    );
    let remote: Vec<&Value> = list.iter().filter(|p| p["surface"] == "peer").collect();
    assert_eq!(remote.len(), 8);
    for p in &remote {
        let source = p["source"].as_str().unwrap();
        assert!(
            source.contains("Studio") && source.starts_with("<untrusted-content-"),
            "{source}"
        );
        assert_eq!(p["readOnly"], true);
        assert!(
            p["instruction"]
                .as_str()
                .unwrap()
                .starts_with("<untrusted-content-")
        );
    }
    let mine = list.iter().find(|p| p["id"] == own.as_str()).unwrap();
    assert!(mine["source"].is_null());
    assert_eq!(mine["readOnly"], false);
    // They cannot be cancelled from the Chief, and the Chief's caps are untouched.
    let local = commands(&w, cx)[0].proposal.id.clone();
    let cancel = super::chief_tests::call_world(
        &w,
        w.chief_chat,
        "chief.cancel",
        json!({"proposalId": local}),
        cx,
    );
    assert!(cancel.is_err(), "{cancel:?}");
    cx.update(|cx| assert_eq!(w.manager.read(cx).chief_proposals().len(), 1));
}

#[gpui::test]
fn with_the_chief_off_the_remote_commands_stay_in_the_roster_and_nothing_lists_them(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let row = control_row(&w, &fingerprint());
    install(vec![row.clone()], ON, cx);
    assert_eq!(send(&w, "p_aaaaaaaa", &row, cx), SendReply::QueuedAtMono);
    w.manager.update(cx, |m, _| m.roster.chief = None);
    assert_eq!(commands(&w, cx).len(), 1);
    let roster = cx.update(|cx| w.manager.read(cx).roster.clone());
    let rows = super::chief_history::history_rows(&[], &roster, &|_| "Studio".into());
    assert!(rows.is_empty());
    let value = super::chief::commands_with_peers(
        &json!({}),
        None,
        &roster.peer_commands,
        &|_| "Studio".into(),
        "abcdabcdabcdabcd",
    );
    assert_eq!(value["proposals"], json!([]));
}

// ---- A link moved to another primary ----

#[gpui::test]
fn a_moved_link_ends_the_unsent_commands_of_the_old_primary_and_inherits_nothing(
    cx: &mut TestAppContext,
) {
    let fp = fingerprint();
    let w = world(cx, "claude");
    let id = accepted(&w, &fp, cx);
    let outbox_id = commands(&w, cx)[0].proposal.outbox_id.clone().unwrap();
    assert!(outbox(&w, "mono-one", cx).iter().any(|m| m.id == outbox_id));
    // The server moved the link: the old row is revoked and gone, and the new primary's row
    // (another peer id) is only pending, so the executor has no confirmed row at all.
    install(Vec::new(), ON, cx);
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 1);
    assert_eq!(
        state_of(&w, &id, cx),
        ProposalState::Failed("revoked".into())
    );
    assert!(!outbox(&w, "mono-one", cx).iter().any(|m| m.id == outbox_id));
    // The old command can no longer go out through the Mono's bound send.
    assert!(bound_send(&w, w.mono_chat, w.owned, TEXT, &id, cx).is_err());
    // The new primary owns no command and no selection here until the owner confirms it.
    assert!(
        commands(&w, cx)
            .iter()
            .all(|c| !c.peer_id.eq_ignore_ascii_case(OTHER_PEER))
    );
    // Once confirmed with its own row, the new peer gets its own fresh admission and the old
    // command stays failed.
    let new_row = Device {
        server_device_id: Some(OTHER_PEER.into()),
        ..control_row(&w, &format!("{fp}new"))
    };
    install(vec![new_row.clone()], ON, cx);
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 0);
    assert_eq!(
        send(&w, "p_cccccccc", &new_row, cx),
        SendReply::QueuedAtMono
    );
    assert_eq!(
        state_of(&w, &id, cx),
        ProposalState::Failed("revoked".into())
    );
}
