//! Who the executor lets through for the desktop peers feature: the local deny list kept in
//! `mobile-access.json` (`peerDenylist`) and the directory rule the web link's session table
//! asks at every handshake.
//!
//! The deny list is the executor's own memory of a revoke. It wins over the server: a row the
//! server still lists as `pending` or `confirmed` (a lost revoke report, a primary re-pair that
//! reset the row) does not bring a denied fingerprint back. Only [`PeerDenylist::remove`], the
//! "Allow again" action of Settings, clears an entry.
use super::host::Device;
use super::policy::{DeviceKind, PeerFlags};
use super::web_link::session::Lookup;
use serde::{Deserialize, Serialize};

/// Entries kept; the oldest go first past this.
const MAX_ENTRIES: usize = 1024;

/// One revoked peer: its key fingerprint and when (unix seconds).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerDenyEntry {
    pub fingerprint: String,
    pub revoked_at: u64,
}

/// The `peerDenylist` of `mobile-access.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PeerDenylist(Vec<PeerDenyEntry>);

impl PeerDenylist {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn entries(&self) -> &[PeerDenyEntry] {
        &self.0
    }
    /// Denies `fingerprint`. A fingerprint already listed keeps one entry with the new time.
    pub fn add(&mut self, fingerprint: &str, revoked_at: u64) {
        self.0
            .retain(|e| !e.fingerprint.eq_ignore_ascii_case(fingerprint));
        self.0.push(PeerDenyEntry {
            fingerprint: fingerprint.to_owned(),
            revoked_at,
        });
        let extra = self.0.len().saturating_sub(MAX_ENTRIES);
        self.0.drain(..extra);
    }
    pub fn contains(&self, fingerprint: &str) -> bool {
        self.0
            .iter()
            .any(|e| e.fingerprint.eq_ignore_ascii_case(fingerprint))
    }
    /// "Allow again": removes `fingerprint`. True when it was listed.
    pub fn remove(&mut self, fingerprint: &str) -> bool {
        let before = self.0.len();
        self.0
            .retain(|e| !e.fingerprint.eq_ignore_ascii_case(fingerprint));
        self.0.len() != before
    }
}

/// A peer or browser the server lists as waiting for confirmation, as the executor knows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRow {
    pub fingerprint: String,
    pub kind: DeviceKind,
    /// The relay id the server minted for the row (`devices.id` for a browser,
    /// `desktop_peers.id` for a peer).
    pub server_device_id: String,
}

/// What the desktop knows of `fingerprint` for a handshake under the relay id `relay_id`
/// (`None`: no id to match, used by callers that only look a confirmed row up).
///
/// - A confirmed row is found by fingerprint. A phone row is never served on the web link. A
///   row of kind `Web` or `Peer` must carry the relay id it was confirmed under, matched against
///   its own kind's id, so a peer id never opens a browser row and a browser id never a peer row.
/// - A pending row is matched by fingerprint, relay id and kind in the same way.
/// - For kind `Peer` the answer is `Unknown` when the feature is off or the fingerprint is on
///   the deny list, whatever the rows say.
pub fn lookup(
    fingerprint: &str,
    relay_id: Option<&str>,
    devices: &[Device],
    pending: &[PendingRow],
    flags: &PeerFlags,
    deny: &PeerDenylist,
) -> Lookup {
    let id_ok = |own: Option<&str>| match (relay_id, own) {
        (None, _) => true,
        (Some(wanted), Some(own)) => own.eq_ignore_ascii_case(wanted),
        (Some(_), None) => false,
    };
    // The deny list wins over every row, confirmed or pending, for a peer fingerprint. A
    // fingerprint is a key hash: a browser never holds a peer's key.
    let denied = deny.contains(fingerprint);
    let peer_open = flags.enabled && !denied;
    if let Some(device) = devices.iter().find(|d| d.fingerprint == fingerprint) {
        return match device.kind {
            DeviceKind::Web if id_ok(device.server_device_id.as_deref()) => Lookup::Confirmed {
                device: device.clone(),
            },
            DeviceKind::Peer if peer_open && id_ok(device.server_device_id.as_deref()) => {
                Lookup::Confirmed {
                    device: device.clone(),
                }
            }
            _ => Lookup::Unknown,
        };
    }
    let Some(row) = pending
        .iter()
        .find(|p| p.fingerprint == fingerprint && id_ok(Some(&p.server_device_id)))
    else {
        return Lookup::Unknown;
    };
    match row.kind {
        DeviceKind::Web => Lookup::Pending {
            kind: DeviceKind::Web,
            relay_id: row.server_device_id.clone(),
        },
        DeviceKind::Peer if peer_open => Lookup::Pending {
            kind: DeviceKind::Peer,
            relay_id: row.server_device_id.clone(),
        },
        _ => Lookup::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobile::policy::Permission;

    const WEB_ID: &str = "11111111-1111-1111-1111-111111111111";
    const PEER_ID: &str = "22222222-2222-2222-2222-222222222222";
    const ON: PeerFlags = PeerFlags {
        enabled: true,
        accept_peer_commands: false,
        accept_peer_starts: false,
        accept_peer_direct: false,
    };

    fn row(fp: &str, kind: DeviceKind, id: &str) -> Device {
        Device {
            id: format!("row-{fp}"),
            name: "n".into(),
            fingerprint: fp.into(),
            push: None,
            kind,
            permission: Permission::Read,
            projects: Some(vec![]),
            monos: Some(vec![]),
            server_device_id: Some(id.into()),
            created_at: None,
            last_seen: None,
            accept_commands: false,
            read_sessions: false,
            accept_starts: false,
            accept_mono_create: false,
            created_monos: Vec::new(),
            accept_direct: false,
        }
    }

    fn pending(fp: &str, kind: DeviceKind, id: &str) -> PendingRow {
        PendingRow {
            fingerprint: fp.into(),
            kind,
            server_device_id: id.into(),
        }
    }

    #[test]
    fn the_deny_list_adds_once_matches_any_case_and_allow_again_removes() {
        let mut deny = PeerDenylist::default();
        assert!(deny.is_empty() && !deny.contains("ab"));
        deny.add("ab12", 5);
        deny.add("AB12", 9);
        assert_eq!(deny.entries().len(), 1);
        assert_eq!(deny.entries()[0].revoked_at, 9);
        assert!(deny.contains("ab12") && deny.contains("AB12"));
        assert!(deny.remove("Ab12"));
        assert!(!deny.contains("ab12"));
        assert!(!deny.remove("ab12"));
    }

    #[test]
    fn the_deny_list_round_trips_as_a_plain_array_of_camel_case_entries() {
        let mut deny = PeerDenylist::default();
        deny.add("ab12", 7);
        let text = serde_json::to_string(&deny).unwrap();
        assert_eq!(text, r#"[{"fingerprint":"ab12","revokedAt":7}]"#);
        assert_eq!(serde_json::from_str::<PeerDenylist>(&text).unwrap(), deny);
    }

    #[test]
    fn a_peer_row_is_confirmed_only_with_the_feature_on_and_off_the_deny_list() {
        let rows = [row("p", DeviceKind::Peer, PEER_ID)];
        let deny = PeerDenylist::default();
        let off = PeerFlags::default();
        assert_eq!(
            lookup("p", Some(PEER_ID), &rows, &[], &off, &deny),
            Lookup::Unknown
        );
        assert!(matches!(
            lookup("p", Some(PEER_ID), &rows, &[], &ON, &deny),
            Lookup::Confirmed { .. }
        ));
        let mut deny = PeerDenylist::default();
        deny.add("p", 1);
        assert_eq!(
            lookup("p", Some(PEER_ID), &rows, &[], &ON, &deny),
            Lookup::Unknown
        );
    }

    #[test]
    fn the_relay_id_must_match_the_table_of_the_rows_kind_confirmed_and_pending() {
        let deny = PeerDenylist::default();
        // A browser row presented under a peer's relay id, and the other way round.
        let rows = [
            row("web", DeviceKind::Web, WEB_ID),
            row("peer", DeviceKind::Peer, PEER_ID),
        ];
        assert_eq!(
            lookup("web", Some(PEER_ID), &rows, &[], &ON, &deny),
            Lookup::Unknown
        );
        assert_eq!(
            lookup("peer", Some(WEB_ID), &rows, &[], &ON, &deny),
            Lookup::Unknown
        );
        assert!(matches!(
            lookup("web", Some(WEB_ID), &rows, &[], &ON, &deny),
            Lookup::Confirmed { .. }
        ));
        let waiting = [
            pending("w2", DeviceKind::Web, WEB_ID),
            pending("p2", DeviceKind::Peer, PEER_ID),
        ];
        assert_eq!(
            lookup("w2", Some(PEER_ID), &[], &waiting, &ON, &deny),
            Lookup::Unknown
        );
        assert_eq!(
            lookup("p2", Some(WEB_ID), &[], &waiting, &ON, &deny),
            Lookup::Unknown
        );
        assert_eq!(
            lookup("p2", Some(PEER_ID), &[], &waiting, &ON, &deny),
            Lookup::Pending {
                kind: DeviceKind::Peer,
                relay_id: PEER_ID.into()
            }
        );
        assert_eq!(
            lookup("w2", Some(WEB_ID), &[], &waiting, &ON, &deny),
            Lookup::Pending {
                kind: DeviceKind::Web,
                relay_id: WEB_ID.into()
            }
        );
    }

    #[test]
    fn a_phone_row_is_never_served_on_the_web_link() {
        let rows = [row("ph", DeviceKind::Phone, WEB_ID)];
        assert_eq!(
            lookup("ph", None, &rows, &[], &ON, &PeerDenylist::default()),
            Lookup::Unknown
        );
    }

    #[test]
    fn the_deny_list_wins_over_a_pending_or_confirmed_server_row_until_allow_again() {
        let mut deny = PeerDenylist::default();
        deny.add("p", 10);
        let confirmed = [row("p", DeviceKind::Peer, PEER_ID)];
        let waiting = [pending("p", DeviceKind::Peer, PEER_ID)];
        // The server still says confirmed, or a primary re-pair reset it to pending.
        assert_eq!(
            lookup("p", Some(PEER_ID), &confirmed, &[], &ON, &deny),
            Lookup::Unknown
        );
        assert_eq!(
            lookup("p", Some(PEER_ID), &[], &waiting, &ON, &deny),
            Lookup::Unknown
        );
        // Only the explicit "Allow again" brings it back, as pending.
        assert!(deny.remove("p"));
        assert_eq!(
            lookup("p", Some(PEER_ID), &[], &waiting, &ON, &deny),
            Lookup::Pending {
                kind: DeviceKind::Peer,
                relay_id: PEER_ID.into()
            }
        );
    }

    #[test]
    fn a_pending_peer_is_unknown_while_the_feature_is_off() {
        let waiting = [pending("p", DeviceKind::Peer, PEER_ID)];
        assert_eq!(
            lookup(
                "p",
                Some(PEER_ID),
                &[],
                &waiting,
                &PeerFlags::default(),
                &PeerDenylist::default()
            ),
            Lookup::Unknown
        );
    }
}
