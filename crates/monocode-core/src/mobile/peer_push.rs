//! The pure part of the executor's pushes to peer desktops: which pushes are worth sending.
//!
//! A push (`peer.status.push`, `peer.command.notice`, see [`super::peer_wire`]) is best effort
//! and the primary never depends on it, so the executor keeps it cheap. [`PushLimiter`] coalesces
//! status pushes (nothing is sent unless the state changed from what the peer was last told),
//! caps the pushes per peer in a sliding window and bounds the memory it keeps per peer. It holds
//! no clock and no socket: callers pass `now_ms`, and the app sends what the limiter lets through
//! with `MobileHost::peer_push`.
use std::collections::{HashMap, VecDeque};

/// The sliding window of the per-peer cap, in milliseconds.
pub const WINDOW_MS: u64 = 10_000;
/// The most status pushes one peer is sent in a window.
pub const MAX_STATUS_PER_WINDOW: usize = 20;
/// The most command notices one peer is sent in a window (a notice is rare and matters more).
pub const MAX_NOTICES_PER_WINDOW: usize = 40;
/// The most sessions whose last pushed state is remembered per peer (the oldest is forgotten).
pub const MAX_TRACKED_SESSIONS: usize = 256;

#[derive(Default)]
struct PeerState {
    /// Last state told to the peer, per session.
    last: HashMap<i64, bool>,
    /// Insertion order of `last`, for the bound.
    order: VecDeque<i64>,
    status_at: VecDeque<u64>,
    notice_at: VecDeque<u64>,
}

fn admit(window: &mut VecDeque<u64>, now_ms: u64, max: usize) -> bool {
    while window
        .front()
        .is_some_and(|at| now_ms.saturating_sub(*at) >= WINDOW_MS)
    {
        window.pop_front();
    }
    if window.len() >= max {
        return false;
    }
    window.push_back(now_ms);
    true
}

/// Decides which pushes go out. One per executor desktop.
#[derive(Default)]
pub struct PushLimiter {
    peers: HashMap<String, PeerState>,
}

impl PushLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a status push (`session_id` is now `busy`) goes to `peer_id`. False when the peer
    /// was already told this state (coalescing) or the peer is over its cap. A push that is
    /// dropped for the cap is not remembered, so the next real change is still sent.
    pub fn offer_status(
        &mut self,
        peer_id: &str,
        session_id: i64,
        busy: bool,
        now_ms: u64,
    ) -> bool {
        let state = self.peers.entry(peer_id.to_owned()).or_default();
        if state.last.get(&session_id) == Some(&busy) {
            return false;
        }
        if !admit(&mut state.status_at, now_ms, MAX_STATUS_PER_WINDOW) {
            return false;
        }
        if state.last.insert(session_id, busy).is_none() {
            state.order.push_back(session_id);
            while state.order.len() > MAX_TRACKED_SESSIONS {
                if let Some(old) = state.order.pop_front() {
                    state.last.remove(&old);
                }
            }
        }
        true
    }

    /// Whether a command notice goes to `peer_id` (a cap only: a notice is never coalesced).
    pub fn offer_notice(&mut self, peer_id: &str, now_ms: u64) -> bool {
        let state = self.peers.entry(peer_id.to_owned()).or_default();
        admit(&mut state.notice_at, now_ms, MAX_NOTICES_PER_WINDOW)
    }

    /// Forgets a peer that is no longer pushable (revoked, denied or the feature turned off).
    /// It is not called when a peer merely disconnects: the state stays until the peer stops
    /// being pushable. A status push dropped by the cap is not re-sent; `peer.status` is the
    /// truth, a push is only a hint.
    pub fn forget_peer(&mut self, peer_id: &str) {
        self.peers.remove(peer_id);
    }

    /// Forgets every peer.
    pub fn clear(&mut self) {
        self.peers.clear();
    }

    /// How many sessions' states are remembered for `peer_id`.
    pub fn tracked(&self, peer_id: &str) -> usize {
        self.peers.get(peer_id).map_or(0, |p| p.last.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_push_is_sent_only_when_the_state_changed() {
        let mut limiter = PushLimiter::new();
        assert!(limiter.offer_status("p1", 7, true, 0));
        assert!(!limiter.offer_status("p1", 7, true, 1));
        assert!(limiter.offer_status("p1", 7, false, 2));
        assert!(!limiter.offer_status("p1", 7, false, 3));
        // Another session and another peer have their own state.
        assert!(limiter.offer_status("p1", 8, false, 4));
        assert!(limiter.offer_status("p2", 7, false, 5));
    }

    #[test]
    fn the_cap_is_per_peer_and_slides_with_the_window() {
        let mut limiter = PushLimiter::new();
        for session in 0..MAX_STATUS_PER_WINDOW as i64 {
            assert!(limiter.offer_status("p1", session, true, 100));
        }
        // Over the cap: dropped, and not remembered.
        assert!(!limiter.offer_status("p1", 99, true, 101));
        // Another peer is not affected.
        assert!(limiter.offer_status("p2", 99, true, 101));
        // The window passes: the dropped change is sent when offered again.
        assert!(limiter.offer_status("p1", 99, true, 100 + WINDOW_MS));
    }

    #[test]
    fn a_notice_has_its_own_cap_and_is_never_coalesced() {
        let mut limiter = PushLimiter::new();
        for _ in 0..MAX_NOTICES_PER_WINDOW {
            assert!(limiter.offer_notice("p1", 0));
        }
        assert!(!limiter.offer_notice("p1", 1));
        assert!(limiter.offer_notice("p1", WINDOW_MS));
        // Status pushes are not counted against the notices.
        assert!(limiter.offer_status("p1", 1, true, 1));
    }

    #[test]
    fn memory_is_bounded_and_a_forgotten_peer_starts_clean() {
        let mut limiter = PushLimiter::new();
        for session in 0..(MAX_TRACKED_SESSIONS as i64 + 50) {
            // Spread over time so the cap does not interfere.
            let now = session as u64 * WINDOW_MS;
            assert!(limiter.offer_status("p1", session, true, now));
        }
        assert_eq!(limiter.tracked("p1"), MAX_TRACKED_SESSIONS);
        limiter.forget_peer("p1");
        assert_eq!(limiter.tracked("p1"), 0);
        assert!(limiter.offer_status("p1", 0, true, 0));
        limiter.clear();
        assert_eq!(limiter.tracked("p1"), 0);
    }
}
