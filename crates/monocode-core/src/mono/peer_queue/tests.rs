use super::*;
use crate::mono::chief::{self, Route, Surface};
use std::collections::HashSet;

const T0: u64 = 1_000_000_000;

fn remote(session: i64, text: &str) -> Proposal {
    Proposal::new(
        T0,
        session,
        "CI fix",
        "api",
        Some("main".into()),
        Route::remote("mono-a", "desk-1"),
        text,
        Surface::Desktop,
    )
    .unwrap()
}

fn queued(session: i64, at: u64) -> Proposal {
    let mut p = remote(session, "run the tests");
    p.queue_offline(at, "peer-1", "key-1").unwrap();
    p
}

#[test]
fn queueing_confirms_nothing_and_records_the_queue() {
    let mut p = remote(1, "run the tests");
    p.queue_offline(T0, "peer-1", "key-1").unwrap();
    assert_eq!(p.state, ProposalState::QueuedOffline);
    assert_eq!(p.confirmed_at, None);
    let info = p.queue.clone().unwrap();
    assert_eq!(info.queued_at, T0);
    assert_eq!(info.expires_at, T0 + QUEUE_TTL_MS);
    assert!(!p.is_open());
    assert!(p.is_queued());
}

#[test]
fn only_an_open_remote_proposal_with_a_confirmed_link_can_be_queued() {
    let mut local = Proposal::new(
        T0,
        1,
        "t",
        "p",
        None,
        Route::local("m"),
        "x",
        Surface::Desktop,
    )
    .unwrap();
    assert!(local.queue_offline(T0, "p", "k").is_err());
    let mut p = remote(1, "x");
    assert!(p.queue_offline(T0, "", "k").is_err());
    assert!(p.queue_offline(T0, "p", "").is_err());
    assert_eq!(p.state, ProposalState::AwaitingOwner);
    p.queue_offline(T0, "p", "k").unwrap();
    assert!(p.queue_offline(T0, "p", "k").is_err());
}

#[test]
fn expiry_is_exact_and_checked_before_a_reconfirm() {
    let mut p = queued(1, T0);
    assert_eq!(p.queue_due(T0 + QUEUE_TTL_MS - 1), None);
    assert_eq!(p.queue_due(T0 + QUEUE_TTL_MS), Some(reason::EXPIRED));
    p.offer_reconfirm().unwrap();
    assert!(p.reconfirm(T0 + QUEUE_TTL_MS).is_err());
    assert_eq!(p.state, ProposalState::AwaitingReconfirm);
    assert_eq!(p.confirmed_at, None);
    p.reconfirm(T0 + QUEUE_TTL_MS - 1).unwrap();
    assert_eq!(p.state, ProposalState::QueuedAtPeer);
    assert_eq!(p.confirmed_at, Some(T0 + QUEUE_TTL_MS - 1));
}

#[test]
fn a_stored_expiry_beyond_the_ttl_is_clamped() {
    let mut p = queued(1, T0);
    p.queue.as_mut().unwrap().expires_at = u64::MAX;
    assert_eq!(p.queue_due(T0 + QUEUE_TTL_MS), Some(reason::EXPIRED));
}

#[test]
fn a_clock_behind_the_queue_time_fails_closed_beyond_the_tolerance() {
    let p = queued(1, T0);
    assert_eq!(p.queue_due(T0 - QUEUE_SKEW_TOLERANCE_MS), None);
    assert_eq!(
        p.queue_due(T0 - QUEUE_SKEW_TOLERANCE_MS - 1),
        Some(reason::CLOCK)
    );
}

#[test]
fn a_queued_state_without_a_record_is_invalid() {
    let mut p = queued(1, T0);
    p.queue = None;
    assert_eq!(p.queue_due(T0), Some(reason::INVALID));
    assert_eq!(remote(1, "x").queue_due(T0), None);
}

#[test]
fn only_an_offered_command_can_be_reconfirmed_and_only_once() {
    let mut p = queued(1, T0);
    assert!(p.reconfirm(T0 + 1).is_err());
    assert_eq!(p.state, ProposalState::QueuedOffline);
    p.offer_reconfirm().unwrap();
    assert!(p.offer_reconfirm().is_err());
    p.reconfirm(T0 + 1).unwrap();
    assert!(p.reconfirm(T0 + 2).is_err());
    assert_eq!(p.state, ProposalState::QueuedAtPeer);
}

#[test]
fn the_offer_can_be_withdrawn_and_a_drop_is_terminal() {
    let mut p = queued(1, T0);
    assert!(p.withdraw_reconfirm().is_err());
    p.offer_reconfirm().unwrap();
    p.withdraw_reconfirm().unwrap();
    assert_eq!(p.state, ProposalState::QueuedOffline);
    p.drop_queued(reason::REVOKED).unwrap();
    assert_eq!(p.state, ProposalState::Refused("revoked".into()));
    assert!(p.state.is_terminal());
    assert!(p.drop_queued(reason::REVOKED).is_err());
    assert!(p.offer_reconfirm().is_err());
}

#[test]
fn cancel_works_from_both_queued_states_and_edit_from_neither() {
    let mut a = queued(1, T0);
    assert!(a.edit("other text").is_err());
    a.cancel().unwrap();
    assert_eq!(a.state, ProposalState::Cancelled);
    let mut b = queued(1, T0);
    b.offer_reconfirm().unwrap();
    assert!(b.edit("other text").is_err());
    b.cancel().unwrap();
    assert_eq!(b.state, ProposalState::Cancelled);
}

#[test]
fn an_executor_report_cannot_move_a_queued_command() {
    let mut p = queued(1, T0);
    assert!(p.apply_peer_state(ProposalState::Sent).is_err());
    assert!(p.mark_unknown().is_err());
    assert!(p.confirm_via_peer(T0).is_err());
    p.offer_reconfirm().unwrap();
    assert!(p.apply_peer_state(ProposalState::Sent).is_err());
    assert!(p.confirm_via_peer(T0).is_err());
}

#[test]
fn caps_per_executor_and_in_total() {
    let mut all: Vec<Proposal> = (0..QUEUE_MAX_PER_EXECUTOR as i64)
        .map(|i| queued(i, T0))
        .collect();
    assert_eq!(can_queue(&all, "desk-1"), Err(reason::QUEUE_FULL));
    assert_eq!(can_queue(&all, "desk-2"), Ok(()));
    let mut other = remote(9, "x");
    other.route = Route::remote("mono-b", "desk-2");
    other.queue_offline(T0, "peer-2", "key-2").unwrap();
    all.push(other.clone());
    let mut again = other.clone();
    again.id = "p_other".into();
    all.push(again);
    assert_eq!(all.len(), QUEUE_MAX_TOTAL);
    assert_eq!(can_queue(&all, "desk-3"), Err(reason::QUEUE_FULL));
    // A finished command does not count.
    all[0].cancel().unwrap();
    assert_eq!(can_queue(&all, "desk-3"), Ok(()));
}

#[test]
fn first_in_first_out_per_session_and_executor() {
    let first = queued(5, T0);
    let second = queued(5, T0 + 10);
    let other_session = queued(6, T0 + 20);
    let mut all = vec![second.clone(), first.clone(), other_session.clone()];
    assert!(is_next_for_session(&all, &first.id));
    assert!(!is_next_for_session(&all, &second.id));
    assert!(is_next_for_session(&all, &other_session.id));
    // Cancelling or expiring the earlier one unblocks the next.
    all[1].cancel().unwrap();
    assert!(is_next_for_session(&all, &second.id));
    // An earlier command whose answer is missing blocks it as well.
    let mut waiting = queued(5, T0 - 10);
    waiting.offer_reconfirm().unwrap();
    waiting.reconfirm(T0).unwrap();
    all.push(waiting.clone());
    assert!(!is_next_for_session(&all, &second.id));
    all.last_mut().unwrap().mark_unknown().unwrap();
    assert!(!is_next_for_session(&all, &second.id));
    all.last_mut()
        .unwrap()
        .apply_peer_state(ProposalState::Sent)
        .unwrap();
    assert!(is_next_for_session(&all, &second.id));
    assert!(!is_next_for_session(&all, "p_missing"));
}

#[test]
fn equal_queue_times_keep_the_stored_order() {
    let a = queued(5, T0);
    let b = queued(5, T0);
    let all = vec![a.clone(), b.clone()];
    assert!(is_next_for_session(&all, &a.id));
    assert!(!is_next_for_session(&all, &b.id));
}

#[test]
fn the_digest_changes_with_every_field_the_card_shows() {
    let base = queued(1, T0);
    let d = digest(&base, "Workstation", "Mono A");
    assert_eq!(d, digest(&base, "Workstation", "Mono A"));
    let mut seen: HashSet<String> = HashSet::from([d]);
    let mut check = |p: &Proposal, machine: &str, mono: &str| {
        assert!(
            seen.insert(digest(p, machine, mono)),
            "digest did not change"
        );
    };
    check(&base, "Other box", "Mono A");
    check(&base, "Workstation", "Mono B");
    let mut p = base.clone();
    p.instruction = "run the tests twice".into();
    check(&p, "Workstation", "Mono A");
    let mut p = base.clone();
    p.session_title = "Other".into();
    check(&p, "Workstation", "Mono A");
    let mut p = base.clone();
    p.project = "web".into();
    check(&p, "Workstation", "Mono A");
    let mut p = base.clone();
    p.branch = None;
    check(&p, "Workstation", "Mono A");
    let mut p = base.clone();
    p.session_id = Some(2);
    check(&p, "Workstation", "Mono A");
    let mut p = base.clone();
    p.route = Route::remote("mono-b", "desk-1");
    check(&p, "Workstation", "Mono A");
    let mut p = base.clone();
    p.route = Route::remote("mono-a", "desk-2");
    check(&p, "Workstation", "Mono A");
    let mut p = base.clone();
    p.queue.as_mut().unwrap().executor_key = "key-2".into();
    check(&p, "Workstation", "Mono A");
    let mut p = base.clone();
    p.queue.as_mut().unwrap().peer_id = "peer-2".into();
    check(&p, "Workstation", "Mono A");
    let mut p = base.clone();
    p.queue.as_mut().unwrap().queued_at += 1;
    check(&p, "Workstation", "Mono A");
}

#[test]
fn the_digest_does_not_confuse_field_boundaries() {
    let mut a = queued(1, T0);
    let mut b = a.clone();
    a.project = "ab".into();
    a.session_title = "c".into();
    b.project = "a".into();
    b.session_title = "bc".into();
    assert_ne!(digest(&a, "m", "n"), digest(&b, "m", "n"));
}

#[test]
fn a_restart_resets_an_offer_and_keeps_a_waiting_command() {
    let mut offered = queued(1, T0);
    offered.offer_reconfirm().unwrap();
    let waiting = queued(2, T0);
    let mut all = vec![offered, waiting];
    let changed = chief::fix_interrupted(&mut all, &HashSet::new());
    assert_eq!(changed, 1);
    assert!(all.iter().all(|p| p.state == ProposalState::QueuedOffline));
}

#[test]
fn serde_round_trips_the_queue_and_an_old_record_loads() {
    let p = queued(1, T0);
    let json = serde_json::to_string(&p).unwrap();
    assert!(json.contains("\"queue\""));
    assert!(json.contains("queuedOffline"));
    assert_eq!(serde_json::from_str::<Proposal>(&json).unwrap(), p);
    let mut offered = p.clone();
    offered.offer_reconfirm().unwrap();
    let json = serde_json::to_string(&offered).unwrap();
    assert_eq!(serde_json::from_str::<Proposal>(&json).unwrap(), offered);
    let plain = remote(1, "x");
    let json = serde_json::to_string(&plain).unwrap();
    assert!(!json.contains("queue"));
    assert_eq!(serde_json::from_str::<Proposal>(&json).unwrap().queue, None);
}
