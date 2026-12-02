//! The `peer-links` store setting of a primary desktop: one entry per executor it may dial, with
//! the executor's pinned key and the last `peer.roster` snapshot. A key of its own, never part of
//! `mono-roster`, so an older build neither reads nor loses it. The peer tokens are not here:
//! they are sealed next to the web identity (`identity_store`).
use super::super::peer_wire::ExecutorSnapshot;
use crate::store::Store;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};

/// The store setting that holds the links.
pub const SETTING: &str = "peer-links";

/// What a key seen for an executor means for its pin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyCheck {
    /// First contact: the key is now pinned.
    Pinned,
    /// The key is the pinned one.
    Match,
    /// Another key than the pinned one: the link is blocked until the owner links again.
    Changed,
    /// The link was already blocked by an earlier change.
    Blocked,
}

/// One executor of the primary.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExecutorLink {
    /// The executor's server desktop id (a UUID). It is also `Route::ViaMono.desktop_id`.
    pub desktop_id: String,
    /// The executor's name for the owner (untrusted text, shown cleaned).
    pub name: String,
    /// The `desktop_peers` row of this (primary, executor) pair: the relay device id the
    /// primary dials under.
    pub peer_id: Option<String>,
    /// The owner turned the link on.
    pub enabled: bool,
    /// The executor's X25519 public key, base64url, pinned at first contact.
    pub executor_key: Option<String>,
    /// A different key than the pinned one was seen: no handshake until the owner links again.
    pub key_blocked: bool,
    /// The server or the executor revoked the pairing for good. Needs a new pairing.
    pub revoked: bool,
    /// The last `peer.roster` answer with its time.
    pub snapshot: Option<ExecutorSnapshot>,
    /// The owner lets a Send while this executor is offline wait in the primary's queue
    /// (`mono::peer_queue`). Off by default; a queued command still needs a second click.
    pub queue_offline: bool,
}

impl ExecutorLink {
    /// The pinned key, when there is one and it decodes to 32 bytes.
    pub fn pinned_key(&self) -> Option<[u8; 32]> {
        let bytes = URL_SAFE_NO_PAD.decode(self.executor_key.as_deref()?).ok()?;
        bytes.try_into().ok()
    }

    /// The pairing ended for good (the server revoked it, for example when the owner moved the
    /// executor to another primary): the link is revoked, the pinned key and the roster snapshot
    /// go, so nothing of the old pairing can route a command or be trusted again. Only a new
    /// claim ([`PeerLinks::relink`]) makes the link usable.
    pub fn end_pairing(&mut self) {
        self.revoked = true;
        self.executor_key = None;
        self.snapshot = None;
    }
}

/// The content of the `peer-links` setting.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PeerLinks {
    pub executors: Vec<ExecutorLink>,
}

impl PeerLinks {
    pub fn load(store: &Store) -> Result<Self, String> {
        store
            .setting(SETTING)?
            .map(|text| {
                serde_json::from_str(&text).map_err(|e| format!("Cannot read peer links: {e}"))
            })
            .transpose()
            .map(Option::unwrap_or_default)
    }

    pub fn save(&self, store: &Store) -> Result<(), String> {
        store.save_setting(
            SETTING,
            &serde_json::to_string(self).map_err(|e| e.to_string())?,
        )
    }

    pub fn get(&self, desktop_id: &str) -> Option<&ExecutorLink> {
        self.executors.iter().find(|l| l.desktop_id == desktop_id)
    }

    pub fn get_mut(&mut self, desktop_id: &str) -> Option<&mut ExecutorLink> {
        self.executors
            .iter_mut()
            .find(|l| l.desktop_id == desktop_id)
    }

    /// The link of `desktop_id`, created empty when there is none.
    pub fn entry(&mut self, desktop_id: &str) -> &mut ExecutorLink {
        if self.get(desktop_id).is_none() {
            self.executors.push(ExecutorLink {
                desktop_id: desktop_id.to_owned(),
                ..Default::default()
            });
        }
        self.get_mut(desktop_id).expect("just inserted")
    }

    pub fn remove(&mut self, desktop_id: &str) -> bool {
        let before = self.executors.len();
        self.executors.retain(|l| l.desktop_id != desktop_id);
        self.executors.len() != before
    }

    /// Records the answer of `peer.roster` for `desktop_id`.
    pub fn set_snapshot(&mut self, desktop_id: &str, snapshot: ExecutorSnapshot) -> bool {
        match self.get_mut(desktop_id) {
            Some(link) => {
                link.snapshot = Some(snapshot);
                true
            }
            None => false,
        }
    }

    /// Pins the executor's key at first contact and compares it after. A changed key blocks the
    /// link (and stays blocked, whichever key comes next) until [`PeerLinks::relink`].
    pub fn observe_key(&mut self, desktop_id: &str, key: &[u8; 32]) -> KeyCheck {
        let link = self.entry(desktop_id);
        if link.key_blocked {
            return KeyCheck::Blocked;
        }
        let seen = URL_SAFE_NO_PAD.encode(key);
        match link.executor_key.as_deref() {
            None => {
                link.executor_key = Some(seen);
                KeyCheck::Pinned
            }
            Some(pinned) if pinned == seen => KeyCheck::Match,
            Some(_) => {
                link.key_blocked = true;
                KeyCheck::Changed
            }
        }
    }

    /// The owner linked the executor again: the key seen now is the new pin, and the link is
    /// neither blocked nor revoked.
    pub fn relink(&mut self, desktop_id: &str, key: &[u8; 32], peer_id: &str) {
        let link = self.entry(desktop_id);
        link.executor_key = Some(URL_SAFE_NO_PAD.encode(key));
        link.key_blocked = false;
        link.revoked = false;
        link.peer_id = Some(peer_id.to_owned());
        link.snapshot = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobile::peer_wire::{ProjectRef, RosterMono};

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("native.sqlite")).unwrap();
        (dir, store)
    }

    fn snapshot() -> ExecutorSnapshot {
        ExecutorSnapshot {
            taken_at: 1_000,
            monos: vec![RosterMono {
                mono_id: "m1".into(),
                name: "Build".into(),
                status: "idle".into(),
                projects: vec![ProjectRef {
                    id: "p1".into(),
                    name: "api".into(),
                }],
                can_command: true,
                session_ids: vec![4],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn links_round_trip_under_their_own_key_and_never_touch_the_roster_setting() {
        let (_dir, store) = store();
        assert_eq!(PeerLinks::load(&store).unwrap(), PeerLinks::default());
        let mut links = PeerLinks::default();
        let link = links.entry("exec-1");
        link.name = "workstation".into();
        link.enabled = true;
        link.peer_id = Some("peer-1".into());
        assert!(links.set_snapshot("exec-1", snapshot()));
        assert!(!links.set_snapshot("missing", snapshot()));
        links.save(&store).unwrap();
        assert_eq!(PeerLinks::load(&store).unwrap(), links);
        assert!(store.setting("mono-roster").unwrap().is_none());
        assert!(store.setting(SETTING).unwrap().is_some());
        // The roster loads and saves without a trace of the links.
        let roster = crate::mono::Roster::load(&store).unwrap();
        roster.save(&store).unwrap();
        assert!(!store
            .setting("mono-roster")
            .unwrap()
            .unwrap()
            .contains("exec-1"));
        assert_eq!(PeerLinks::load(&store).unwrap(), links);
    }

    #[test]
    fn a_secret_never_lands_in_the_links_setting() {
        let mut links = PeerLinks::default();
        links.entry("exec-1").peer_id = Some("peer-1".into());
        let text = serde_json::to_string(&links).unwrap();
        for field in ["token", "private", "secret"] {
            assert!(!text.to_lowercase().contains(field), "{field}: {text}");
        }
    }

    #[test]
    fn the_executor_key_is_pinned_at_first_contact_and_a_change_blocks() {
        let mut links = PeerLinks::default();
        let (a, b) = ([1u8; 32], [2u8; 32]);
        assert_eq!(links.observe_key("e", &a), KeyCheck::Pinned);
        assert_eq!(links.get("e").unwrap().pinned_key(), Some(a));
        assert_eq!(links.observe_key("e", &a), KeyCheck::Match);
        assert_eq!(links.observe_key("e", &b), KeyCheck::Changed);
        assert!(links.get("e").unwrap().key_blocked);
        // Blocked stays blocked, even for the key that was pinned before.
        assert_eq!(links.observe_key("e", &a), KeyCheck::Blocked);
        assert_eq!(links.observe_key("e", &b), KeyCheck::Blocked);
        // Only an explicit new link by the owner takes the new key.
        links.relink("e", &b, "peer-2");
        let link = links.get("e").unwrap();
        assert!(!link.key_blocked && !link.revoked && link.snapshot.is_none());
        assert_eq!(link.peer_id.as_deref(), Some("peer-2"));
        assert_eq!(links.observe_key("e", &b), KeyCheck::Match);
        assert_eq!(links.observe_key("e", &a), KeyCheck::Changed);
    }

    #[test]
    fn a_pin_survives_a_restart() {
        let (_dir, store) = store();
        let mut links = PeerLinks::default();
        links.observe_key("e", &[7u8; 32]);
        links.save(&store).unwrap();
        let mut again = PeerLinks::load(&store).unwrap();
        assert_eq!(again.observe_key("e", &[8u8; 32]), KeyCheck::Changed);
    }

    #[test]
    fn remove_drops_one_executor_only() {
        let mut links = PeerLinks::default();
        links.entry("a");
        links.entry("b");
        assert!(links.remove("a"));
        assert!(!links.remove("a"));
        assert_eq!(links.executors.len(), 1);
    }
}
