//! The desktop peers feature, the core pieces (spec `2026-12-01-multi-desktop-chief`).
//!
//! One desktop of the owner is the **primary**: it dials the room of each **executor** desktop
//! through the web link's relay as a device of kind `Peer`, runs the same Noise IK handshake a
//! browser runs (as initiator, on a channel of the peer range) and speaks the `peer.*` methods of
//! [`super::peer_wire`]. This module holds what needs no window or socket:
//!
//! - [`store`]: the `peer-links` setting (per executor config, pinned key, last roster snapshot);
//! - [`client`]: the link state machine over an injectable [`client::PeerTransport`], with request
//!   correlation, timeouts and the reconnect schedule of `web_link::relay`;
//! - [`executor`]: the executor's answers to `peer.roster`, `peer.status`, `peer.command.send`
//!   and `peer.command.status`, over an abstract data source.
//!
//! The app layer supplies the real relay socket, the real roster and outbox, and applies the
//! side effects the pure parts return.
pub mod client;
pub mod executor;
pub mod live;
pub mod store;

use zeroize::Zeroizing;

/// The state of the link to one executor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LinkState {
    /// Not running: switched off, or no peer token yet.
    #[default]
    Off,
    /// Dialing the relay or in the middle of the handshake.
    Connecting,
    /// Handshake done, the executor's owner has not confirmed this primary yet.
    Pending,
    /// The executor confirmed this primary: calls may be sent.
    Connected,
    /// The relay is unreachable or the executor is not answering; the link retries.
    Offline,
    /// The relay or a revoke ended the pairing for good: needs a new pairing, no retry.
    Revoked,
}

impl LinkState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Connecting => "connecting",
            Self::Pending => "pending",
            Self::Connected => "connected",
            Self::Offline => "offline",
            Self::Revoked => "revoked",
        }
    }
}

/// What a primary needs to dial any executor: this desktop's own static key and ids, from the
/// sealed web identity (`MobileHost::primary_identity`). The key is wiped on drop.
pub struct PrimaryIdentity {
    pub static_private: Zeroizing<[u8; 32]>,
    pub static_public: [u8; 32],
    /// This desktop's server desktop id.
    pub desktop_id: String,
    /// The ordinary desktop token: used for the API routes only, never to dial a peer room.
    pub desktop_token: Zeroizing<String>,
    /// The HTTP base of the web server.
    pub base: String,
    /// The machine name executors show.
    pub name: String,
}

impl std::fmt::Debug for PrimaryIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrimaryIdentity")
            .field("static_private", &"<redacted>")
            .field("desktop_id", &self.desktop_id)
            .field("desktop_token", &"<redacted>")
            .field("base", &self.base)
            .field("name", &self.name)
            .finish()
    }
}

#[cfg(test)]
mod direct_tests;
#[cfg(test)]
mod start_tests;
#[cfg(test)]
mod tests;
