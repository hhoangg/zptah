//! Phase 6 of the desktop peers feature: a direct send to a session of another desktop that no
//! Mono owns. The executor side (a `peer.direct.send` re-checked and put into the session, the
//! record and its states, the sweeps, the race with a revoke, `peer.status` with and without the
//! grant) and the primary side (propose refusals, the card, Send through a scripted link). The
//! clock is a number and the links are scripts, so nothing here sleeps.
use super::chief_command_tests::{TEXT, confirm, outbox, proposal, session_view, set_busy};
use super::chief_tests::{World, world};
use super::peer_exec::{PeerAccess, PeerAccessOverride, SweepScope};
use super::peer_primary_tests::{
    Fleet, T0, answer, chief_call, down, fleet, poll, sent, set_clock, state_of, up,
};
use super::*;
use crate::shell::mobile_peer::{PeerIdentity, PeerRequest, serve};
use gpui::TestAppContext;
use monocode_core::mobile::{
    DeviceKind, Permission, audit,
    host::Device,
    peer_access::PeerDenylist,
    peer_link::{
        client::CallResult,
        executor::{self, SourceMono, SourceSession, StaticData},
    },
    peer_wire::{
        self, CommandSend, DirectSend, ProjectRef, RosterMono, RosterResult, SendReply,
        StatusResult, StatusRow,
    },
    policy::PeerFlags,
};
use monocode_core::mono::chief::{self as core_chief, ProposalState, Route, Surface};
use monocode_core::mono::peer_commands::{self, PeerCommand, RATE_LIMIT};
use serde_json::{Value, json};

const PEER: &str = "22222222-2222-2222-2222-222222222222";
const NOW: u64 = 1_700_000_000_000;
const SOURCE: &str = "From Studio, confirmed by the owner there";
/// Only direct sends are on: commands and starts are off.
const DIRECT_ONLY: PeerFlags = PeerFlags {
    enabled: true,
    accept_peer_commands: false,
    accept_peer_starts: false,
    accept_peer_direct: true,
};

fn project_id(w: &World) -> String {
    crate::shell::Shell::mobile_project_id(&w.project)
}

/// A confirmed peer row with `control`, direct sends as asked, commands and starts off, the
/// world's project and Mono as its selection.
fn row(w: &World, fingerprint: &str, direct: bool) -> Device {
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
        accept_starts: false,
        accept_mono_create: false,
        created_monos: Vec::new(),
        accept_direct: direct,
    }
}

/// This executor's data: the Mono owns `w.owned`; `w.free` belongs to nobody, and so do the
/// chats of the Chief and of the Mono (which no peer may reach).
fn data(w: &World) -> StaticData {
    let session = |id: i64, title: &str, project: String| SourceSession {
        id,
        title: title.into(),
        project_id: project,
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
            session(w.owned, "owned session", project_id(w)),
            session(w.free, "free session", project_id(w)),
            session(w.chief_chat, "chief chat", project_id(w)),
            session(w.mono_chat, "mono chat", project_id(w)),
            session(999_001, "elsewhere", "other-project".into()),
        ],
        ..Default::default()
    }
}

fn install(rows: Vec<Device>, flags: PeerFlags, deny: PeerDenylist, cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_global(PeerAccessOverride(PeerAccess { flags, rows, deny })));
}

fn request(id: &str, session: i64, at: u64) -> DirectSend {
    DirectSend {
        proposal_id: id.into(),
        session_id: session,
        instruction: TEXT.into(),
        created_at: at,
    }
}

/// `peer.direct.send` through the app's own handler, with the row, flags and data given (a test
/// passes a stale row on purpose to prove the fresh re-check).
fn send_with(
    w: &World,
    request: &DirectSend,
    row: &Device,
    flags: PeerFlags,
    deny: &PeerDenylist,
    now: u64,
    cx: &mut TestAppContext,
) -> SendReply {
    let data = data(w);
    w.manager.update(cx, |m, cx| {
        m.peer_direct_send(request, row, &flags, deny, &data, now, cx)
    })
}

fn refused(reason: &str) -> SendReply {
    SendReply::Refused(reason.into())
}

fn commands(w: &World, cx: &mut TestAppContext) -> Vec<PeerCommand> {
    cx.update(|cx| w.manager.read(cx).roster.peer_commands.clone())
}

fn log_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("peer-direct-audit-{}", mono::new_id()))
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

/// A session view that is loaded and holds its launches (no provider runs).
fn free_view(
    w: &World,
    cx: &mut TestAppContext,
) -> gpui::Entity<crate::conversation::Conversation> {
    let view = session_view(w, w.free, cx);
    view.update(cx, |v, cx| v.load(cx));
    cx.run_until_parked();
    view
}

fn launched(
    view: &gpui::Entity<crate::conversation::Conversation>,
    cx: &mut TestAppContext,
) -> Vec<String> {
    cx.update(|cx| view.read(cx).test_launched())
}

fn queued(
    view: &gpui::Entity<crate::conversation::Conversation>,
    cx: &mut TestAppContext,
) -> Vec<String> {
    cx.update(|cx| view.read(cx).test_queued_follow_ups())
}

// ---- peer.direct.send on the executor ----

#[gpui::test]
fn an_accepted_direct_send_to_an_idle_session_is_delivered_with_the_source_line(
    cx: &mut TestAppContext,
) {
    let dir = log_dir();
    let _turn = audit::test_log(&dir);
    let fp = mono::new_id();
    let w = world(cx, "claude");
    let view = free_view(&w, cx);
    let row = row(&w, &fp, true);
    install(vec![row.clone()], DIRECT_ONLY, PeerDenylist::default(), cx);
    // Commands and starts are off: direct works on its own.
    let reply = send_with(
        &w,
        &request("p_dddddddd", w.free, NOW),
        &row,
        DIRECT_ONLY,
        &PeerDenylist::default(),
        NOW,
        cx,
    );
    assert_eq!(reply, SendReply::QueuedAtMono);
    let stored = commands(&w, cx);
    assert_eq!(stored.len(), 1);
    let command = &stored[0];
    assert_eq!(
        (command.peer_id.as_str(), command.remote_id.as_str()),
        (PEER, "p_dddddddd")
    );
    assert_ne!(command.proposal.id, "p_dddddddd", "a fresh local id");
    assert_eq!(command.proposal.surface, Surface::Peer);
    assert_eq!(command.proposal.route, Route::Direct);
    assert_eq!(command.proposal.session_id, Some(w.free));
    assert_eq!(command.proposal.state, ProposalState::Sent);
    assert_eq!(command.proposal.follow_up_id, None);
    assert_eq!(command.project_id.as_deref(), Some(project_id(&w).as_str()));
    // The session got the source line and the confirmed text, nothing else.
    assert_eq!(launched(&view, cx), vec![format!("{SOURCE}\n\n{TEXT}")]);
    // No Mono was involved and the Chief's own history is untouched.
    assert!(outbox(&w, "mono-one", cx).is_empty());
    cx.update(|cx| assert!(w.manager.read(cx).chief_proposals().is_empty()));
    // Audited with ids and enums only, never the instruction.
    cx.run_until_parked();
    let events: Vec<String> = lines_of(&dir, &fp)
        .iter()
        .map(|l| l["event"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(events, ["peer_direct_received", "peer_direct_accepted"]);
    let text = serde_json::to_string(&lines_of(&dir, &fp)).unwrap();
    assert!(!text.contains(TEXT));
    assert!(text.contains("p_dddddddd") && text.contains(&command.proposal.id));
    // The record is saved with the roster.
    let saved = Roster::load(&locked(&w.store).unwrap()).unwrap();
    assert_eq!(saved.peer_commands.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui::test]
fn a_direct_send_to_a_busy_session_queues_then_is_sent_and_the_status_follows(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let view = free_view(&w, cx);
    set_busy(&w, w.free, true, cx);
    let row = row(&w, &mono::new_id(), true);
    install(vec![row.clone()], DIRECT_ONLY, PeerDenylist::default(), cx);
    let reply = send_with(
        &w,
        &request("p_dddddddd", w.free, NOW),
        &row,
        DIRECT_ONLY,
        &PeerDenylist::default(),
        NOW,
        cx,
    );
    assert_eq!(reply, SendReply::QueuedAtMono);
    let command = commands(&w, cx).remove(0);
    assert_eq!(command.proposal.state, ProposalState::QueuedInSession);
    let follow_up = command.proposal.follow_up_id.clone().expect("queued");
    assert_eq!(queued(&view, cx), vec![follow_up.clone()]);
    assert!(launched(&view, cx).is_empty(), "nothing ran yet");
    let status = |w: &World, cx: &mut TestAppContext| {
        let commands = commands(w, cx);
        executor::command_status(
            &commands,
            PEER,
            &peer_wire::CommandStatusRequest {
                proposal_id: "p_dddddddd".into(),
            },
        )
    };
    assert_eq!(status(&w, cx).state, "queuedInSession");
    // The session's queue delivers it: the existing follow-up sync moves the record to Sent.
    view.update(cx, |v, cx| v.test_follow_up_delivered(&follow_up, cx));
    w.manager.update(cx, |m, cx| m.chief_sync_follow_ups(cx));
    assert_eq!(status(&w, cx).state, "sent");
    assert_eq!(commands(&w, cx)[0].proposal.state, ProposalState::Sent);
}

#[gpui::test]
fn a_direct_send_is_refused_without_its_own_switches_whatever_commands_and_starts_say(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let view = free_view(&w, cx);
    let on_row = row(&w, &mono::new_id(), true);
    let mut off_row = row(&w, &mono::new_id(), false);
    off_row.accept_commands = true;
    off_row.accept_starts = true;
    let everything_but_direct = PeerFlags {
        enabled: true,
        accept_peer_commands: true,
        accept_peer_starts: true,
        accept_peer_direct: false,
    };
    let mut read = on_row.clone();
    read.permission = Permission::Read;
    let mut deny = PeerDenylist::default();
    deny.add(&on_row.fingerprint, 1);
    let cases: Vec<(&str, Device, PeerFlags, PeerDenylist, &str)> = vec![
        (
            "master off",
            on_row.clone(),
            everything_but_direct,
            PeerDenylist::default(),
            "directOff",
        ),
        (
            "row off",
            off_row,
            PeerFlags {
                accept_peer_direct: true,
                ..everything_but_direct
            },
            PeerDenylist::default(),
            "directOff",
        ),
        (
            "read only",
            read,
            DIRECT_ONLY,
            PeerDenylist::default(),
            "readOnly",
        ),
        ("denied", on_row.clone(), DIRECT_ONLY, deny, "revoked"),
        (
            "feature off",
            on_row.clone(),
            PeerFlags {
                enabled: false,
                ..DIRECT_ONLY
            },
            PeerDenylist::default(),
            "disabled",
        ),
    ];
    for (n, (label, row, flags, deny, reason)) in cases.into_iter().enumerate() {
        install(vec![row.clone()], flags, deny.clone(), cx);
        let reply = send_with(
            &w,
            &request(&format!("p_case{n:04}"), w.free, NOW),
            &row,
            flags,
            &deny,
            NOW,
            cx,
        );
        assert_eq!(reply, refused(reason), "{label}");
    }
    assert!(commands(&w, cx).is_empty());
    assert!(launched(&view, cx).is_empty());
    // The reverse: a row that may command and start but not send directly keeps both.
    let mut cmd_row = row(&w, &mono::new_id(), false);
    cmd_row.accept_commands = true;
    cmd_row.accept_starts = true;
    assert!(
        peer_commands::peer_admission(
            Some(&cmd_row),
            &everything_but_direct,
            &PeerDenylist::default()
        )
        .is_ok()
            && peer_commands::start_admission(
                Some(&cmd_row),
                &everything_but_direct,
                &PeerDenylist::default()
            )
            .is_ok()
    );
}

#[gpui::test]
fn the_executor_refuses_sessions_it_must_never_reach_directly(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let view = free_view(&w, cx);
    let row = row(&w, &mono::new_id(), true);
    install(vec![row.clone()], DIRECT_ONLY, PeerDenylist::default(), cx);
    let try_session = |id: &str, session: i64, cx: &mut TestAppContext| {
        send_with(
            &w,
            &request(id, session, NOW),
            &row,
            DIRECT_ONLY,
            &PeerDenylist::default(),
            NOW,
            cx,
        )
    };
    // A session a Mono owns: that Mono must be the voice.
    assert_eq!(try_session("p_00000001", w.owned, cx), refused("owned"));
    // The Chief's chat and a Mono's chat are never reachable.
    assert_eq!(
        try_session("p_00000002", w.chief_chat, cx),
        refused("unknownSession")
    );
    assert_eq!(
        try_session("p_00000003", w.mono_chat, cx),
        refused("unknownSession")
    );
    // A project outside the selection, and a session that does not exist.
    assert_eq!(
        try_session("p_00000004", 999_001, cx),
        refused("unknownSession")
    );
    assert_eq!(
        try_session("p_00000005", 999_002, cx),
        refused("unknownSession")
    );
    // An archived session.
    let archived = w
        .window
        .update(cx, |shell, _, cx| shell.test_mark_archived(w.free, cx))
        .unwrap();
    assert!(archived, "the session is known to the shell");
    assert_eq!(
        try_session("p_00000006", w.free, cx),
        refused("unknownSession")
    );
    let why = w.manager.update(cx, |m, cx| {
        m.chief_session_commandable(w.free, cx).unwrap_err()
    });
    assert!(why.contains("archived"), "{why}");
    assert!(commands(&w, cx).is_empty());
    assert!(launched(&view, cx).is_empty());
    assert!(outbox(&w, "mono-one", cx).is_empty());
}

#[gpui::test]
fn the_clock_the_replay_and_the_shared_rate_cap_apply_to_direct_sends(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let view = free_view(&w, cx);
    let row = row(&w, &mono::new_id(), true);
    install(vec![row.clone()], DIRECT_ONLY, PeerDenylist::default(), cx);
    let none = PeerDenylist::default();
    let late = NOW + peer_commands::CLOCK_WINDOW_MS + 1;
    assert_eq!(
        send_with(
            &w,
            &request("p_00000001", w.free, late),
            &row,
            DIRECT_ONLY,
            &none,
            NOW,
            cx
        ),
        refused("clock")
    );
    // The first send is delivered; the same id again answers the same and does nothing.
    let first = request("p_00000002", w.free, NOW);
    assert_eq!(
        send_with(&w, &first, &row, DIRECT_ONLY, &none, NOW, cx),
        SendReply::QueuedAtMono
    );
    let again = DirectSend {
        instruction: "Something else".into(),
        ..first
    };
    assert_eq!(
        send_with(&w, &again, &row, DIRECT_ONLY, &none, NOW + 1000, cx),
        SendReply::QueuedAtMono
    );
    assert_eq!(commands(&w, cx).len(), 1);
    assert_eq!(launched(&view, cx).len(), 1, "delivered once");
    // Fill the cap with 19 more records of other kinds (20 in all), then the 21st direct send
    // is refused `rate` whatever its kind of neighbour.
    w.manager.update(cx, |m, _| {
        for n in 1..RATE_LIMIT {
            let command = peer_commands::accepted(
                &m.roster,
                PEER,
                &format!("p_cmd{n:05}"),
                NOW,
                "mono-one",
                1,
                "t",
                "p",
                None,
                "Run it.",
                &format!("out-{n}"),
            )
            .unwrap();
            m.roster.peer_commands.push(command);
        }
    });
    assert_eq!(commands(&w, cx).len(), RATE_LIMIT);
    assert_eq!(
        send_with(
            &w,
            &request("p_00000003", w.free, NOW),
            &row,
            DIRECT_ONLY,
            &none,
            NOW,
            cx
        ),
        refused("rate")
    );
    assert_eq!(commands(&w, cx).len(), RATE_LIMIT);
    assert_eq!(launched(&view, cx).len(), 1);
}

#[gpui::test]
fn a_revoke_a_switch_or_a_new_owner_after_the_request_was_read_wins_before_delivery(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let view = free_view(&w, cx);
    // The call carries a row and flags read earlier (direct on); the host has since changed.
    let stale = row(&w, &mono::new_id(), true);
    let none = PeerDenylist::default();
    let go = |w: &World, id: &str, cx: &mut TestAppContext| {
        send_with(
            w,
            &request(id, w.free, NOW),
            &stale,
            DIRECT_ONLY,
            &none,
            NOW,
            cx,
        )
    };
    // 1. The owner turned the master switch off.
    install(
        vec![stale.clone()],
        PeerFlags {
            accept_peer_direct: false,
            ..DIRECT_ONLY
        },
        none.clone(),
        cx,
    );
    assert_eq!(go(&w, "p_00000001", cx), refused("directOff"));
    // 2. The row's direct switch was turned off.
    let mut off = stale.clone();
    off.accept_direct = false;
    install(vec![off], DIRECT_ONLY, none.clone(), cx);
    assert_eq!(go(&w, "p_00000002", cx), refused("directOff"));
    // 3. The row was removed (a revoke), or its fingerprint denied.
    install(vec![], DIRECT_ONLY, none.clone(), cx);
    assert_eq!(go(&w, "p_00000003", cx), refused("revoked"));
    let mut deny = PeerDenylist::default();
    deny.add(&stale.fingerprint, 1);
    install(vec![stale.clone()], DIRECT_ONLY, deny, cx);
    assert_eq!(go(&w, "p_00000004", cx), refused("revoked"));
    // 4. The project left the row's selection.
    let mut narrow = stale.clone();
    narrow.projects = Some(vec!["somewhere-else".into()]);
    install(vec![narrow], DIRECT_ONLY, none.clone(), cx);
    assert_eq!(go(&w, "p_00000005", cx), refused("notSelected"));
    // 5. A Mono took the session over: it is owned now, though the data read said otherwise.
    install(vec![stale.clone()], DIRECT_ONLY, none.clone(), cx);
    w.manager.update(cx, |m, _| {
        m.roster
            .get_mut("mono-one")
            .unwrap()
            .launches
            .push(mono::Launch {
                thread: None,
                session_id: w.free,
                cwd: w.project.clone(),
                title: "t".into(),
                harness: "codex".into(),
                model: None,
                origin_turn: 0,
                notify_on_complete: true,
                completed: false,
                dismissed: false,
                each: false,
                visible: false,
                origin: None,
            });
    });
    assert_eq!(go(&w, "p_00000006", cx), refused("owned"));
    // The same new owner outside the peer's Mono selection is never named: the session answers
    // like a missing one.
    let mut other_monos = stale.clone();
    other_monos.monos = Some(vec!["a-different-mono".into()]);
    install(vec![other_monos], DIRECT_ONLY, none.clone(), cx);
    assert_eq!(go(&w, "p_00000007", cx), refused("unknownSession"));
    // Nothing was stored, queued or delivered by any of them.
    assert!(commands(&w, cx).is_empty());
    assert!(launched(&view, cx).is_empty() && queued(&view, cx).is_empty());
}

// ---- Revoke, switches and the narrowed selection ----

/// What the host holds after a change: the rows, the flags and the deny list.
type Change = Box<dyn Fn(&Device) -> (Vec<Device>, PeerFlags, PeerDenylist)>;

/// A direct send waiting in a busy session's queue, with the access installed.
fn waiting(
    cx: &mut TestAppContext,
) -> (
    World,
    gpui::Entity<crate::conversation::Conversation>,
    Device,
    String,
) {
    let w = world(cx, "claude");
    let view = free_view(&w, cx);
    set_busy(&w, w.free, true, cx);
    let row = row(&w, &mono::new_id(), true);
    install(vec![row.clone()], DIRECT_ONLY, PeerDenylist::default(), cx);
    assert_eq!(
        send_with(
            &w,
            &request("p_dddddddd", w.free, NOW),
            &row,
            DIRECT_ONLY,
            &PeerDenylist::default(),
            NOW,
            cx,
        ),
        SendReply::QueuedAtMono
    );
    let id = commands(&w, cx)[0].proposal.id.clone();
    assert_eq!(queued(&view, cx).len(), 1);
    (w, view, row, id)
}

fn state_in(w: &World, id: &str, cx: &mut TestAppContext) -> ProposalState {
    commands(w, cx)
        .into_iter()
        .find(|c| c.proposal.id == id)
        .unwrap()
        .proposal
        .state
}

#[gpui::test]
fn revoke_the_switches_a_deny_and_a_narrowed_selection_end_an_unsent_direct_send_at_once(
    cx: &mut TestAppContext,
) {
    let none = PeerDenylist::default();
    // Each change below is installed as the host would hold it, then the sweep runs.
    let changes: Vec<(&str, Change)> = vec![
        (
            "row removed",
            Box::new(|_| (vec![], DIRECT_ONLY, PeerDenylist::default())),
        ),
        (
            "master off",
            Box::new(|row| {
                (
                    vec![row.clone()],
                    PeerFlags {
                        accept_peer_direct: false,
                        ..DIRECT_ONLY
                    },
                    PeerDenylist::default(),
                )
            }),
        ),
        (
            "row switch off",
            Box::new(|row| {
                let mut row = row.clone();
                row.accept_direct = false;
                (vec![row], DIRECT_ONLY, PeerDenylist::default())
            }),
        ),
        (
            "downgrade to read",
            Box::new(|row| {
                let mut row = row.clone();
                row.permission = Permission::Read;
                row.accept_direct = false;
                (vec![row], DIRECT_ONLY, PeerDenylist::default())
            }),
        ),
        (
            "denied",
            Box::new(|row| {
                let mut deny = PeerDenylist::default();
                deny.add(&row.fingerprint, 1);
                (vec![row.clone()], DIRECT_ONLY, deny)
            }),
        ),
        (
            "feature off",
            Box::new(|row| {
                (
                    vec![row.clone()],
                    PeerFlags {
                        enabled: false,
                        ..DIRECT_ONLY
                    },
                    PeerDenylist::default(),
                )
            }),
        ),
        (
            "project removed from the selection",
            Box::new(|row| {
                let mut row = row.clone();
                row.projects = Some(vec!["another-project".into()]);
                (vec![row], DIRECT_ONLY, PeerDenylist::default())
            }),
        ),
    ];
    for (label, change) in changes {
        let (w, view, row, id) = waiting(cx);
        let (rows, flags, deny) = change(&row);
        install(rows, flags, deny, cx);
        assert_eq!(
            w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)),
            1,
            "{label}"
        );
        assert_eq!(
            state_in(&w, &id, cx),
            ProposalState::Failed("revoked".into()),
            "{label}"
        );
        assert!(
            queued(&view, cx).is_empty(),
            "{label}: the follow-up entry is gone"
        );
        assert!(launched(&view, cx).is_empty(), "{label}");
    }
    // Changes that do not touch the direct permission leave it queued: the commands switch, the
    // starts switch, and a change of the Mono selection (direct sends have no Mono step).
    let (w, view, row, id) = waiting(cx);
    let mut other = row.clone();
    other.monos = Some(vec!["a-different-mono".into()]);
    other.accept_commands = true;
    other.accept_starts = true;
    install(
        vec![other],
        PeerFlags {
            enabled: true,
            accept_peer_commands: true,
            accept_peer_starts: true,
            accept_peer_direct: true,
        },
        none.clone(),
        cx,
    );
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 0);
    assert_eq!(state_in(&w, &id, cx), ProposalState::QueuedInSession);
    assert_eq!(queued(&view, cx).len(), 1);
    // A revoke sweep names the peer, and the follow-up the provider is taking is never torn out.
    let fp = row.fingerprint.clone();
    view.update(cx, |v, _| {
        let follow_up = v.test_queued_follow_ups()[0].clone();
        v.test_mark_sending(&follow_up);
    });
    w.manager.update(cx, |m, cx| {
        m.peer_revoke_sweep(
            SweepScope::Peer {
                peer_id: PEER,
                fingerprint: &fp,
            },
            cx,
        )
    });
    // Not removable: it is delivered, so it is Sent, not Failed.
    assert_eq!(state_in(&w, &id, cx), ProposalState::Sent);
}

#[gpui::test]
fn losing_direct_leaves_commands_alone_and_narrowing_ends_commands_and_starts_per_record(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let free = free_view(&w, cx);
    set_busy(&w, w.free, true, cx);
    let mut wide = row(&w, &mono::new_id(), true);
    wide.accept_commands = true;
    wide.accept_starts = true;
    let flags = PeerFlags {
        enabled: true,
        accept_peer_commands: true,
        accept_peer_starts: true,
        accept_peer_direct: true,
    };
    install(vec![wide.clone()], flags, PeerDenylist::default(), cx);
    let none = PeerDenylist::default();
    // A direct send waiting in the session queue...
    assert_eq!(
        send_with(
            &w,
            &request("p_dddddddd", w.free, NOW),
            &wide,
            flags,
            &none,
            NOW,
            cx
        ),
        SendReply::QueuedAtMono
    );
    // ...a command waiting at the Mono...
    let command = {
        let data = data(&w);
        let send = CommandSend {
            proposal_id: "p_cccccccc".into(),
            mono_id: "mono-one".into(),
            session_id: w.owned,
            instruction: TEXT.into(),
            created_at: NOW,
        };
        w.manager.update(cx, |m, cx| {
            m.peer_command_send(&send, &wide, &flags, &none, &data, NOW, cx)
        })
    };
    assert_eq!(command, SendReply::QueuedAtMono);
    // ...and a start waiting at the Mono.
    let start = {
        let mut data = data(&w);
        data.projects = vec![executor::SourceProject {
            id: project_id(&w),
            path: w.project.clone(),
            name: "web".into(),
        }];
        let send = peer_wire::StartSend {
            proposal_id: "p_ssssssss".into(),
            project: project_id(&w),
            instruction: TEXT.into(),
            title: None,
            mono_id: Some("mono-one".into()),
            create_mono: None,
            created_at: NOW,
        };
        let mut grant = |_: &str, _: &str, _: &[String]| -> Result<Device, String> {
            Err("not creating".into())
        };
        w.manager.update(cx, |m, cx| {
            m.peer_start_send(&send, &wide, &flags, &none, &data, NOW, &mut grant, cx)
        })
    };
    assert_eq!(start.reply, SendReply::QueuedAtMono);
    let all = commands(&w, cx);
    assert_eq!(all.len(), 3);
    let by_remote = |cx: &mut TestAppContext, remote: &str| {
        commands(&w, cx)
            .into_iter()
            .find(|c| c.remote_id == remote)
            .unwrap()
            .proposal
            .state
    };
    // Turning off only direct ends only the direct send.
    let mut no_direct = wide.clone();
    no_direct.accept_direct = false;
    install(vec![no_direct], flags, none.clone(), cx);
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 1);
    assert_eq!(
        by_remote(cx, "p_dddddddd"),
        ProposalState::Failed("revoked".into())
    );
    assert_eq!(by_remote(cx, "p_cccccccc"), ProposalState::QueuedAtMono);
    assert_eq!(by_remote(cx, "p_ssssssss"), ProposalState::QueuedAtMono);
    assert!(queued(&free, cx).is_empty());
    // Narrowing the Mono selection ends the command and the start (both go through the Mono) and
    // removes their outbox entries; narrowing alone ends nothing else.
    let mut no_mono = wide.clone();
    no_mono.monos = Some(vec!["another-mono".into()]);
    install(vec![no_mono], flags, none.clone(), cx);
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 2);
    assert_eq!(
        by_remote(cx, "p_cccccccc"),
        ProposalState::Failed("revoked".into())
    );
    assert_eq!(
        by_remote(cx, "p_ssssssss"),
        ProposalState::Failed("revoked".into())
    );
    assert!(
        outbox(&w, "mono-one", cx).iter().all(|m| !m.internal),
        "the swept messages left the Mono's outbox"
    );
    // A second pass finds nothing more.
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 0);
}

#[gpui::test]
fn narrowing_the_projects_ends_a_start_whose_project_left_the_selection(cx: &mut TestAppContext) {
    let w = world(cx, "claude");
    let mut wide = row(&w, &mono::new_id(), false);
    wide.accept_starts = true;
    let flags = PeerFlags {
        enabled: true,
        accept_peer_commands: false,
        accept_peer_starts: true,
        accept_peer_direct: false,
    };
    install(vec![wide.clone()], flags, PeerDenylist::default(), cx);
    let mut data = data(&w);
    data.projects = vec![executor::SourceProject {
        id: project_id(&w),
        path: w.project.clone(),
        name: "web".into(),
    }];
    let send = peer_wire::StartSend {
        proposal_id: "p_ssssssss".into(),
        project: project_id(&w),
        instruction: TEXT.into(),
        title: None,
        mono_id: Some("mono-one".into()),
        create_mono: None,
        created_at: NOW,
    };
    let mut grant = |_: &str, _: &str, _: &[String]| -> Result<Device, String> { Err("no".into()) };
    let reply = w.manager.update(cx, |m, cx| {
        m.peer_start_send(
            &send,
            &wide,
            &flags,
            &PeerDenylist::default(),
            &data,
            NOW,
            &mut grant,
            cx,
        )
    });
    assert_eq!(reply.reply, SendReply::QueuedAtMono);
    // The same selection: nothing to end.
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 0);
    let mut narrow = wide.clone();
    narrow.projects = Some(vec!["a-different-project".into()]);
    install(vec![narrow], flags, PeerDenylist::default(), cx);
    assert_eq!(w.manager.update(cx, |m, cx| m.peer_sweep_unadmitted(cx)), 1);
    assert_eq!(
        commands(&w, cx)[0].proposal.state,
        ProposalState::Failed("revoked".into())
    );
}

// ---- peer.status and peer.roster through the app's handler ----

fn serve_call(
    w: &World,
    method: &str,
    params: Value,
    row: &Device,
    flags: PeerFlags,
    cx: &mut TestAppContext,
) -> Result<Value, monocode_core::mobile::policy::Denial> {
    let request = PeerRequest {
        row: row.clone(),
        flags,
        deny: PeerDenylist::default(),
        method: method.into(),
        params,
    };
    let identity = PeerIdentity {
        desktop_id: "desk-1".into(),
        name: "Workstation".into(),
        version: "1".into(),
    };
    let data = data(w);
    cx.update(|cx| serve(&request, &data, &identity, &w.manager, NOW, cx))
}

#[gpui::test]
fn status_and_roster_show_unowned_sessions_and_can_direct_only_with_the_grant(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let granted = row(&w, &mono::new_id(), true);
    let plain = row(&w, &mono::new_id(), false);
    install(
        vec![granted.clone()],
        DIRECT_ONLY,
        PeerDenylist::default(),
        cx,
    );
    let ids = |value: &Value| -> Vec<(i64, Vec<String>)> {
        value["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    r["sessionId"].as_i64().unwrap(),
                    r["owners"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|o| o.as_str().unwrap().to_owned())
                        .collect(),
                )
            })
            .collect()
    };
    let without = serve_call(&w, "peer.status", json!({}), &plain, DIRECT_ONLY, cx).unwrap();
    assert_eq!(ids(&without), vec![(w.owned, vec!["mono-one".to_owned()])]);
    // Byte-identical to the answer of the plain status function (the answer before direct sends).
    let baseline =
        executor::status(&data(&w), &plain, &peer_wire::StatusRequest::default()).unwrap();
    assert_eq!(without, serde_json::to_value(baseline).unwrap());
    let with = serve_call(&w, "peer.status", json!({}), &granted, DIRECT_ONLY, cx).unwrap();
    let rows = ids(&with);
    // The unowned session of the selected project is listed with no owners; the Chief's chat and
    // the Mono's chat are listed too (the app refuses them at send time), and the other project's
    // session is not.
    assert!(rows.contains(&(w.free, Vec::new())));
    assert!(rows.contains(&(w.owned, vec!["mono-one".to_owned()])));
    assert!(rows.iter().all(|(id, _)| *id != 999_001));
    // The roster says canDirect to the grant only.
    let roster = |row: &Device, cx: &mut TestAppContext| {
        serve_call(&w, "peer.roster", json!({}), row, DIRECT_ONLY, cx).unwrap()
    };
    assert_eq!(roster(&granted, cx)["canDirect"], true);
    assert_eq!(roster(&plain, cx)["canDirect"], false);
}

#[gpui::test]
fn the_peer_direct_call_is_served_and_a_hostile_one_changes_no_row_flag_or_selection(
    cx: &mut TestAppContext,
) {
    let w = world(cx, "claude");
    let view = free_view(&w, cx);
    let mut both = row(&w, &mono::new_id(), true);
    both.accept_commands = true;
    both.accept_starts = true;
    let flags = PeerFlags {
        enabled: true,
        accept_peer_commands: true,
        accept_peer_starts: true,
        accept_peer_direct: true,
    };
    install(vec![both.clone()], flags, PeerDenylist::default(), cx);
    let snapshot = |cx: &mut TestAppContext| {
        (
            cx.update(|cx| super::peer_exec::current(cx).unwrap()),
            cx.update(|cx| w.manager.read(cx).roster.monos.len()),
        )
    };
    let before = snapshot(cx);
    let hostile = json!({
        "proposalId": "p_hostile1", "sessionId": w.free, "instruction": TEXT, "createdAt": NOW,
        "monoId": "mono-one", "project": project_id(&w), "projectId": project_id(&w),
        "monos": ["other", "*direct"], "projects": ["other"], "permission": "control",
        "acceptStarts": true, "acceptMonoCreate": true, "acceptCommands": true,
        "acceptDirect": true, "acceptPeerDirect": true, "createdMonos": ["other"],
        "createMono": {"name": "x"},
    });
    for entry in monocode_core::mobile::policy::PEER_METHODS {
        let _ = serve_call(&w, entry.name, hostile.clone(), &both, flags, cx);
    }
    // The direct call itself was served (the session got the text) and changed nothing.
    assert_eq!(launched(&view, cx), vec![format!("{SOURCE}\n\n{TEXT}")]);
    let after = snapshot(cx);
    assert_eq!(
        before, after,
        "the row, flags, deny list and Monos are unchanged"
    );
    assert_eq!(after.0.rows[0], both);
    // A method no peer may call, and a read-only peer, never reach the app's direct handler.
    assert!(serve_call(&w, "chief.propose", json!({}), &both, flags, cx).is_err());
    let mut read = both.clone();
    read.permission = Permission::Read;
    let denied = serve_call(
        &w,
        "peer.direct.send",
        serde_json::to_value(request("p_00000009", w.free, NOW)).unwrap(),
        &read,
        flags,
        cx,
    );
    assert!(denied.is_err());
    // A malformed document is invalid, not a crash.
    assert!(
        serve_call(
            &w,
            "peer.direct.send",
            json!({"sessionId": "x"}),
            &both,
            flags,
            cx
        )
        .is_err()
    );
}

// ---- The primary ----

const MONO: &str = "m-build";
/// A session of exec-1 that no Mono owns; 12 is owned by `m-build`.
const FREE: i64 = 40;

fn roster_with(can_direct: bool) -> RosterResult {
    RosterResult {
        monos: vec![RosterMono {
            mono_id: MONO.into(),
            name: "Build".into(),
            status: "idle".into(),
            projects: vec![ProjectRef {
                id: "p1".into(),
                name: "api".into(),
            }],
            can_command: true,
            session_ids: vec![12],
            ..Default::default()
        }],
        can_direct,
        ..Default::default()
    }
}

fn rows(owned: bool) -> StatusResult {
    let row = |session: i64, owners: Vec<String>| StatusRow {
        session_id: session,
        title: "Fix \u{200b}lint".into(),
        project: "api".into(),
        branch: Some("main".into()),
        busy: false,
        updated_at: T0,
        owners,
    };
    StatusResult {
        rows: vec![
            row(12, vec![MONO.into()]),
            row(FREE, if owned { vec![MONO.into()] } else { Vec::new() }),
        ],
        cut: false,
    }
}

fn bring_up(f: &Fleet, permission: Permission, roster: RosterResult, cx: &mut TestAppContext) {
    up(&f.exec[0], permission);
    poll(f, cx);
    answer(
        &f.exec[0],
        "peer.roster",
        CallResult::Ok(serde_json::to_value(roster).unwrap()),
    );
    poll(f, cx);
}

/// The Chief reads that desktop's rows (which lists the sessions and their owners).
fn read_rows(f: &Fleet, result: StatusResult, cx: &mut TestAppContext) {
    let (reply, rx) = std::sync::mpsc::channel();
    let call = mono::bridge::Call {
        session: f.w.chief_chat,
        request_id: format!("overview-{}", mono::new_id()),
        action: "chief.overview".into(),
        input: json!({"desktop": "exec-1"}),
        reply,
    };
    let handle: gpui::AnyWindowHandle = f.w.window.into();
    handle
        .update(cx, |_, window, cx| {
            f.w.manager.update(cx, |m, cx| m.app_call(call, window, cx))
        })
        .unwrap();
    cx.run_until_parked();
    answer(
        &f.exec[0],
        "peer.status",
        CallResult::Ok(serde_json::to_value(result).unwrap()),
    );
    poll(f, cx);
    rx.try_recv().unwrap().unwrap();
}

/// exec-1 up with `control`, a roster that says `canDirect`, and rows that list `FREE` unowned.
fn ready(cx: &mut TestAppContext) -> Fleet {
    let f = fleet(cx);
    bring_up(&f, Permission::Control, roster_with(true), cx);
    read_rows(&f, rows(false), cx);
    f
}

fn propose(f: &Fleet, session: i64, cx: &mut TestAppContext) -> Result<Value, String> {
    chief_call(
        f,
        "chief.propose",
        json!({"sessionId": session, "instruction": TEXT, "desktop": "exec-1"}),
        cx,
    )
}

fn proposed(f: &Fleet, cx: &mut TestAppContext) -> String {
    propose(f, FREE, cx).unwrap()["proposalId"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn card_of(f: &Fleet, id: &str, cx: &mut TestAppContext) -> crate::transcript::ChiefCard {
    f.w.manager.update(cx, |m, cx| m.chief_sync_cards_now(cx));
    cx.update(|cx| {
        let chat = f.w.manager.read(cx).chief_chat().unwrap().read(cx);
        chat.transcript
            .read(cx)
            .chief_cards()
            .cards
            .get(id)
            .cloned()
            .expect("the card is known")
    })
}

#[gpui::test]
fn an_unowned_session_of_a_desktop_that_takes_direct_sends_is_proposed_as_a_direct_card(
    cx: &mut TestAppContext,
) {
    let f = ready(cx);
    let out = propose(&f, FREE, cx).unwrap();
    assert_eq!(out["status"], "awaitingOwner");
    assert_eq!(out["desktopId"], "exec-1");
    let id = out["proposalId"].as_str().unwrap();
    let p = proposal(&f.w, id, cx);
    assert_eq!(p.route, Route::remote_direct("exec-1"));
    assert!(p.route.is_remote_direct());
    assert_eq!(p.route.local_mono(), None);
    assert_ne!(p.route, Route::Direct);
    assert_eq!(p.surface, Surface::Desktop);
    assert_eq!(p.session_id, Some(FREE));
    // What the card says of the session comes from the rows that desktop sent, cleaned.
    assert_eq!(p.session_title, "Fix lint");
    // The card names the machine and says plainly that no Mono reads the text first.
    let card = card_of(&f, id, cx);
    assert_eq!(
        card.route,
        "Directly, no Mono (workstation) \u{2192} #40 Fix lint \u{b7} api \u{b7} main"
    );
    assert!(card.open && card.state == "Waiting for your Send");
    assert_eq!(card.instruction, TEXT);
    // Nothing was sent anywhere and no local Mono or session was touched.
    assert!(sent(&f.exec[0], "peer.direct.send").is_empty());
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
    // An owned session still goes through its Mono, with the Mono's own card.
    let owned = propose(&f, 12, cx).unwrap();
    let owned = proposal(&f.w, owned["proposalId"].as_str().unwrap(), cx);
    assert_eq!(owned.route, Route::remote(MONO, "exec-1"));
    // The direct id is never a Mono: naming one for an unowned session is refused.
    let error = chief_call(
        &f,
        "chief.propose",
        json!({"sessionId": FREE, "instruction": TEXT, "desktop": "exec-1", "mono": MONO}),
        cx,
    )
    .unwrap_err();
    assert!(error.contains("leave mono out"), "{error}");
}

#[gpui::test]
fn a_direct_proposal_is_refused_with_the_reason_unless_every_condition_holds(
    cx: &mut TestAppContext,
) {
    let open = |f: &Fleet, cx: &mut TestAppContext| {
        cx.update(|cx| f.w.manager.read(cx).chief_open_count())
    };
    // Offline.
    let f = ready(cx);
    down(&f.exec[0]);
    poll(&f, cx);
    let error = propose(&f, FREE, cx).unwrap_err();
    assert!(
        error.contains("offline") || error.contains("connected"),
        "{error}"
    );
    assert_eq!(open(&f, cx), 0);
    // Read only on that machine.
    let f = fleet(cx);
    bring_up(&f, Permission::Read, roster_with(true), cx);
    read_rows(&f, rows(false), cx);
    let error = propose(&f, FREE, cx).unwrap_err();
    assert!(error.contains("read only"), "{error}");
    // The desktop does not take direct sends (canDirect false).
    let f = fleet(cx);
    bring_up(&f, Permission::Control, roster_with(false), cx);
    read_rows(&f, rows(false), cx);
    let error = propose(&f, FREE, cx).unwrap_err();
    assert!(error.contains("does not accept direct sends"), "{error}");
    // The session appears with an owner in the last rows: a Mono owns it, so no direct card.
    let f = fleet(cx);
    bring_up(&f, Permission::Control, roster_with(true), cx);
    read_rows(&f, rows(true), cx);
    let error = propose(&f, FREE, cx).unwrap_err();
    assert!(error.contains("no owner"), "{error}");
    // The session is not in the last rows at all (never read), and not in a snapshot either.
    let f = fleet(cx);
    bring_up(&f, Permission::Control, roster_with(true), cx);
    let error = propose(&f, FREE, cx).unwrap_err();
    assert!(error.contains("recent chief.overview"), "{error}");
    let f = ready(cx);
    let error = propose(&f, 9_999, cx).unwrap_err();
    assert!(error.contains("recent chief.overview"), "{error}");
    // Rows older than ten minutes no longer count.
    let f = ready(cx);
    set_clock(&f, T0 + 10 * 60_000 + 1, cx);
    let error = propose(&f, FREE, cx).unwrap_err();
    assert!(error.contains("recent chief.overview"), "{error}");
    assert_eq!(open(&f, cx), 0);
}

#[gpui::test]
fn send_writes_one_direct_call_with_the_clock_and_each_answer_maps_to_a_state(
    cx: &mut TestAppContext,
) {
    let f = ready(cx);
    let id = proposed(&f, cx);
    confirm(&f.w, &id, cx).unwrap();
    let p = proposal(&f.w, &id, cx);
    assert_eq!(p.state, ProposalState::QueuedAtPeer);
    assert_eq!(p.confirmed_at, Some(T0));
    let calls = sent(&f.exec[0], "peer.direct.send");
    assert_eq!(
        calls,
        vec![json!({"proposalId": id, "sessionId": FREE, "instruction": TEXT, "createdAt": T0})]
    );
    assert!(sent(&f.exec[0], "peer.command.send").is_empty());
    assert!(sent(&f.exec[1], "peer.direct.send").is_empty());
    // Accepted: the text is in the session (or already sent) on that desktop.
    answer(
        &f.exec[0],
        "peer.direct.send",
        CallResult::Ok(json!({"state": "queuedAtMono"})),
    );
    poll(&f, cx);
    assert_eq!(state_of(&f, &id, cx), ProposalState::QueuedInSession);
    // The executor reports the delivery.
    set_clock(&f, T0 + 20_000, cx);
    f.w.manager.update(cx, |m, cx| m.peer_tick(T0 + 20_000, cx));
    answer(
        &f.exec[0],
        "peer.command.status",
        CallResult::Ok(json!({"state": "sent"})),
    );
    poll(&f, cx);
    assert_eq!(state_of(&f, &id, cx), ProposalState::Sent);
    // The other answers.
    let cases: Vec<(CallResult, ProposalState)> = vec![
        (
            CallResult::Ok(json!({"refused": "owned"})),
            ProposalState::Refused("owned".into()),
        ),
        (
            CallResult::Ok(json!({"refused": "directOff"})),
            ProposalState::Refused("directOff".into()),
        ),
        (
            CallResult::Ok(json!({"refused": "rate"})),
            ProposalState::Refused("rate".into()),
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
        let id = proposed(&f, cx);
        confirm(&f.w, &id, cx).unwrap();
        assert_eq!(state_of(&f, &id, cx), ProposalState::QueuedAtPeer);
        answer(&f.exec[0], "peer.direct.send", result.clone());
        poll(&f, cx);
        assert_eq!(state_of(&f, &id, cx), expected, "{result:?}");
    }
}

#[gpui::test]
fn a_lost_answer_is_unknown_then_resolved_by_status_and_never_sent_again(cx: &mut TestAppContext) {
    let f = ready(cx);
    let id = proposed(&f, cx);
    confirm(&f.w, &id, cx).unwrap();
    answer(&f.exec[0], "peer.direct.send", CallResult::Lost);
    poll(&f, cx);
    assert_eq!(state_of(&f, &id, cx), ProposalState::Unknown);
    down(&f.exec[0]);
    poll(&f, cx);
    up(&f.exec[0], Permission::Control);
    poll(&f, cx);
    assert_eq!(
        sent(&f.exec[0], "peer.command.status"),
        vec![json!({"proposalId": id})]
    );
    assert_eq!(
        sent(&f.exec[0], "peer.direct.send").len(),
        1,
        "written once"
    );
    answer(
        &f.exec[0],
        "peer.command.status",
        CallResult::Ok(json!({"state": "queuedInSession"})),
    );
    poll(&f, cx);
    assert_eq!(state_of(&f, &id, cx), ProposalState::QueuedInSession);
    assert_eq!(sent(&f.exec[0], "peer.direct.send").len(), 1);
}

#[gpui::test]
fn an_offline_send_is_refused_offline_and_nothing_is_queued(cx: &mut TestAppContext) {
    let f = ready(cx);
    let id = proposed(&f, cx);
    down(&f.exec[0]);
    poll(&f, cx);
    confirm(&f.w, &id, cx).unwrap();
    assert_eq!(
        state_of(&f, &id, cx),
        ProposalState::Refused("offline".into())
    );
    assert!(
        sent(&f.exec[0], "peer.direct.send").is_empty(),
        "nothing was written"
    );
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
    // A link that dropped between the check and the write refuses the same way.
    up(&f.exec[0], Permission::Control);
    poll(&f, cx);
    answer(
        &f.exec[0],
        "peer.roster",
        CallResult::Ok(serde_json::to_value(roster_with(true)).unwrap()),
    );
    poll(&f, cx);
    let second = proposed(&f, cx);
    f.exec[0].borrow_mut().state = monocode_core::mobile::peer_link::LinkState::Offline;
    confirm(&f.w, &second, cx).unwrap();
    assert_eq!(
        state_of(&f, &second, cx),
        ProposalState::Refused("offline".into())
    );
    assert!(sent(&f.exec[0], "peer.direct.send").is_empty());
}

#[gpui::test]
fn send_checks_the_link_the_grant_and_the_owner_again_and_keeps_the_card_when_they_changed(
    cx: &mut TestAppContext,
) {
    let f = ready(cx);
    // The desktop stopped taking direct sends after the proposal.
    let id = proposed(&f, cx);
    answer_roster(&f, roster_with(false), cx);
    let error = confirm(&f.w, &id, cx).unwrap_err();
    assert!(error.contains("changed"), "{error}");
    assert_eq!(state_of(&f, &id, cx), ProposalState::AwaitingOwner);
    assert!(sent(&f.exec[0], "peer.direct.send").is_empty());
    // A Mono of that desktop owns the session now (a newer roster lists it).
    let f = ready(cx);
    let id = proposed(&f, cx);
    let mut owned = roster_with(true);
    owned.monos[0].session_ids.push(FREE);
    answer_roster(&f, owned, cx);
    let error = confirm(&f.w, &id, cx).unwrap_err();
    assert!(error.contains("changed"), "{error}");
    assert!(sent(&f.exec[0], "peer.direct.send").is_empty());
    // The link became read only.
    let f = ready(cx);
    let id = proposed(&f, cx);
    f.exec[0].borrow_mut().permission = Some(Permission::Read);
    poll(&f, cx);
    let error = confirm(&f.w, &id, cx).unwrap_err();
    assert!(error.contains("read only"), "{error}");
    assert!(sent(&f.exec[0], "peer.direct.send").is_empty());
}

/// The executor answers a fresh roster (asked on the tick or by the Chief).
fn answer_roster(f: &Fleet, roster: RosterResult, cx: &mut TestAppContext) {
    f.w.manager.update(cx, |m, cx| {
        let now = m.peer_now();
        let events = m.peer.hub.refresh_roster("exec-1", now);
        m.peer_apply_events(events, cx);
    });
    answer(
        &f.exec[0],
        "peer.roster",
        CallResult::Ok(serde_json::to_value(roster).unwrap()),
    );
    poll(f, cx);
}

#[gpui::test]
fn the_web_cannot_send_a_direct_card_and_a_remote_direct_never_reaches_a_local_mono_or_session(
    cx: &mut TestAppContext,
) {
    let f = ready(cx);
    f.w.manager
        .update(cx, |m, cx| m.update_chief(|c| c.allow_web_send = true, cx));
    let id = proposed(&f, cx);
    let error =
        f.w.manager
            .update(cx, |m, cx| m.chief_confirm(&id, Surface::Web, None, cx))
            .unwrap_err();
    assert!(error.contains("needs_desktop"), "{error}");
    assert_eq!(state_of(&f, &id, cx), ProposalState::AwaitingOwner);
    assert!(sent(&f.exec[0], "peer.direct.send").is_empty());
    // The desktop click sends it to the link only: no local Mono outbox, no local session run.
    let view = session_view(&f.w, f.w.free, cx);
    confirm(&f.w, &id, cx).unwrap();
    assert_eq!(sent(&f.exec[0], "peer.direct.send").len(), 1);
    assert!(launched(&view, cx).is_empty() && queued(&view, cx).is_empty());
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
    // The route resolves to no local Mono and is not the local direct route: asking this
    // desktop's own routing for the same session id still gives its own answer.
    let local =
        f.w.manager
            .read_with(cx, |m, _| m.chief_routing(None, f.w.free, None));
    assert!(matches!(
        local,
        Ok(super::chief_commands::Routing::Route(Route::Direct))
    ));
    // A Mono's bound send naming this proposal is refused: it is a remote route.
    let reason =
        core_chief::check_bound_send(&proposal(&f.w, &id, cx), "mono-one", FREE, TEXT).unwrap_err();
    assert!(!reason.is_empty());
}

#[gpui::test]
fn the_web_and_the_history_show_a_direct_route_and_the_desktops_list_says_can_direct(
    cx: &mut TestAppContext,
) {
    let f = ready(cx);
    let id = proposed(&f, cx);
    let p = proposal(&f.w, &id, cx);
    let (web, history) = f.w.manager.read_with(cx, |m, _| {
        (
            m.chief_web_proposal(&p, &[]),
            super::chief_history::history_rows(std::slice::from_ref(&p), &m.roster, &|_| {
                String::new()
            }),
        )
    });
    assert_eq!(
        web["route"],
        json!({"type": "direct", "desktopId": "exec-1"})
    );
    assert_eq!(history[0].route, "Directly (another desktop)");
    let out = chief_call(&f, "chief.desktops", json!({}), cx).unwrap();
    assert_eq!(out["desktops"][0]["canDirect"], true);
    assert_eq!(out["desktops"][1]["canDirect"], false);
    // A read only link never says canDirect.
    let f = fleet(cx);
    bring_up(&f, Permission::Read, roster_with(true), cx);
    let out = chief_call(&f, "chief.desktops", json!({}), cx).unwrap();
    assert_eq!(out["desktops"][0]["canDirect"], false);
}

#[gpui::test]
fn a_direct_record_with_the_reserved_route_survives_a_save_and_a_load(cx: &mut TestAppContext) {
    let f = ready(cx);
    let id = proposed(&f, cx);
    cx.run_until_parked();
    let saved = Roster::load(&locked(&f.w.store).unwrap()).unwrap();
    let kept = saved
        .chief
        .as_ref()
        .unwrap()
        .proposal(&id)
        .expect("saved with the roster");
    assert_eq!(kept.route, Route::remote_direct("exec-1"));
    let text = serde_json::to_string(kept).unwrap();
    assert!(text.contains("\"monoId\":\"*direct\""), "{text}");
}
