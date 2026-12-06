//! The offline queue of the primary (phase 3): a Send while the executor is offline keeps the
//! command on its card, nothing is written until the owner clicks a second time after the
//! executor returned, and every change of the world ends or refuses the command. The links are
//! scripts and the clock is a number the test sets, so nothing here waits.
use super::chief_command_tests::{confirm, proposal};
use super::peer_primary_tests::{
    Fleet, T0, answer, bring_up, bring_up_again, card_of, chief_call, down, poll, propose_remote,
    proposed, ready, roster_mono, sent, set_clock, state_of, up,
};
use gpui::TestAppContext;
use monocode_core::mobile::{
    peer_link::client::CallResult, peer_wire::RosterResult, policy::Permission,
};
use monocode_core::mono::{
    chief::{ProposalState, Surface},
    peer_queue::{QUEUE_TTL_MS, RECONFIRM_MIN_VISIBLE_MS},
};
use serde_json::{Value, json};

const SEND: &str = "peer.command.send";

fn queue_on(f: &Fleet, cx: &mut TestAppContext) {
    f.w.manager
        .update(cx, |m, cx| m.peer_set_queue_offline("exec-1", true, cx));
}

fn sends(f: &Fleet) -> usize {
    sent(&f.exec[0], SEND).len()
}

/// A proposal for `session` confirmed while the executor is offline.
fn queued(f: &Fleet, session: i64, cx: &mut TestAppContext) -> String {
    let id = proposed(f, session, cx);
    down(&f.exec[0]);
    poll(f, cx);
    confirm(&f.w, &id, cx).unwrap();
    id
}

/// The executor comes back and answers its roster with `monos`.
fn back(f: &Fleet, permission: Permission, monos: Vec<RosterMono>, cx: &mut TestAppContext) {
    bring_up(f, 0, permission, monos, cx);
}

fn mono(sessions: &[i64]) -> Vec<RosterMono> {
    vec![roster_mono(true, sessions)]
}

fn click(f: &Fleet, id: &str, cx: &mut TestAppContext) -> Result<(), String> {
    f.w.manager.update(cx, |m, cx| m.chief_reconfirm(id, cx))
}

/// Draws the card at `at`, then lets the minimum visible time pass.
fn shown_then_ready(f: &Fleet, id: &str, at: u64, cx: &mut TestAppContext) {
    set_clock(f, at, cx);
    let _ = card_of(f, id, cx);
    set_clock(f, at + RECONFIRM_MIN_VISIBLE_MS, cx);
}

fn state(f: &Fleet, id: &str, cx: &mut TestAppContext) -> ProposalState {
    state_of(f, id, cx)
}

use monocode_core::mobile::peer_wire::RosterMono;

#[gpui::test]
fn with_the_switch_off_an_offline_send_is_refused_and_nothing_is_queued(cx: &mut TestAppContext) {
    let f = ready(cx);
    let id = queued(&f, 12, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::Refused("offline".into()));
    assert!(proposal(&f.w, &id, cx).queue.is_none());
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn an_offline_send_with_the_switch_on_queues_without_confirming_or_writing(
    cx: &mut TestAppContext,
) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    let p = proposal(&f.w, &id, cx);
    assert_eq!(p.state, ProposalState::QueuedOffline);
    assert_eq!(p.confirmed_at, None);
    let info = p.queue.unwrap();
    assert_eq!((info.queued_at, info.expires_at), (T0, T0 + QUEUE_TTL_MS));
    assert_eq!(sends(&f), 0);
    let card = card_of(&f, &id, cx);
    assert!(card.queued && !card.reconfirm && !card.open);
    assert!(card.state.starts_with("Queued, not sent"), "{}", card.state);
}

#[gpui::test]
fn the_executor_returning_offers_the_card_only_after_a_fresh_roster_and_writes_nothing(
    cx: &mut TestAppContext,
) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    // Connected, roster not answered yet: still waiting.
    up(&f.exec[0], Permission::Control);
    poll(&f, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::QueuedOffline);
    answer(
        &f.exec[0],
        "peer.roster",
        CallResult::Ok(
            serde_json::to_value(RosterResult {
                monos: mono(&[12]),
                ..Default::default()
            })
            .unwrap(),
        ),
    );
    poll(&f, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::AwaitingReconfirm);
    assert_eq!(sends(&f), 0);
    let card = card_of(&f, &id, cx);
    assert!(card.queued && card.reconfirm);
}

#[gpui::test]
fn the_second_click_writes_once_with_the_time_of_the_click(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    back(&f, Permission::Control, mono(&[12]), cx);
    // The card was drawn when the offer was made, at T0.
    let shown = T0;
    let _ = card_of(&f, &id, cx);
    // Too early: the card was just drawn.
    assert!(click(&f, &id, cx).is_err());
    assert_eq!(sends(&f), 0);
    assert_eq!(state(&f, &id, cx), ProposalState::AwaitingReconfirm);
    set_clock(&f, shown + RECONFIRM_MIN_VISIBLE_MS, cx);
    click(&f, &id, cx).unwrap();
    let p = proposal(&f.w, &id, cx);
    assert_eq!(p.state, ProposalState::QueuedAtPeer);
    assert_eq!(p.confirmed_at, Some(shown + RECONFIRM_MIN_VISIBLE_MS));
    let calls = sent(&f.exec[0], SEND);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0]["createdAt"],
        json!(shown + RECONFIRM_MIN_VISIBLE_MS)
    );
    assert_eq!(calls[0]["proposalId"], json!(id));
    // A second click, or a first-click Send, sends nothing more.
    assert!(click(&f, &id, cx).is_err());
    assert!(confirm(&f.w, &id, cx).is_err());
    assert_eq!(sends(&f), 1);
}

#[gpui::test]
fn a_card_that_changed_since_it_was_drawn_is_refused(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    back(&f, Permission::Control, mono(&[12]), cx);
    shown_then_ready(&f, &id, T0 + 10_000, cx);
    f.w.manager.update(cx, |m, _| {
        m.proposal_mut(&id).unwrap().instruction = "Something else entirely".into();
    });
    let error = click(&f, &id, cx).unwrap_err();
    assert!(error.contains("card changed"), "{error}");
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn a_click_on_a_card_never_drawn_is_refused(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    back(&f, Permission::Control, mono(&[12]), cx);
    f.w.manager.update(cx, |m, _| m.peer.queue_shown.clear());
    set_clock(&f, T0 + 60_000, cx);
    assert!(click(&f, &id, cx).is_err());
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn an_expired_command_is_dropped_and_never_sent(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    set_clock(&f, T0 + QUEUE_TTL_MS - 1, cx);
    poll(&f, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::QueuedOffline);
    set_clock(&f, T0 + QUEUE_TTL_MS, cx);
    poll(&f, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::Refused("expired".into()));
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn a_command_that_expires_between_the_offer_and_the_click_is_not_sent(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    back(&f, Permission::Control, mono(&[12]), cx);
    shown_then_ready(&f, &id, T0 + 10_000, cx);
    set_clock(&f, T0 + QUEUE_TTL_MS, cx);
    assert!(click(&f, &id, cx).is_err());
    assert_eq!(state(&f, &id, cx), ProposalState::Refused("expired".into()));
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn a_clock_that_went_back_drops_the_queue(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    set_clock(&f, T0 + 50 * 60_000, cx);
    poll(&f, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::QueuedOffline);
    set_clock(&f, T0 + 5 * 60_000, cx);
    poll(&f, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::Refused("clock".into()));
}

#[gpui::test]
fn a_revoked_link_drops_what_is_queued(cx: &mut TestAppContext) {
    dropped(
        cx,
        |f, cx| {
            f.w.manager.update(cx, |m, _| {
                m.peer.hub.links.get_mut("exec-1").unwrap().revoked = true;
            });
            poll(f, cx);
        },
        "revoked",
    );
}

#[gpui::test]
fn unlinking_drops_what_is_queued(cx: &mut TestAppContext) {
    dropped(
        cx,
        |f, cx| {
            f.w.manager.update(cx, |m, cx| m.peer_unlink("exec-1", cx));
            cx.run_until_parked();
        },
        "revoked",
    );
}

#[gpui::test]
fn switching_the_queue_off_drops_what_is_queued(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    f.w.manager
        .update(cx, |m, cx| m.peer_set_queue_offline("exec-1", false, cx));
    assert_eq!(state(&f, &id, cx), ProposalState::Refused("changed".into()));
}

/// Queues a command, runs `act`, and expects it dropped with `reason` and nothing written.
fn dropped(cx: &mut TestAppContext, act: impl FnOnce(&Fleet, &mut TestAppContext), reason: &str) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    act(&f, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::Refused(reason.into()));
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn a_mono_that_no_longer_owns_the_session_drops_the_command(cx: &mut TestAppContext) {
    dropped(
        cx,
        |f, cx| back(f, Permission::Control, mono(&[13]), cx),
        "changed",
    );
}

#[gpui::test]
fn a_mono_that_no_longer_takes_commands_drops_the_command(cx: &mut TestAppContext) {
    dropped(
        cx,
        |f, cx| back(f, Permission::Control, vec![roster_mono(false, &[12])], cx),
        "changed",
    );
}

#[gpui::test]
fn a_permission_that_fell_to_read_drops_the_command(cx: &mut TestAppContext) {
    dropped(
        cx,
        |f, cx| back(f, Permission::Read, mono(&[12]), cx),
        "readOnly",
    );
}

#[gpui::test]
fn a_new_pairing_drops_the_command(cx: &mut TestAppContext) {
    dropped(
        cx,
        |f, cx| {
            f.w.manager.update(cx, |m, _| {
                m.peer.hub.links.get_mut("exec-1").unwrap().peer_id = Some("peer-new".into());
            });
            poll(f, cx);
        },
        "relinked",
    );
}

#[gpui::test]
fn a_changed_executor_key_drops_the_command(cx: &mut TestAppContext) {
    dropped(
        cx,
        |f, cx| {
            f.w.manager.update(cx, |m, _| {
                m.peer.hub.links.get_mut("exec-1").unwrap().executor_key = Some("other".into());
            });
            poll(f, cx);
        },
        "relinked",
    );
}

#[gpui::test]
fn going_offline_again_before_the_click_returns_the_card_to_the_queue(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    back(&f, Permission::Control, mono(&[12]), cx);
    assert_eq!(state(&f, &id, cx), ProposalState::AwaitingReconfirm);
    down(&f.exec[0]);
    poll(&f, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::QueuedOffline);
    assert!(click(&f, &id, cx).is_err());
    assert_eq!(sends(&f), 0);
    // Back again: a new roster, a new offer.
    back(&f, Permission::Control, mono(&[12]), cx);
    assert_eq!(state(&f, &id, cx), ProposalState::AwaitingReconfirm);
}

#[gpui::test]
fn a_second_command_to_a_queued_session_cannot_jump_ahead(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let first = proposed(&f, 12, cx);
    let second = proposed(&f, 12, cx);
    down(&f.exec[0]);
    poll(&f, cx);
    confirm(&f.w, &first, cx).unwrap();
    // The second cannot be queued behind it, and cannot be proposed anew either.
    let error = confirm(&f.w, &second, cx).unwrap_err();
    assert!(error.contains("earlier command"), "{error}");
    assert_eq!(state(&f, &second, cx), ProposalState::AwaitingOwner);
    back(&f, Permission::Control, mono(&[12]), cx);
    // Online, a direct Send of the second still waits for the earlier queued one.
    let error = confirm(&f.w, &second, cx).unwrap_err();
    assert!(error.contains("earlier command"), "{error}");
    let error = propose_remote(&f, "exec-1", 12, cx).unwrap_err();
    assert!(error.contains("already queued"), "{error}");
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn queued_commands_to_different_sessions_are_each_offered_and_none_is_sent(
    cx: &mut TestAppContext,
) {
    let f = ready(cx);
    queue_on(&f, cx);
    let first_id = proposed(&f, 12, cx);
    let other = proposed(&f, 13, cx);
    down(&f.exec[0]);
    poll(&f, cx);
    confirm(&f.w, &first_id, cx).unwrap();
    let first = first_id;
    confirm(&f.w, &other, cx).unwrap();
    assert_eq!(state(&f, &other, cx), ProposalState::QueuedOffline);
    back(&f, Permission::Control, mono(&[12, 13]), cx);
    assert_eq!(state(&f, &first, cx), ProposalState::AwaitingReconfirm);
    assert_eq!(state(&f, &other, cx), ProposalState::AwaitingReconfirm);
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn the_queue_is_capped_per_executor(cx: &mut TestAppContext) {
    let f = ready(cx);
    bring_up_again(&f, mono(&[1, 2, 3, 4]), cx);
    queue_on(&f, cx);
    let ids: Vec<String> = (1..=4).map(|s| proposed(&f, s, cx)).collect();
    down(&f.exec[0]);
    poll(&f, cx);
    for id in &ids[..3] {
        confirm(&f.w, id, cx).unwrap();
        assert_eq!(state(&f, id, cx), ProposalState::QueuedOffline);
    }
    let error = confirm(&f.w, &ids[3], cx).unwrap_err();
    assert!(error.contains("queue"), "{error}");
    assert_eq!(state(&f, &ids[3], cx), ProposalState::AwaitingOwner);
}

#[gpui::test]
fn cancel_works_from_both_queued_states(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let a = proposed(&f, 12, cx);
    let b = proposed(&f, 13, cx);
    down(&f.exec[0]);
    poll(&f, cx);
    confirm(&f.w, &a, cx).unwrap();
    f.w.manager
        .update(cx, |m, cx| m.chief_cancel(&a, cx))
        .unwrap();
    assert_eq!(state(&f, &a, cx), ProposalState::Cancelled);
    confirm(&f.w, &b, cx).unwrap();
    back(&f, Permission::Control, mono(&[12, 13]), cx);
    assert_eq!(state(&f, &b, cx), ProposalState::AwaitingReconfirm);
    f.w.manager
        .update(cx, |m, cx| m.chief_cancel(&b, cx))
        .unwrap();
    assert_eq!(state(&f, &b, cx), ProposalState::Cancelled);
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn no_other_path_can_send_a_queued_command(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    // The web surface, a first-click Send, and a model-callable action all refuse.
    let web =
        f.w.manager
            .update(cx, |m, cx| m.chief_confirm(&id, Surface::Web, None, cx));
    assert!(web.is_err());
    assert!(confirm(&f.w, &id, cx).is_err());
    for action in ["chief.reconfirm", "chief.queue", "peer.command.send"] {
        let result: Result<Value, String> = chief_call(&f, action, json!({"proposalId": id}), cx);
        assert!(result.is_err(), "{action}");
    }
    // Back online without the second click: still nothing written.
    back(&f, Permission::Control, mono(&[12]), cx);
    poll(&f, cx);
    set_clock(&f, T0 + 5 * 60_000, cx);
    poll(&f, cx);
    assert_eq!(state(&f, &id, cx), ProposalState::AwaitingReconfirm);
    assert_eq!(sends(&f), 0);
    assert!(
        f.w.manager
            .update(cx, |m, cx| m.chief_confirm(&id, Surface::Desktop, None, cx))
            .is_err()
    );
    assert_eq!(sends(&f), 0);
}

#[gpui::test]
fn an_offer_kept_from_before_a_restart_loads_as_waiting(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    back(&f, Permission::Control, mono(&[12]), cx);
    assert_eq!(state(&f, &id, cx), ProposalState::AwaitingReconfirm);
    f.w.manager.update(cx, |m, cx| m.chief_fix_interrupted(cx));
    assert_eq!(state(&f, &id, cx), ProposalState::QueuedOffline);
}

#[test]
fn no_wire_or_mobile_method_can_queue_or_reconfirm() {
    use monocode_core::mobile::policy::{METHODS, PEER_METHODS};
    for entry in METHODS.iter().chain(PEER_METHODS) {
        let name = format!("{entry:?}").to_lowercase();
        assert!(
            !name.contains("reconfirm") && !name.contains("queue"),
            "{name}"
        );
    }
}

#[gpui::test]
fn a_revoked_link_or_a_missing_roster_does_not_queue(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = proposed(&f, 12, cx);
    down(&f.exec[0]);
    poll(&f, cx);
    f.w.manager.update(cx, |m, _| {
        m.peer.hub.links.get_mut("exec-1").unwrap().snapshot = None;
    });
    confirm(&f.w, &id, cx).unwrap();
    assert_eq!(state(&f, &id, cx), ProposalState::Refused("offline".into()));
    assert!(proposal(&f.w, &id, cx).queue.is_none());
}

#[gpui::test]
fn a_withdrawn_offer_forgets_when_the_card_was_shown(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let id = queued(&f, 12, cx);
    back(&f, Permission::Control, mono(&[12]), cx);
    assert!(
        f.w.manager
            .update(cx, |m, _| m.peer.queue_shown.contains_key(&id))
    );
    down(&f.exec[0]);
    poll(&f, cx);
    assert!(
        !f.w.manager
            .update(cx, |m, _| m.peer.queue_shown.contains_key(&id))
    );
}

#[gpui::test]
fn a_clock_rollback_does_not_drop_commands_queued_afterwards(cx: &mut TestAppContext) {
    let f = ready(cx);
    queue_on(&f, cx);
    let first = queued(&f, 12, cx);
    set_clock(&f, T0 + 50 * 60_000, cx);
    poll(&f, cx);
    set_clock(&f, T0 + 5 * 60_000, cx);
    poll(&f, cx);
    assert_eq!(
        state(&f, &first, cx),
        ProposalState::Refused("clock".into())
    );
    // Commands queued after the rollback are kept, also across a small further step back.
    back(&f, Permission::Control, mono(&[12, 13]), cx);
    let second = proposed(&f, 13, cx);
    down(&f.exec[0]);
    poll(&f, cx);
    confirm(&f.w, &second, cx).unwrap();
    set_clock(&f, T0 + 5 * 60_000 - 30_000, cx);
    poll(&f, cx);
    assert_eq!(state(&f, &second, cx), ProposalState::QueuedOffline);
}
