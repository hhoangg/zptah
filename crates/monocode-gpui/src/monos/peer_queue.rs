//! The offline queue of the primary (phase 3 of the multi-desktop Chief): a Send clicked while an
//! executor is offline, on a link the owner switched to queue, keeps the command on its card
//! (`QueuedOffline`). Nothing is written to any link while it waits. When the executor is back, a
//! fresh roster and every check below let the card ask for a **second click**; only that click
//! (`chief_reconfirm`) hands the command to the link, with a new `createdAt`. An expired command,
//! a revoked or re-paired link, a changed Mono and a card that is not what was drawn all end or
//! refuse it. The decisions are the core's (`mono::peer_queue`); this file reads the link and the
//! clock and applies them. No model-callable action, web path or mobile method reaches it.
use super::{Monos, chief_commands::Routing, chief_ui::remote_names, peer_overview::machine_label};
use gpui::Context;
use monocode_core::mobile::{
    audit::PeerEvent,
    peer_link::{LinkState, client::SendOutcome},
    peer_wire::{CommandSend, Refusal},
    policy::Permission,
};
use monocode_core::mono::{
    chief::{Proposal, ProposalState, Route, Surface},
    peer_queue::{self, RECONFIRM_MIN_VISIBLE_MS, reason},
};

/// The card as last handed to the transcript: its digest and when it first showed that content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShownCard {
    pub(crate) digest: String,
    pub(crate) at: u64,
}

/// What the link says about one queued command right now.
#[derive(Debug, PartialEq, Eq)]
enum Check {
    /// The command can never be sent: it ends with this reason.
    Drop(&'static str),
    /// The executor is not up, or its roster is not fresh yet: keep waiting.
    Wait,
    /// Connected, fresh roster, every check passed: the card may ask for the second click.
    Ready,
}

fn time_label(at: u64) -> String {
    chrono::DateTime::from_timestamp_millis(at as i64)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%b %-d, %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

impl Monos {
    // ---- Send while the executor is offline ----

    /// Queues `proposal` (an open remote one, its executor not connected) when the link allows
    /// it. `Ok(true)`: queued and stored, nothing was written. `Ok(false)`: not eligible, the
    /// caller refuses `offline` as before. `Err`: eligible but the queue is full.
    pub(super) fn peer_queue_offline(
        &mut self,
        proposal: &mut Proposal,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        let Some(desktop) = proposal.route.remote_desktop().map(str::to_owned) else {
            return Ok(false);
        };
        if !self.chief_enabled() {
            return Ok(false);
        }
        let Some(link) = self.peer.hub.links.get(&desktop) else {
            return Ok(false);
        };
        let (peer_id, key) = (link.peer_id.clone(), link.executor_key.clone());
        let usable = link.queue_offline
            && !link.revoked
            && !link.key_blocked
            && link.snapshot.is_some()
            && matches!(
                self.peer.hub.state_of(&desktop).0,
                LinkState::Offline | LinkState::Connecting
            );
        let (Some(peer_id), Some(key), true) = (peer_id, key, usable) else {
            return Ok(false);
        };
        // The last roster must still show the same Mono as an owner that takes commands.
        let (Some(session), Route::ViaMono { mono_id, .. }) =
            (proposal.session_id, proposal.route.clone())
        else {
            return Ok(false);
        };
        match self.chief_routing_remote(&desktop, session, Some(&mono_id)) {
            Ok(Routing::Route(route)) if route == proposal.route => {}
            _ => return Ok(false),
        }
        let takes = self
            .peer
            .hub
            .links
            .get(&desktop)
            .and_then(|l| l.snapshot.as_ref())
            .and_then(|s| s.mono(&mono_id))
            .is_some_and(|m| m.can_command);
        if !takes {
            return Ok(false);
        }
        if peer_queue::can_queue(self.chief_proposals(), &desktop).is_err() {
            return Err(
                "The queue for commands to offline desktops is full. Cancel one or wait until it is sent or expires"
                    .into(),
            );
        }
        let now = self.peer_now();
        proposal.surface = Surface::Desktop;
        proposal.queue_offline(now, &peer_id, &key)?;
        let id = proposal.id.clone();
        self.chief_store(proposal.clone(), cx);
        self.peer_audit_command(&desktop, &id, PeerEvent::CommandQueued, None);
        Ok(true)
    }

    // ---- Keeping the queue honest ----

    /// Runs on every tick and after every link event: expiry, then the link, then the offer of
    /// the second click. Re-entrant calls (a roster request that answers at once) do nothing.
    pub(super) fn peer_queue_tick(&mut self, now: u64, cx: &mut Context<Self>) {
        if self.peer.queue_busy {
            return;
        }
        if !self.chief_enabled() {
            // The Chief is off: nothing is offered, and an offer made before is withdrawn.
            let offered: Vec<String> = self
                .chief_proposals()
                .iter()
                .filter(|p| p.state == ProposalState::AwaitingReconfirm)
                .map(|p| p.id.clone())
                .collect();
            for id in offered {
                self.peer.queue_shown.remove(&id);
                let _ = self.chief_commit(&id, |p| p.withdraw_reconfirm(), cx);
            }
            return;
        }
        let queued: Vec<String> = self
            .chief_proposals()
            .iter()
            .filter(|p| p.is_queued())
            .map(|p| p.id.clone())
            .collect();
        if queued.is_empty() {
            self.peer.queue_shown.clear();
            return;
        }
        // A clock that went back past what this tick already saw would stretch every deadline:
        // everything queued is dropped, fail closed.
        let rolled_back =
            now.saturating_add(peer_queue::QUEUE_SKEW_TOLERANCE_MS) < self.peer.queue_high;
        // After a rollback the new time is the reference, so later commands are not dropped too.
        self.peer.queue_high = if rolled_back {
            now
        } else {
            self.peer.queue_high.max(now)
        };
        self.peer.queue_busy = true;
        for id in queued {
            if rolled_back {
                self.peer_queue_drop(&id, reason::CLOCK, cx);
                continue;
            }
            let Some(proposal) = self.find_proposal(&id).cloned() else {
                continue;
            };
            if !proposal.is_queued() {
                continue;
            }
            if let Some(why) = proposal.queue_due(now) {
                self.peer_queue_drop(&id, why, cx);
                continue;
            }
            match self.peer_queue_check(&proposal, now, cx) {
                Check::Drop(why) => self.peer_queue_drop(&id, why, cx),
                Check::Wait => {
                    if proposal.state == ProposalState::AwaitingReconfirm {
                        self.peer.queue_shown.remove(&id);
                        let _ = self.chief_commit(&id, |p| p.withdraw_reconfirm(), cx);
                    }
                }
                Check::Ready => {
                    if proposal.state == ProposalState::QueuedOffline {
                        self.peer.queue_shown.remove(&id);
                        let _ = self.chief_commit(&id, |p| p.offer_reconfirm(), cx);
                    }
                }
            }
        }
        self.peer.queue_busy = false;
    }

    /// The link and the roster against one queued command. Asks for a new roster when the one
    /// held is older than the connection.
    fn peer_queue_check(&mut self, proposal: &Proposal, now: u64, cx: &mut Context<Self>) -> Check {
        let (Some(desktop), Some(info), Some(session), Route::ViaMono { mono_id, .. }) = (
            proposal.route.remote_desktop().map(str::to_owned),
            proposal.queue.clone(),
            proposal.session_id,
            proposal.route.clone(),
        ) else {
            return Check::Drop(reason::INVALID);
        };
        let Some(link) = self.peer.hub.links.get(&desktop) else {
            // Unlinked, or removed by the server's list.
            return Check::Drop(reason::REVOKED);
        };
        if link.revoked || self.peer.hub.state_of(&desktop).0 == LinkState::Revoked {
            return Check::Drop(reason::REVOKED);
        }
        if !link.queue_offline || !link.enabled {
            return Check::Drop(reason::CHANGED);
        }
        if link.key_blocked
            || link.peer_id.as_deref() != Some(info.peer_id.as_str())
            || link.executor_key.as_deref() != Some(info.executor_key.as_str())
        {
            return Check::Drop(reason::RELINKED);
        }
        if !self.peer.hub.is_connected(&desktop) {
            // A link the server reset to pending after it was confirmed is no longer the link
            // the command was queued for.
            if self.peer.hub.state_of(&desktop).0 == LinkState::Pending {
                return Check::Drop(reason::RELINKED);
            }
            return Check::Wait;
        }
        if self.peer.hub.permission_of(&desktop) != Some(Permission::Control) {
            return Check::Drop(reason::READ_ONLY);
        }
        if !self.peer.hub.roster_is_fresh(&desktop) {
            if !self.peer.hub.roster_pending(&desktop) {
                let events = self.peer.hub.refresh_roster(&desktop, now);
                self.peer_apply_events(events, cx);
            }
            return Check::Wait;
        }
        match self.chief_routing_remote(&desktop, session, Some(&mono_id)) {
            Ok(Routing::Route(route)) if route == proposal.route => {}
            _ => return Check::Drop(reason::CHANGED),
        }
        let takes = self
            .peer
            .hub
            .links
            .get(&desktop)
            .and_then(|l| l.snapshot.as_ref())
            .and_then(|s| s.mono(&mono_id))
            .is_some_and(|m| m.can_command);
        if !takes {
            return Check::Drop(reason::CHANGED);
        }
        if !peer_queue::is_next_for_session(self.chief_proposals(), &proposal.id) {
            return Check::Wait;
        }
        Check::Ready
    }

    /// A queued command ends without being sent.
    fn peer_queue_drop(&mut self, id: &str, why: &'static str, cx: &mut Context<Self>) {
        let desktop = self
            .find_proposal(id)
            .and_then(|p| p.route.remote_desktop().map(str::to_owned));
        if self.chief_commit(id, |p| p.drop_queued(why), cx).is_ok()
            && let Some(desktop) = desktop
        {
            let refusal = match why {
                reason::EXPIRED => Some(Refusal::Expired),
                reason::CLOCK => Some(Refusal::Clock),
                reason::REVOKED => Some(Refusal::Revoked),
                reason::CHANGED => Some(Refusal::Changed),
                reason::READ_ONLY => Some(Refusal::ReadOnly),
                reason::RELINKED => Some(Refusal::Relinked),
                _ => Some(Refusal::Invalid),
            };
            self.peer_audit_command(&desktop, id, PeerEvent::QueueDropped, refusal);
        }
        self.peer.queue_shown.remove(id);
    }

    // ---- The second click ----

    /// The owner's second click on a queued command whose executor is back. Everything is checked
    /// again, and the card must be the one that was drawn (same digest, shown long enough).
    /// Nothing is written unless all of it holds; then the command goes out with `createdAt` set
    /// now, and the executor re-checks it as any command.
    pub(crate) fn chief_reconfirm(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.chief_enabled() {
            return Err("The Chief is turned off".into());
        }
        let now = self.peer_now();
        let proposal = self
            .chief_proposals()
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .ok_or("Unknown proposal")?;
        if proposal.state != ProposalState::AwaitingReconfirm {
            return Err("This command is not waiting for a second confirmation".into());
        }
        if now.saturating_add(peer_queue::QUEUE_SKEW_TOLERANCE_MS) < self.peer.queue_high {
            self.peer_queue_drop(id, reason::CLOCK, cx);
            return Err("The clock moved back. The queued command was dropped and not sent".into());
        }
        self.peer.queue_high = self.peer.queue_high.max(now);
        if let Some(why) = proposal.queue_due(now) {
            self.peer_queue_drop(id, why, cx);
            return Err(format!(
                "This queued command is no longer valid ({why}). It was not sent"
            ));
        }
        match self.peer_queue_check(&proposal, now, cx) {
            Check::Drop(why) => {
                self.peer_queue_drop(id, why, cx);
                return Err(format!(
                    "This queued command was dropped ({why}). It was not sent"
                ));
            }
            Check::Wait => {
                self.peer.queue_shown.remove(id);
                let _ = self.chief_commit(id, |p| p.withdraw_reconfirm(), cx);
                return Err(
                    "The desktop is not ready. It stays queued and you are asked again".into(),
                );
            }
            Check::Ready => {}
        }
        let drawn = "The card changed since it was shown. Check it again";
        let shown = self.peer.queue_shown.get(id).cloned().ok_or(drawn)?;
        if shown.digest != self.peer_queue_digest(&proposal)
            || now.saturating_sub(shown.at) < RECONFIRM_MIN_VISIBLE_MS
        {
            self.chief_sync_cards(cx);
            return Err(drawn.into());
        }
        let desktop = proposal
            .route
            .remote_desktop()
            .map(str::to_owned)
            .ok_or("This proposal has no desktop")?;
        let (Some(session), Route::ViaMono { mono_id, .. }) =
            (proposal.session_id, proposal.route.clone())
        else {
            return Err("This proposal has no session".into());
        };
        let mut next = proposal.clone();
        next.reconfirm(now)?;
        let send = CommandSend {
            proposal_id: next.id.clone(),
            mono_id,
            session_id: session,
            instruction: next.instruction.clone(),
            created_at: now,
        };
        // Stored (and saved) before the write, so a quit right after it can never offer the same
        // command again: it loads as `Unknown` and `peer.command.status` decides.
        self.chief_store(next, cx);
        self.peer.queue_shown.remove(id);
        match self.peer.hub.send_command(&desktop, &send, now) {
            Ok(events) => {
                self.peer_audit_command(&desktop, id, PeerEvent::CommandReconfirmed, None);
                self.peer_apply_events(events, cx);
                Ok(())
            }
            Err(SendOutcome::Refused(why)) if why != Refusal::Offline.as_str() => {
                // Nothing was written; a request that cannot be sent never will be.
                self.chief_store(proposal.clone(), cx);
                self.peer_queue_drop(id, reason::INVALID, cx);
                Err(format!(
                    "The command was not accepted by the link ({why}). It was not sent"
                ))
            }
            Err(_) => {
                // Nothing was written: the command goes back to waiting, unconfirmed.
                self.chief_store(proposal.clone(), cx);
                let _ = self.chief_commit(id, |p| p.withdraw_reconfirm(), cx);
                Err(
                    "The desktop went offline again. The command stays queued and nothing was sent"
                        .into(),
                )
            }
        }
    }

    // ---- What the card shows ----

    /// The digest of the card of `proposal` as it would be drawn now.
    pub(super) fn peer_queue_digest(&self, proposal: &Proposal) -> String {
        let (machine, mono) = remote_names(proposal, &self.peer.hub)
            .unwrap_or_else(|| (machine_label(""), "its Mono".into()));
        peer_queue::digest(proposal, &machine, &mono)
    }

    /// The notes of a queued card and whether the second button shows. Remembers the digest and
    /// the time the card first showed it, which the click is checked against.
    pub(super) fn peer_queue_card(
        &mut self,
        proposal: &Proposal,
        now: u64,
        visible: bool,
    ) -> (Vec<String>, bool) {
        if !proposal.is_queued() || !visible {
            // Not drawn anywhere: nothing counts as shown.
            if proposal.is_queued() {
                self.peer.queue_shown.remove(&proposal.id);
                return (
                    Vec::new(),
                    proposal.state == ProposalState::AwaitingReconfirm,
                );
            }
            self.peer.queue_shown.remove(&proposal.id);
            return (Vec::new(), false);
        }
        let machine = remote_names(proposal, &self.peer.hub)
            .map_or_else(|| "the other desktop".to_owned(), |(machine, _)| machine);
        let (queued, expires) = proposal
            .queue
            .as_ref()
            .map_or((0, 0), |q| (q.queued_at, q.deadline()));
        let mut notes = vec![format!(
            "Queued at {}. Not sent. It expires at {}.",
            time_label(queued),
            time_label(expires)
        )];
        let reconfirm = proposal.state == ProposalState::AwaitingReconfirm;
        if reconfirm {
            let digest = self.peer_queue_digest(proposal);
            let keep = self
                .peer
                .queue_shown
                .get(&proposal.id)
                .is_some_and(|s| s.digest == digest);
            if !keep {
                self.peer
                    .queue_shown
                    .insert(proposal.id.clone(), ShownCard { digest, at: now });
            }
            notes.push(format!(
                "{machine} is back. This command has not been sent. Check it, then confirm again to send it now."
            ));
        } else {
            self.peer.queue_shown.remove(&proposal.id);
            if !peer_queue::is_next_for_session(self.chief_proposals(), &proposal.id) {
                notes.push("It waits for an earlier command to this session.".into());
            } else {
                notes.push(format!(
                    "When {machine} is back you are asked to confirm again before anything is sent."
                ));
            }
        }
        (notes, reconfirm)
    }

    /// The owner switches the queue of one link on or off. Off drops what is queued (the next
    /// tick, with the reason `changed`).
    pub(crate) fn peer_set_queue_offline(
        &mut self,
        desktop: &str,
        on: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(link) = self.peer.hub.links.get_mut(desktop) else {
            return;
        };
        if link.queue_offline == on {
            return;
        }
        link.queue_offline = on;
        let now = self.peer_now();
        self.peer_save();
        self.peer_queue_tick(now, cx);
        cx.notify();
    }
}
