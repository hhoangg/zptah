use super::*;
use crate::mobile::policy::Permission;
use crate::mono::chief::{Chief, Surface};
use crate::mono::{Launch, Mono};

const PEER: &str = "11111111-1111-1111-1111-111111111111";
const OTHER_PEER: &str = "22222222-2222-2222-2222-222222222222";
const MIN: u64 = 60_000;

fn row(permission: Permission, accept: bool) -> Device {
    Device {
        id: "row-1".into(),
        name: "Studio".into(),
        fingerprint: "ab12cd34".into(),
        push: None,
        kind: DeviceKind::Peer,
        permission,
        projects: Some(vec!["p1".into()]),
        monos: Some(vec!["m1".into()]),
        server_device_id: Some(PEER.into()),
        created_at: None,
        last_seen: None,
        accept_commands: accept,
        read_sessions: false,
        accept_starts: false,
        accept_mono_create: false,
        created_monos: Vec::new(),
        accept_direct: false,
    }
}

const ON: PeerFlags = PeerFlags {
    enabled: true,
    accept_peer_commands: true,
    accept_peer_starts: false,
    accept_peer_direct: false,
};

fn roster() -> Roster {
    Roster {
        monos: vec![Mono {
            id: "m1".into(),
            launches: vec![Launch {
                session_id: 7,
                cwd: "/p".into(),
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
                thread: None,
            }],
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn command(peer: &str, remote: &str, at: u64, roster: &Roster) -> PeerCommand {
    accepted(
        roster,
        peer,
        remote,
        at,
        "m1",
        7,
        "Fix CI",
        "api",
        Some("main".into()),
        "Re-run the tests.",
        &format!("out-{remote}"),
    )
    .unwrap()
}

fn finished(mut c: PeerCommand) -> PeerCommand {
    c.proposal.accept_send(None).unwrap();
    c
}

// ---- The record and the roster ----

#[test]
fn an_accepted_command_is_a_confirmed_local_proposal_of_surface_peer_under_a_fresh_id() {
    let roster = roster();
    let c = command(PEER, "p_remote01", 5 * MIN, &roster);
    assert_eq!(c.peer_id, PEER);
    assert_eq!(c.remote_id, "p_remote01");
    assert_eq!(c.received_at, 5 * MIN);
    let p = &c.proposal;
    assert_eq!(p.surface, Surface::Peer);
    assert_eq!(p.route, Route::local("m1"));
    assert_eq!(p.state, ProposalState::QueuedAtMono);
    assert_eq!(p.outbox_id.as_deref(), Some("out-p_remote01"));
    assert_ne!(p.id, "p_remote01");
    assert!(chief::valid_proposal_id(&p.id));
}

#[test]
fn a_roster_round_trips_with_and_without_peer_commands() {
    let mut roster = roster();
    let bare = serde_json::to_value(&roster).unwrap();
    assert!(bare.get("peer_commands").is_none());
    let back: Roster = serde_json::from_value(bare).unwrap();
    assert!(back.peer_commands.is_empty());
    roster
        .peer_commands
        .push(command(PEER, "p_r1", MIN, &roster));
    let text = serde_json::to_string(&roster).unwrap();
    assert!(text.contains("peer_commands") && text.contains(r#""surface":"peer""#));
    let back: Roster = serde_json::from_str(&text).unwrap();
    assert_eq!(back.peer_commands, roster.peer_commands);
    // An old roster without the field still loads.
    let old: Roster = serde_json::from_str(r#"{"monos":[],"hiddenSessions":[]}"#).unwrap();
    assert!(old.peer_commands.is_empty() && old.chief.is_none());
}

#[test]
fn peer_commands_never_enter_the_chiefs_proposals_or_its_caps() {
    let mut roster = roster();
    roster.chief = Some(Chief::default());
    for n in 0..30 {
        let c = command(PEER, &format!("p_r{n}"), MIN, &roster);
        roster.peer_commands.push(c);
    }
    // The Chief's own cap of 5 open proposals and its history are untouched.
    let chief = roster.chief.as_ref().unwrap();
    assert!(chief.proposals.is_empty());
    assert!(chief::can_open(&chief.proposals).is_ok());
}

// ---- The store and the bound-send lookup ----

#[test]
fn with_no_chief_a_bound_send_finds_the_peer_command_and_passes_the_check() {
    let mut roster = roster();
    assert!(roster.chief.is_none());
    let c = command(PEER, "p_r1", MIN, &roster);
    let local = c.proposal.id.clone();
    let prompt = c.proposal.instruction.clone();
    roster.peer_commands.push(c);
    let BoundRef::Peer(found) = lookup_bound(&roster, &local).unwrap() else {
        panic!("expected a peer command");
    };
    assert_eq!(found.remote_id, "p_r1");
    assert!(chief::check_bound_send(&found.proposal, "m1", 7, &prompt).is_ok());
    // The primary's id is not a key of the Mono's send.
    assert!(lookup_bound(&roster, "p_r1").is_none());
    assert!(lookup_bound(&roster, "p_none").is_none());
}

#[test]
fn a_local_proposal_and_a_peer_command_with_the_same_remote_id_do_not_collide() {
    let mut roster = roster();
    let mut chief = Chief::default();
    let mut local = Proposal::new(
        1,
        7,
        "t",
        "api",
        None,
        Route::local("m1"),
        "Local text.",
        Surface::Desktop,
    )
    .unwrap();
    local.id = "p_samesame".into();
    chief.proposals.push(local);
    roster.chief = Some(chief);
    let c = command(PEER, "p_samesame", MIN, &roster);
    // The peer command got its own local id, not the primary's.
    assert_ne!(c.proposal.id, "p_samesame");
    let local_id = c.proposal.id.clone();
    roster.peer_commands.push(c);
    assert!(matches!(
        lookup_bound(&roster, "p_samesame"),
        Some(BoundRef::Chief(p)) if p.instruction == "Local text."
    ));
    assert!(matches!(
        lookup_bound(&roster, &local_id),
        Some(BoundRef::Peer(c)) if c.remote_id == "p_samesame"
    ));
    // The idempotency key is the pair, so the Chief's id never matches it.
    assert!(find_by_remote(&roster.peer_commands, PEER, "p_samesame").is_some());
}

#[test]
fn fresh_local_ids_never_repeat_one_in_the_roster() {
    let mut roster = roster();
    let mut seen = HashSet::new();
    for n in 0..300 {
        let c = command(PEER, &format!("p_r{n}"), MIN, &roster);
        assert!(seen.insert(c.proposal.id.clone()));
        roster.peer_commands.push(c);
    }
}

#[test]
fn the_idempotency_key_is_the_pair_of_peer_and_remote_id() {
    let roster = roster();
    let list = vec![
        command(PEER, "p_same", MIN, &roster),
        command(OTHER_PEER, "p_same", MIN, &roster),
    ];
    let a = find_by_remote(&list, PEER, "p_same").unwrap();
    let b = find_by_remote(&list, OTHER_PEER, "p_same").unwrap();
    assert_ne!(a.proposal.id, b.proposal.id);
    assert!(find_by_remote(&list, PEER, "p_other").is_none());
    assert!(find_by_remote(&list, "nobody", "p_same").is_none());
}

// ---- Clock and rate ----

#[test]
fn the_clock_window_is_ten_minutes_either_way() {
    let now = 100 * MIN;
    assert_eq!(check_clock(now, now), Ok(()));
    assert_eq!(check_clock(now - CLOCK_WINDOW_MS, now), Ok(()));
    assert_eq!(check_clock(now + CLOCK_WINDOW_MS, now), Ok(()));
    assert_eq!(
        check_clock(now - CLOCK_WINDOW_MS - 1, now),
        Err(Refusal::Clock)
    );
    assert_eq!(
        check_clock(now + CLOCK_WINDOW_MS + 1, now),
        Err(Refusal::Clock)
    );
    // The clock going back (a created time far above now) does not wrap.
    assert_eq!(check_clock(u64::MAX, 0), Err(Refusal::Clock));
    assert_eq!(check_clock(0, u64::MAX), Err(Refusal::Clock));
}

#[test]
fn the_twenty_first_command_in_ten_minutes_is_refused_and_the_window_slides() {
    let roster = roster();
    let mut list = Vec::new();
    let t0 = 100 * MIN;
    for n in 0..RATE_LIMIT {
        // One a minute for 20 minutes would be spread; here all inside one window.
        let at = t0 + n as u64 * 1_000;
        assert_eq!(check_rate(&list, PEER, at), Ok(()), "command {n}");
        list.push(command(PEER, &format!("p_r{n}"), at, &roster));
    }
    let now = t0 + 30_000;
    assert_eq!(recent_count(&list, PEER, now), RATE_LIMIT);
    assert_eq!(check_rate(&list, PEER, now), Err(Refusal::Rate));
    // Counted on this peer's own records: another peer is unaffected.
    assert_eq!(check_rate(&list, OTHER_PEER, now), Ok(()));
    // The oldest leaves the window exactly 10 minutes after it was received.
    assert_eq!(
        check_rate(&list, PEER, t0 + RATE_WINDOW_MS - 1),
        Err(Refusal::Rate)
    );
    assert_eq!(check_rate(&list, PEER, t0 + RATE_WINDOW_MS), Ok(()));
}

#[test]
fn the_rate_cap_is_below_the_retention_cap_so_a_key_inside_the_window_is_never_evicted() {
    const { assert!(RATE_LIMIT < RETAIN_PER_PEER) };
    assert_eq!(RATE_WINDOW_MS, CLOCK_WINDOW_MS);
    let roster = roster();
    let t0 = 100 * MIN;
    let mut list: Vec<PeerCommand> = (0..RATE_LIMIT)
        .map(|n| finished(command(PEER, &format!("p_r{n}"), t0 + n as u64, &roster)))
        .collect();
    trim_peer_commands(&mut list, t0 + RATE_WINDOW_MS - 1);
    assert_eq!(list.len(), RATE_LIMIT);
    for n in 0..RATE_LIMIT {
        assert!(find_by_remote(&list, PEER, &format!("p_r{n}")).is_some());
    }
}

// ---- Retention ----

fn many(peer: &str, n: usize, at: u64, roster: &Roster, done: bool) -> Vec<PeerCommand> {
    (0..n)
        .map(|i| {
            let c = command(
                peer,
                &format!("p_{}_{i}", &peer[..2]),
                at + i as u64,
                roster,
            );
            if done {
                finished(c)
            } else {
                c
            }
        })
        .collect()
}

#[test]
fn a_record_is_kept_for_the_clock_window_whatever_the_count() {
    let roster = roster();
    let t0 = 100 * MIN;
    let mut list = many(PEER, RETAIN_PER_PEER + 20, t0, &roster, true);
    // Inside the window nothing is evicted, however many records exist.
    trim_peer_commands(&mut list, t0 + CLOCK_WINDOW_MS - 1);
    assert_eq!(list.len(), RETAIN_PER_PEER + 20);
}

#[test]
fn past_the_window_only_records_with_more_than_fifty_newer_ones_go() {
    let roster = roster();
    let t0 = 100 * MIN;
    let total = RETAIN_PER_PEER + 20;
    let mut list = many(PEER, total, t0, &roster, true);
    let late = t0 + 1_000 + CLOCK_WINDOW_MS;
    trim_peer_commands(&mut list, late);
    // The newest 51 stay: the oldest kept record has exactly 50 newer ones.
    assert_eq!(list.len(), RETAIN_PER_PEER + 1);
    assert!(find_by_remote(
        &list,
        PEER,
        &format!("p_11_{}", total - RETAIN_PER_PEER - 1)
    )
    .is_some());
    assert!(find_by_remote(
        &list,
        PEER,
        &format!("p_11_{}", total - RETAIN_PER_PEER - 2)
    )
    .is_none());
    // Trimming again changes nothing.
    let before = list.clone();
    trim_peer_commands(&mut list, late);
    assert_eq!(list, before);
}

#[test]
fn a_record_still_in_flight_is_never_dropped() {
    let roster = roster();
    let t0 = 100 * MIN;
    let mut list = many(PEER, 1, t0, &roster, false);
    list.extend(many(PEER, RETAIN_PER_PEER + 5, t0 + 10, &roster, true));
    let live_id = list[0].proposal.id.clone();
    trim_peer_commands(&mut list, t0 + 2 * CLOCK_WINDOW_MS);
    assert!(list.iter().any(|c| c.proposal.id == live_id));
    assert!(list[0].is_live());
}

#[test]
fn another_peers_records_do_not_count_toward_the_fifty() {
    let roster = roster();
    let t0 = 100 * MIN;
    let mut list = many(PEER, 10, t0, &roster, true);
    list.extend(many(
        OTHER_PEER,
        RETAIN_PER_PEER + 30,
        t0 + 100,
        &roster,
        true,
    ));
    trim_peer_commands(&mut list, t0 + 3 * CLOCK_WINDOW_MS);
    assert_eq!(list.iter().filter(|c| c.peer_id == PEER).count(), 10);
    assert_eq!(
        list.iter().filter(|c| c.peer_id == OTHER_PEER).count(),
        RETAIN_PER_PEER + 1
    );
}

// ---- Load-time fix-up and the Mono's outbox ----

#[test]
fn fix_interrupted_fails_a_queued_peer_command_whose_outbox_entry_is_gone() {
    let roster = roster();
    let mut list = vec![
        command(PEER, "p_gone", MIN, &roster),
        command(PEER, "p_live", MIN, &roster),
        finished(command(PEER, "p_done", MIN, &roster)),
    ];
    list[1].proposal.outbox_id = Some("out-live".into());
    let live: HashSet<String> = ["out-live".to_owned()].into();
    assert_eq!(fix_interrupted_peer(&mut list, &live), 1);
    assert_eq!(
        list[0].proposal.state,
        ProposalState::Failed("interrupted".into())
    );
    assert_eq!(list[1].proposal.state, ProposalState::QueuedAtMono);
    assert_eq!(list[2].proposal.state, ProposalState::Sent);
    assert_eq!(fix_interrupted_peer(&mut list, &live), 0);
}

#[test]
fn an_outbox_loss_and_a_mono_loss_reach_peer_commands() {
    let roster = roster();
    let mut list = vec![
        command(PEER, "p_a", MIN, &roster),
        command(PEER, "p_b", MIN, &roster),
    ];
    let id = peer_outbox_lost(&mut list, "out-p_a", "discarded").unwrap();
    assert_eq!(id, list[0].proposal.id);
    assert_eq!(
        list[0].proposal.state,
        ProposalState::Failed("discarded".into())
    );
    assert!(peer_outbox_lost(&mut list, "out-p_a", "again").is_none());
    assert!(peer_outbox_lost(&mut list, "out-unknown", "x").is_none());
    // A reset keeps the queue (only_gone) so a command still in the outbox survives it.
    let still: HashSet<String> = ["out-p_b".to_owned()].into();
    assert!(peer_mono_lost(&mut list, "m1", &still, true, "reset").is_empty());
    assert_eq!(list[1].proposal.state, ProposalState::QueuedAtMono);
    // A delete takes everything waiting at the Mono, and no other Mono's.
    assert!(peer_mono_lost(&mut list, "other", &still, false, "deleted").is_empty());
    let failed = peer_mono_lost(&mut list, "m1", &still, false, "deleted");
    assert_eq!(failed, vec![list[1].proposal.id.clone()]);
    assert_eq!(
        list[1].proposal.state,
        ProposalState::Failed("deleted".into())
    );
}

// ---- The revoke sweep ----

fn in_session(mut c: PeerCommand, follow_up: &str) -> PeerCommand {
    c.proposal.accept_send(Some(follow_up.into())).unwrap();
    c
}

#[test]
fn a_revoke_sweep_removes_unsent_entries_and_fails_the_records_as_revoked() {
    let roster = roster();
    let mut list = vec![
        command(PEER, "p_out", MIN, &roster),
        in_session(command(PEER, "p_fu", MIN, &roster), "fu-1"),
        finished(command(PEER, "p_sent", MIN, &roster)),
        command(OTHER_PEER, "p_theirs", MIN, &roster),
    ];
    let sweep = peer_revoked(&mut list, PEER);
    assert_eq!(
        sweep.outbox,
        vec![("m1".to_owned(), "out-p_out".to_owned())]
    );
    assert_eq!(sweep.follow_ups, vec!["fu-1".to_owned()]);
    // The queued command waits for the removal result; only the outbox one failed.
    assert_eq!(sweep.failed.len(), 1);
    assert_eq!(
        list[0].proposal.state,
        ProposalState::Failed("revoked".into())
    );
    assert_eq!(list[1].proposal.state, ProposalState::QueuedInSession);
    assert_eq!(
        follow_up_swept(&mut list, "fu-1", true),
        Some((list[1].proposal.id.clone(), true))
    );
    assert_eq!(
        list[1].proposal.state,
        ProposalState::Failed("revoked".into())
    );
    // A command already sent is history, and another peer's command is not touched.
    assert_eq!(list[2].proposal.state, ProposalState::Sent);
    assert_eq!(list[3].proposal.state, ProposalState::QueuedAtMono);
    // A second sweep finds nothing more.
    assert_eq!(peer_revoked(&mut list, PEER), RevokeSweep::default());
}

#[test]
fn a_refused_follow_up_removal_resolves_the_command_as_sent_not_revoked() {
    let roster = roster();
    let mut list = vec![in_session(command(PEER, "p_fu", MIN, &roster), "fu-1")];
    let sweep = peer_revoked(&mut list, PEER);
    assert_eq!(sweep.follow_ups, vec!["fu-1".to_owned()]);
    assert!(sweep.failed.is_empty());
    // The provider was taking it: the removal was refused.
    assert_eq!(
        follow_up_swept(&mut list, "fu-1", false),
        Some((list[0].proposal.id.clone(), false))
    );
    assert_eq!(list[0].proposal.state, ProposalState::Sent);
    // Nothing is queued under that id any more.
    assert_eq!(follow_up_swept(&mut list, "fu-1", true), None);
}

#[test]
fn turning_the_feature_off_sweeps_every_peer() {
    let roster = roster();
    let mut list = vec![
        command(PEER, "p_a", MIN, &roster),
        command(OTHER_PEER, "p_b", MIN, &roster),
        finished(command(PEER, "p_c", MIN, &roster)),
    ];
    let sweep = revoke_all(&mut list);
    assert_eq!(sweep.outbox.len(), 2);
    assert_eq!(sweep.failed.len(), 2);
    assert_eq!(
        list[0].proposal.state,
        ProposalState::Failed("revoked".into())
    );
    assert_eq!(
        list[1].proposal.state,
        ProposalState::Failed("revoked".into())
    );
    assert_eq!(list[2].proposal.state, ProposalState::Sent);
}

// ---- Admission and the bound send ----

#[test]
fn admission_needs_the_feature_a_listed_control_row_and_both_toggles() {
    let deny = PeerDenylist::default();
    let control = row(Permission::Control, true);
    assert_eq!(peer_admission(Some(&control), &ON, &deny), Ok(()));
    assert_eq!(
        peer_admission(Some(&control), &PeerFlags::default(), &deny),
        Err(Refusal::Disabled)
    );
    assert_eq!(peer_admission(None, &ON, &deny), Err(Refusal::Revoked));
    let mut phone = row(Permission::Control, true);
    phone.kind = DeviceKind::Web;
    assert_eq!(
        peer_admission(Some(&phone), &ON, &deny),
        Err(Refusal::Revoked)
    );
    let read = row(Permission::Read, true);
    assert_eq!(
        peer_admission(Some(&read), &ON, &deny),
        Err(Refusal::ReadOnly)
    );
    // The row's own switch, and the executor's.
    let off_row = row(Permission::Control, false);
    assert_eq!(
        peer_admission(Some(&off_row), &ON, &deny),
        Err(Refusal::NotAccepting)
    );
    let off_toggle = PeerFlags {
        enabled: true,
        accept_peer_commands: false,
        accept_peer_starts: false,
        accept_peer_direct: false,
    };
    assert_eq!(
        peer_admission(Some(&control), &off_toggle, &deny),
        Err(Refusal::NotAccepting)
    );
    // The deny list wins over a confirmed row.
    let mut denied = PeerDenylist::default();
    denied.add("ab12cd34", 1);
    assert_eq!(
        peer_admission(Some(&control), &ON, &denied),
        Err(Refusal::Revoked)
    );
    // Reading status needs only presence.
    assert_eq!(peer_present(Some(&read), &ON, &deny), Ok(()));
}

#[test]
fn a_bound_send_is_refused_when_the_peer_is_no_longer_admitted_and_passes_otherwise() {
    let roster = roster();
    let c = command(PEER, "p_r1", MIN, &roster);
    let prompt = c.proposal.instruction.clone();
    let deny = PeerDenylist::default();
    let control = row(Permission::Control, true);
    assert_eq!(
        check_peer_bound_send(&c, Some(&control), &ON, &deny, "m1", 7, &prompt),
        Ok(())
    );
    let denied = |d: &PeerDenylist, r: Option<&Device>, f: &PeerFlags| {
        check_peer_bound_send(&c, r, f, d, "m1", 7, &prompt)
    };
    // Revoked (deny list), the row gone, the feature off, control lost, accept switched off.
    let mut deny_now = PeerDenylist::default();
    deny_now.add("ab12cd34", 5);
    assert_eq!(
        denied(&deny_now, Some(&control), &ON),
        Err(BoundDenied::Admission(Refusal::Revoked))
    );
    assert_eq!(
        denied(&deny, None, &ON),
        Err(BoundDenied::Admission(Refusal::Revoked))
    );
    assert_eq!(
        denied(&deny, Some(&control), &PeerFlags::default()),
        Err(BoundDenied::Admission(Refusal::Disabled))
    );
    let read = row(Permission::Read, true);
    assert_eq!(
        denied(&deny, Some(&read), &ON),
        Err(BoundDenied::Admission(Refusal::ReadOnly))
    );
    let off = row(Permission::Control, false);
    assert_eq!(
        denied(&deny, Some(&off), &ON),
        Err(BoundDenied::Admission(Refusal::NotAccepting))
    );
    // A row of another peer does not stand in for this command's peer.
    let mut other = row(Permission::Control, true);
    other.server_device_id = Some(OTHER_PEER.into());
    assert_eq!(
        denied(&deny, Some(&other), &ON),
        Err(BoundDenied::Admission(Refusal::Revoked))
    );
    // Admission passed: the ordinary bound-send rules decide (wrong Mono, wrong session, text).
    assert!(matches!(
        check_peer_bound_send(&c, Some(&control), &ON, &deny, "m2", 7, &prompt),
        Err(BoundDenied::Check(_))
    ));
    assert!(matches!(
        check_peer_bound_send(&c, Some(&control), &ON, &deny, "m1", 8, &prompt),
        Err(BoundDenied::Check(_))
    ));
    assert!(matches!(
        check_peer_bound_send(&c, Some(&control), &ON, &deny, "m1", 7, "something else"),
        Err(BoundDenied::Check(_))
    ));
}

#[test]
fn the_revoke_race_a_swept_command_is_refused_and_a_send_past_the_sweep_is_stopped_by_admission() {
    let mut roster = roster();
    let accepted = command(PEER, "p_r1", MIN, &roster);
    let local = accepted.proposal.id.clone();
    let prompt = accepted.proposal.instruction.clone();
    roster.peer_commands.push(accepted);
    let control = row(Permission::Control, true);
    let none = PeerDenylist::default();
    // Accepted and queued at the Mono: the send would pass.
    let lookup = |roster: &Roster| match lookup_bound(roster, &local) {
        Some(BoundRef::Peer(c)) => c.clone(),
        other => panic!("{other:?}"),
    };
    assert!(check_peer_bound_send(
        &lookup(&roster),
        Some(&control),
        &ON,
        &none,
        "m1",
        7,
        &prompt
    )
    .is_ok());
    // The owner revokes: the deny list gets the fingerprint, the sweep runs.
    let mut denied = PeerDenylist::default();
    denied.add("ab12cd34", 9);
    let sweep = peer_revoked(&mut roster.peer_commands, PEER);
    assert_eq!(sweep.outbox, vec![("m1".to_owned(), "out-p_r1".to_owned())]);
    let after = lookup(&roster);
    assert_eq!(
        after.proposal.state,
        ProposalState::Failed("revoked".into())
    );
    // The Mono's later send with the proposal id is refused.
    assert!(matches!(
        check_peer_bound_send(&after, Some(&control), &ON, &denied, "m1", 7, &prompt),
        Err(BoundDenied::Admission(Refusal::Revoked))
    ));
    // A send already past the sweep (record still queued, revoke only on the deny list) is stopped
    // by the admission re-check alone.
    let racing = command(PEER, "p_r2", MIN, &roster);
    assert_eq!(racing.proposal.state, ProposalState::QueuedAtMono);
    assert!(matches!(
        check_peer_bound_send(
            &racing,
            Some(&control),
            &ON,
            &denied,
            "m1",
            7,
            &racing.proposal.instruction
        ),
        Err(BoundDenied::Admission(Refusal::Revoked))
    ));
    // And even with admission restored, a swept record fails the ordinary state check.
    assert!(matches!(
        check_peer_bound_send(&after, Some(&control), &ON, &none, "m1", 7, &prompt),
        Err(BoundDenied::Check(_))
    ));
}

#[test]
fn a_sent_command_is_unchanged_by_a_feature_off_sweep_and_stays_history() {
    let roster = roster();
    let mut list = vec![finished(command(PEER, "p_sent", MIN, &roster))];
    assert_eq!(revoke_all(&mut list), RevokeSweep::default());
    assert_eq!(list[0].proposal.state, ProposalState::Sent);
}

// ---- Phase 5: starts of new work ----

const STARTS_ON: PeerFlags = PeerFlags {
    enabled: true,
    accept_peer_commands: false,
    accept_peer_starts: true,
    accept_peer_direct: false,
};

/// A control row with starts as asked (and commands as asked), selection `p1` / `m1`.
fn start_row(commands: bool, starts: bool, create: bool) -> Device {
    let mut row = row(Permission::Control, commands);
    row.accept_starts = starts;
    row.accept_mono_create = create;
    row
}

fn start_cmd(peer: &str, remote: &str, at: u64, roster: &Roster) -> PeerCommand {
    accepted_start(
        roster,
        peer,
        remote,
        at,
        "m1",
        "/work/api",
        "api",
        Some("Fix CI".into()),
        "Add a changelog entry.",
        &format!("out-{remote}"),
    )
    .unwrap()
}

#[test]
fn an_accepted_start_is_a_confirmed_local_start_proposal_of_surface_peer_under_a_fresh_id() {
    let roster = roster();
    let c = start_cmd(PEER, "p_start01", 5 * MIN, &roster);
    let p = &c.proposal;
    assert!(c.is_start() && c.is_live());
    assert_eq!(p.surface, Surface::Peer);
    assert_eq!(p.route, Route::local("m1"));
    assert_eq!(p.state, ProposalState::QueuedAtMono);
    assert_eq!(p.outbox_id.as_deref(), Some("out-p_start01"));
    assert_eq!(p.session_id, None);
    assert_eq!(p.project, "api");
    assert!(matches!(
        &p.kind,
        chief::ProposalKind::Start { project, title }
            if project == "/work/api" && title.as_deref() == Some("Fix CI")
    ));
    assert_ne!(p.id, "p_start01");
    assert!(chief::valid_proposal_id(&p.id));
    // A command record is not a start.
    assert!(!command(PEER, "p_cmd01", MIN, &roster).is_start());
}

#[test]
fn start_admission_needs_the_feature_a_listed_control_row_and_both_start_switches() {
    let deny = PeerDenylist::default();
    let row_on = start_row(false, true, false);
    assert_eq!(start_admission(Some(&row_on), &STARTS_ON, &deny), Ok(()));
    assert_eq!(
        start_admission(Some(&row_on), &PeerFlags::default(), &deny),
        Err(Refusal::Disabled)
    );
    assert_eq!(
        start_admission(None, &STARTS_ON, &deny),
        Err(Refusal::Revoked)
    );
    let mut denied = PeerDenylist::default();
    denied.add("ab12cd34", 1);
    assert_eq!(
        start_admission(Some(&row_on), &STARTS_ON, &denied),
        Err(Refusal::Revoked)
    );
    // The executor's start switch off, or the row's.
    let master_off = PeerFlags {
        accept_peer_starts: false,
        accept_peer_direct: false,
        ..STARTS_ON
    };
    assert_eq!(
        start_admission(Some(&row_on), &master_off, &deny),
        Err(Refusal::StartsOff)
    );
    assert_eq!(
        start_admission(Some(&start_row(true, false, false)), &STARTS_ON, &deny),
        Err(Refusal::StartsOff)
    );
    // Read-only is read only, whatever the switches say.
    let mut read = start_row(true, true, true);
    read.permission = Permission::Read;
    assert_eq!(
        start_admission(Some(&read), &STARTS_ON, &deny),
        Err(Refusal::ReadOnly)
    );
}

#[test]
fn starts_and_commands_are_admitted_independently() {
    let deny = PeerDenylist::default();
    let both = PeerFlags {
        accept_peer_commands: true,
        ..STARTS_ON
    };
    // Commands on, starts off: a command passes and a start does not.
    let commands_only = start_row(true, false, false);
    assert_eq!(peer_admission(Some(&commands_only), &both, &deny), Ok(()));
    assert!(start_admission(Some(&commands_only), &both, &deny).is_err());
    // Starts on, commands off: the other way round.
    let starts_only = start_row(false, true, false);
    assert!(peer_admission(Some(&starts_only), &both, &deny).is_err());
    assert_eq!(start_admission(Some(&starts_only), &both, &deny), Ok(()));
}

#[test]
fn a_bound_start_passes_with_the_chief_off_and_is_refused_once_the_peer_loses_a_start_permission() {
    let mut roster = roster();
    assert!(roster.chief.is_none());
    let c = start_cmd(PEER, "p_s1", MIN, &roster);
    let local = c.proposal.id.clone();
    roster.peer_commands.push(c);
    // The lookup that serves `sessions.send` finds a start too, with the Chief off.
    let found = lookup_bound(&roster, &local).unwrap();
    let BoundRef::Peer(c) = found else {
        panic!("a peer command")
    };
    let prompt = c.proposal.instruction.clone();
    let deny = PeerDenylist::default();
    let row_on = start_row(false, true, false);
    let check = |row: Option<&Device>, flags: &PeerFlags, deny: &PeerDenylist| {
        check_peer_bound_start(c, row, flags, deny, "m1", "/work/api", "p1", &prompt)
    };
    assert_eq!(check(Some(&row_on), &STARTS_ON, &deny), Ok(()));
    // Row gone (revoked), deny list, feature off, master switch off, row switch off, downgrade.
    assert_eq!(
        check(None, &STARTS_ON, &deny),
        Err(BoundDenied::Admission(Refusal::Revoked))
    );
    let mut denied = PeerDenylist::default();
    denied.add("ab12cd34", 5);
    assert_eq!(
        check(Some(&row_on), &STARTS_ON, &denied),
        Err(BoundDenied::Admission(Refusal::Revoked))
    );
    assert_eq!(
        check(Some(&row_on), &PeerFlags::default(), &deny),
        Err(BoundDenied::Admission(Refusal::Disabled))
    );
    let master_off = PeerFlags {
        accept_peer_starts: false,
        accept_peer_direct: false,
        ..STARTS_ON
    };
    assert_eq!(
        check(Some(&row_on), &master_off, &deny),
        Err(BoundDenied::Admission(Refusal::StartsOff))
    );
    assert_eq!(
        check(Some(&start_row(false, false, false)), &STARTS_ON, &deny),
        Err(BoundDenied::Admission(Refusal::StartsOff))
    );
    let mut read = start_row(false, true, false);
    read.permission = Permission::Read;
    assert_eq!(
        check(Some(&read), &STARTS_ON, &deny),
        Err(BoundDenied::Admission(Refusal::ReadOnly))
    );
    // Another peer's row does not stand in.
    let mut other = start_row(false, true, false);
    other.server_device_id = Some(OTHER_PEER.into());
    assert_eq!(
        check(Some(&other), &STARTS_ON, &deny),
        Err(BoundDenied::Admission(Refusal::Revoked))
    );
    // The Mono or the project left the selection.
    let mut no_mono = row_on.clone();
    no_mono.monos = Some(vec!["other".into()]);
    assert_eq!(
        check(Some(&no_mono), &STARTS_ON, &deny),
        Err(BoundDenied::Admission(Refusal::NotSelected))
    );
    let mut no_project = row_on.clone();
    no_project.projects = Some(vec!["other".into()]);
    assert_eq!(
        check(Some(&no_project), &STARTS_ON, &deny),
        Err(BoundDenied::Admission(Refusal::NotSelected))
    );
}

#[test]
fn a_bound_start_must_name_the_stored_project_mono_and_text() {
    let roster = roster();
    let c = start_cmd(PEER, "p_s1", MIN, &roster);
    let prompt = c.proposal.instruction.clone();
    let deny = PeerDenylist::default();
    let row_on = start_row(false, true, false);
    let run = |mono: &str, project: &str, prompt: &str| {
        check_peer_bound_start(
            &c,
            Some(&row_on),
            &STARTS_ON,
            &deny,
            mono,
            project,
            "p1",
            prompt,
        )
    };
    assert_eq!(run("m1", "/work/api", &prompt), Ok(()));
    assert!(matches!(
        run("m1", "/work/other", &prompt),
        Err(BoundDenied::Check(_))
    ));
    // A Mono outside the selection fails the admission; a selected Mono the start is not routed
    // through fails the ordinary check.
    assert_eq!(
        run("m2", "/work/api", &prompt),
        Err(BoundDenied::Admission(Refusal::NotSelected))
    );
    let mut wide = row_on.clone();
    wide.monos = Some(vec!["m1".into(), "m2".into()]);
    assert!(matches!(
        check_peer_bound_start(
            &c,
            Some(&wide),
            &STARTS_ON,
            &deny,
            "m2",
            "/work/api",
            "p1",
            &prompt
        ),
        Err(BoundDenied::Check(_))
    ));
    assert!(matches!(
        run("m1", "/work/api", "something else"),
        Err(BoundDenied::Check(_))
    ));
    // A command record is not a start, and a start is not a command.
    let cmd = command(PEER, "p_c1", MIN, &roster);
    assert!(matches!(
        check_peer_bound_start(
            &cmd,
            Some(&row_on),
            &STARTS_ON,
            &deny,
            "m1",
            "/p",
            "p1",
            &prompt
        ),
        Err(BoundDenied::Check(_))
    ));
    let commands_row = start_row(true, true, false);
    let both = PeerFlags {
        accept_peer_commands: true,
        ..STARTS_ON
    };
    assert!(matches!(
        check_peer_bound_send(&c, Some(&commands_row), &both, &deny, "m1", 7, &prompt),
        Err(BoundDenied::Check(_))
    ));
}

#[test]
fn the_revoke_sweep_covers_start_commands_like_commands() {
    let roster = roster();
    let mut list = vec![
        start_cmd(PEER, "p_s1", MIN, &roster),
        command(PEER, "p_c1", MIN, &roster),
        start_cmd(OTHER_PEER, "p_s2", MIN, &roster),
    ];
    let sweep = peer_revoked(&mut list, PEER);
    assert_eq!(sweep.failed.len(), 2);
    assert_eq!(
        list[0].proposal.state,
        ProposalState::Failed("revoked".into())
    );
    assert_eq!(
        list[1].proposal.state,
        ProposalState::Failed("revoked".into())
    );
    assert_eq!(list[2].proposal.state, ProposalState::QueuedAtMono);
    // Turning the feature off ends every peer's start as well.
    let sweep = revoke_all(&mut list);
    assert_eq!(sweep.failed.len(), 1);
    assert_eq!(
        list[2].proposal.state,
        ProposalState::Failed("revoked".into())
    );
}

#[test]
fn losing_only_the_start_permission_sweeps_only_the_starts_and_the_other_way_round() {
    let roster = roster();
    let mut list = vec![
        start_cmd(PEER, "p_s1", MIN, &roster),
        command(PEER, "p_c1", MIN, &roster),
    ];
    let sweep = peer_revoked_kinds(
        &mut list,
        PEER,
        SweepKinds {
            commands: false,
            starts: true,
            directs: false,
        },
    );
    assert_eq!(sweep.failed.len(), 1);
    assert_eq!(
        list[0].proposal.state,
        ProposalState::Failed("revoked".into())
    );
    assert_eq!(list[1].proposal.state, ProposalState::QueuedAtMono);
    let sweep = peer_revoked_kinds(
        &mut list,
        PEER,
        SweepKinds {
            commands: true,
            starts: false,
            directs: false,
        },
    );
    assert_eq!(sweep.failed.len(), 1);
    assert_eq!(
        list[1].proposal.state,
        ProposalState::Failed("revoked".into())
    );
}

#[test]
fn a_record_is_admitted_by_the_permission_of_its_own_kind() {
    let roster = roster();
    let start = start_cmd(PEER, "p_s1", MIN, &roster);
    let cmd = command(PEER, "p_c1", MIN, &roster);
    let deny = PeerDenylist::default();
    let both = PeerFlags {
        accept_peer_commands: true,
        accept_peer_starts: true,
        accept_peer_direct: false,
        ..ON
    };
    let commands_only = start_row(true, false, false);
    assert!(command_admitted(&cmd, Some(&commands_only), &both, &deny));
    assert!(!command_admitted(
        &start,
        Some(&commands_only),
        &both,
        &deny
    ));
    let starts_only = start_row(false, true, false);
    assert!(command_admitted(&start, Some(&starts_only), &both, &deny));
    assert!(!command_admitted(&cmd, Some(&starts_only), &both, &deny));
    assert!(!command_admitted(&start, None, &both, &deny));
}

#[test]
fn a_start_counts_toward_the_same_rate_cap_as_commands() {
    let roster = roster();
    let mut list: Vec<PeerCommand> = (0..19)
        .map(|n| command(PEER, &format!("p_c{n}"), MIN, &roster))
        .collect();
    list.push(start_cmd(PEER, "p_s1", MIN, &roster));
    assert_eq!(recent_count(&list, PEER, MIN), 20);
    assert_eq!(check_rate(&list, PEER, MIN), Err(Refusal::Rate));
    assert_eq!(check_rate(&list, OTHER_PEER, MIN), Ok(()));
}

#[test]
fn a_created_mono_joins_the_row_only_through_the_executors_own_grant_and_within_the_cap() {
    let deny = PeerDenylist::default();
    let flags = STARTS_ON;
    let mut row = start_row(false, true, true);
    let alive = |ids: &[&str]| ids.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    assert_eq!(
        grant_created_mono(&mut row, &flags, &deny, "new1", &alive(&["new1"]), 3),
        Ok(())
    );
    assert_eq!(row.created_monos, vec!["new1".to_owned()]);
    assert_eq!(row.monos, Some(vec!["m1".to_owned(), "new1".to_owned()]));
    // Idempotent for the same id.
    assert!(grant_created_mono(&mut row, &flags, &deny, "new1", &alive(&["new1"]), 3).is_ok());
    assert_eq!(row.created_monos.len(), 1);
    // The cap counts only Monos that still exist.
    grant_created_mono(
        &mut row,
        &flags,
        &deny,
        "new2",
        &alive(&["new1", "new2"]),
        3,
    )
    .unwrap();
    grant_created_mono(
        &mut row,
        &flags,
        &deny,
        "new3",
        &alive(&["new1", "new2", "new3"]),
        3,
    )
    .unwrap();
    let all = alive(&["new1", "new2", "new3", "new4"]);
    let before = row.clone();
    assert!(grant_created_mono(&mut row, &flags, &deny, "new4", &all, 3).is_err());
    assert_eq!(row, before, "a refusal changes nothing");
    // new1 was deleted by the owner: a slot is free again.
    let without = alive(&["new2", "new3", "new4"]);
    assert!(grant_created_mono(&mut row, &flags, &deny, "new4", &without, 3).is_ok());
}

#[test]
fn a_created_mono_is_granted_only_with_every_start_and_create_flag_and_never_a_reserved_id() {
    let deny = PeerDenylist::default();
    let alive = vec!["x".to_owned()];
    let cases: [(Device, PeerFlags); 5] = [
        (start_row(false, true, false), STARTS_ON),
        (start_row(false, false, true), STARTS_ON),
        (
            start_row(false, true, true),
            PeerFlags {
                accept_peer_starts: false,
                accept_peer_direct: false,
                ..STARTS_ON
            },
        ),
        (start_row(false, true, true), PeerFlags::default()),
        (
            {
                let mut read = start_row(false, true, true);
                read.permission = Permission::Read;
                read
            },
            STARTS_ON,
        ),
    ];
    for (mut row, flags) in cases {
        let before = row.clone();
        assert!(grant_created_mono(&mut row, &flags, &deny, "x", &alive, 3).is_err());
        assert_eq!(row, before);
    }
    let mut row = start_row(false, true, true);
    for reserved in ["*new", "*x", ""] {
        assert!(grant_created_mono(&mut row, &STARTS_ON, &deny, reserved, &alive, 3).is_err());
    }
    let mut denied = PeerDenylist::default();
    denied.add("ab12cd34", 1);
    assert!(grant_created_mono(&mut row, &STARTS_ON, &denied, "x", &alive, 3).is_err());
}
