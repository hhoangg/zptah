//! The offline queue of the primary desktop (phase 3 of the multi-desktop Chief). A command to a
//! Mono of another desktop whose Send was clicked while that desktop was offline is kept on its
//! card as `QueuedOffline`. Nothing is written to any link and nothing exists on the executor
//! while it waits. When the executor is back the card becomes `AwaitingReconfirm`, and only a
//! second, fresh click (`reconfirm`) hands the command to the link. A queued command is a
//! time-delayed click, so it expires, it is checked again before it is offered and before it is
//! sent, and it never runs without that second click.
//!
//! Everything here is pure data and checks over [`Proposal`]; the app layer reads the link and the
//! clock and applies the changes. It is not `peers.rs` (Mono-to-Mono messaging) and imports
//! nothing from it.
use super::chief::{Proposal, ProposalState};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// How long a queued command may wait, from the time it was queued (60 minutes).
pub const QUEUE_TTL_MS: u64 = 60 * 60_000;
/// At most this many queued commands for one executor.
pub const QUEUE_MAX_PER_EXECUTOR: usize = 3;
/// At most this many queued commands on this primary.
pub const QUEUE_MAX_TOTAL: usize = 5;
/// How far the clock may be behind the time a command was queued before the command is dropped.
pub const QUEUE_SKEW_TOLERANCE_MS: u64 = 60_000;
/// The least time a card must have been shown before its second click counts.
pub const RECONFIRM_MIN_VISIBLE_MS: u64 = 1_000;

/// Why a queued command ended without being sent. These are the `Refused` reasons it carries.
pub mod reason {
    pub const EXPIRED: &str = "expired";
    pub const CLOCK: &str = "clock";
    pub const REVOKED: &str = "revoked";
    pub const CHANGED: &str = "changed";
    pub const READ_ONLY: &str = "readOnly";
    pub const RELINKED: &str = "relinked";
    pub const QUEUE_FULL: &str = "queueFull";
    pub const INVALID: &str = "invalid";
}

/// What the primary knew when the command was queued. Times are unix milliseconds on the
/// primary's own clock; the executor's clock is never involved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueInfo {
    pub queued_at: u64,
    pub expires_at: u64,
    /// The `desktop_peers` row the link used. A different one later is a new pairing.
    pub peer_id: String,
    /// The executor's pinned key (base64url) at that time.
    pub executor_key: String,
}

impl QueueInfo {
    /// The time after which the command is expired. Never later than [`QUEUE_TTL_MS`] after it
    /// was queued, whatever a stored record says.
    pub fn deadline(&self) -> u64 {
        self.expires_at
            .min(self.queued_at.saturating_add(QUEUE_TTL_MS))
    }
}

impl Proposal {
    /// Waiting in the offline queue: not yet offered, or offered and waiting for the second click.
    pub fn is_queued(&self) -> bool {
        matches!(
            self.state,
            ProposalState::QueuedOffline | ProposalState::AwaitingReconfirm
        )
    }

    /// The owner's Send while the executor is offline, for a link that queues. Not a
    /// confirmation: `confirmed_at` stays empty and nothing is sent.
    pub fn queue_offline(
        &mut self,
        now: u64,
        peer_id: &str,
        executor_key: &str,
    ) -> Result<(), String> {
        if !self.is_open() || self.route.remote_desktop().is_none() {
            return Err(format!(
                "A proposal that is {:?} cannot be queued",
                self.state
            ));
        }
        if peer_id.is_empty() || executor_key.is_empty() {
            return Err("The link is not confirmed, so the command cannot be queued".into());
        }
        self.queue = Some(QueueInfo {
            queued_at: now,
            expires_at: now.saturating_add(QUEUE_TTL_MS),
            peer_id: peer_id.to_owned(),
            executor_key: executor_key.to_owned(),
        });
        self.state = ProposalState::QueuedOffline;
        Ok(())
    }

    /// Why a queued command may no longer be offered or sent, by the clock alone: `expired`, or
    /// `clock` when the clock is behind the time it was queued by more than the tolerance. A
    /// queued state without a record is `invalid`. `None` for a command that is not queued.
    pub fn queue_due(&self, now: u64) -> Option<&'static str> {
        if !self.is_queued() {
            return None;
        }
        let Some(info) = &self.queue else {
            return Some(reason::INVALID);
        };
        if now.saturating_add(QUEUE_SKEW_TOLERANCE_MS) < info.queued_at {
            return Some(reason::CLOCK);
        }
        (now >= info.deadline()).then_some(reason::EXPIRED)
    }

    /// The executor is back and every check passed: the card is offered for the second click.
    pub fn offer_reconfirm(&mut self) -> Result<(), String> {
        if self.state != ProposalState::QueuedOffline {
            return Err(format!(
                "A proposal that is {:?} cannot be offered again",
                self.state
            ));
        }
        self.state = ProposalState::AwaitingReconfirm;
        Ok(())
    }

    /// The link dropped before the second click: back to waiting.
    pub fn withdraw_reconfirm(&mut self) -> Result<(), String> {
        if self.state != ProposalState::AwaitingReconfirm {
            return Err(format!(
                "A proposal that is {:?} has no offer to withdraw",
                self.state
            ));
        }
        self.state = ProposalState::QueuedOffline;
        Ok(())
    }

    /// The second click: the command is handed to the peer link and waits for the executor's
    /// answer, exactly as after a first-time Send. Refused when the queue time ran out, so an
    /// expired command can never be sent.
    pub fn reconfirm(&mut self, now: u64) -> Result<(), String> {
        if self.state != ProposalState::AwaitingReconfirm || self.route.remote_desktop().is_none() {
            return Err(format!(
                "A proposal that is {:?} cannot be confirmed again",
                self.state
            ));
        }
        if let Some(due) = self.queue_due(now) {
            return Err(format!("This queued command is no longer valid ({due})"));
        }
        self.confirmed_at = Some(now);
        self.state = ProposalState::QueuedAtPeer;
        Ok(())
    }

    /// A queued command ends without being sent, with the reason the card shows.
    pub fn drop_queued(&mut self, why: &str) -> Result<(), String> {
        if !self.is_queued() {
            return Err(format!("A proposal that is {:?} is not queued", self.state));
        }
        self.state = ProposalState::Refused(why.to_owned());
        Ok(())
    }
}

/// Whether one more command for `desktop` may be queued: [`reason::QUEUE_FULL`] when not.
pub fn can_queue(proposals: &[Proposal], desktop: &str) -> Result<(), &'static str> {
    let queued = proposals.iter().filter(|p| p.is_queued());
    let total = queued.clone().count();
    let here = queued
        .filter(|p| p.route.remote_desktop() == Some(desktop))
        .count();
    if total >= QUEUE_MAX_TOTAL || here >= QUEUE_MAX_PER_EXECUTOR {
        return Err(reason::QUEUE_FULL);
    }
    Ok(())
}

/// Whether the queued command `id` may be offered now: it is the oldest queued command of its
/// session on its executor, and no earlier command for that session is on its way with an answer
/// that is still missing (`QueuedAtPeer`, `Unknown`). First in, first out; an earlier command that
/// is finished, cancelled or expired no longer blocks.
pub fn is_next_for_session(proposals: &[Proposal], id: &str) -> bool {
    let Some((at, p)) = proposals.iter().enumerate().find(|(_, p)| p.id == id) else {
        return false;
    };
    let (Some(desktop), Some(session), Some(info)) =
        (p.route.remote_desktop(), p.session_id, p.queue.as_ref())
    else {
        return false;
    };
    proposals.iter().enumerate().all(|(i, other)| {
        if i == at
            || other.route.remote_desktop() != Some(desktop)
            || other.session_id != Some(session)
        {
            return true;
        }
        match other.state {
            ProposalState::QueuedAtPeer | ProposalState::Unknown => false,
            ProposalState::QueuedOffline | ProposalState::AwaitingReconfirm => {
                other.queue.as_ref().is_none_or(|o| {
                    o.queued_at > info.queued_at || (o.queued_at == info.queued_at && i > at)
                })
            }
            _ => true,
        }
    })
}

/// The text a card is drawn from, hashed: the owner's second click counts only when it still
/// matches what was drawn. Covers the machine, the pairing, the Mono, the session, the text and
/// the queue time, so any change of them asks the owner to look again.
pub fn digest(proposal: &Proposal, machine: &str, mono_name: &str) -> String {
    let info = proposal.queue.as_ref();
    let parts = [
        proposal.id.as_str(),
        proposal.route.remote_desktop().unwrap_or(""),
        info.map_or("", |i| i.peer_id.as_str()),
        info.map_or("", |i| i.executor_key.as_str()),
        machine,
        match &proposal.route {
            super::chief::Route::ViaMono { mono_id, .. } => mono_id.as_str(),
            super::chief::Route::Direct => "",
        },
        mono_name,
        &proposal
            .session_id
            .map(|s| s.to_string())
            .unwrap_or_default(),
        proposal.session_title.as_str(),
        proposal.project.as_str(),
        proposal.branch.as_deref().unwrap_or(""),
        proposal.instruction.as_str(),
        &info.map(|i| i.queued_at.to_string()).unwrap_or_default(),
    ];
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests;
